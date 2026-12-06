//! Application Aggregate Root — `AgentSession`.
//!
//! Menjaga seluruh invarian sesi aktif (identitas, riwayat pesan, usage, checkpoints, sandbox, MCP).

use crate::application::build_system_prompt::{build_system, build_system_with_active};
use crate::application::compact_history::{compact_messages, CompactOutcome};
use crate::application::tool_registry::builtin_tool_defs;
use crate::domain::conversation::message::{count_user_turns, ChatMessage};
use crate::domain::conversation::session::{create_session_id, SessionRecord, SessionSummary};
use crate::domain::conversation::usage::{UsageRecord, UsageTracker};
use crate::domain::policy::security::{PermissionMode, PermissionRules};
use crate::domain::ports::{
    BackgroundSubagentSpawner, CheckpointSummary, ConfigStorePort, FsToolsPort,
    LlmFactoryPort, LlmPort, McpGatewayPort, ProjectContextPort, SessionRepoPort, ShellRunnerPort,
    SkillRegistryPort, SkillRepoPort, SharedCheckpoints, UndoOutcome, UpdaterPort, WebClientPort,
    WorktreeInfo, WorktreePort,
};
use anyhow::Result;
use chrono::Utc;
use serde_json::Value;
use std::collections::VecDeque;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

#[derive(Clone)]
pub struct SessionPorts {
    pub sessions: Arc<dyn SessionRepoPort>,
    pub skills: Arc<dyn SkillRepoPort>,
    pub skill_registry: Arc<dyn SkillRegistryPort>,
    pub project_context: Arc<dyn ProjectContextPort>,
    pub fs_tools: Arc<dyn FsToolsPort>,
    pub shell: Arc<dyn ShellRunnerPort>,
    pub web: Arc<dyn WebClientPort>,
    pub config: Arc<dyn ConfigStorePort>,
    pub updater: Arc<dyn UpdaterPort>,
    pub worktrees: Arc<dyn WorktreePort>,
    /// Pabrik client LLM untuk delegate_task (provider/model per subagent).
    pub llm_factory: Arc<dyn LlmFactoryPort>,
}

pub struct ResumeResult {
    pub ok: bool,
    pub id: String,
    pub turns: usize,
    /// Jumlah pesan durable queue yang dimuat bersama sesi.
    pub queued: usize,
    pub reason: String,
}

pub struct AgentSession {
    pub id: String,
    pub cwd: PathBuf,
    pub client: Arc<dyn LlmPort>,
    pub ports: SessionPorts,
    pub messages: Vec<ChatMessage>,
    pub usage: UsageTracker,
    pub checkpoints: Option<SharedCheckpoints>,
    pub mcp: Option<Box<dyn McpGatewayPort>>,
    pub sandbox: bool,
    pub permissions: PermissionRules,
    /// Mode izin sesi — sumber kebenaran tunggal keputusan konfirmasi tool.
    pub permission_mode: PermissionMode,
    pub auto_compact_pct: u8,
    pub max_rounds: usize,
    pub active_skills: Vec<String>,
    pub steer_queue: Arc<Mutex<VecDeque<String>>>,
    pub bg_subagent_spawner: Option<Arc<dyn BackgroundSubagentSpawner>>,
}

impl AgentSession {
    pub fn new(
        client: Arc<dyn LlmPort>,
        cwd: PathBuf,
        sandbox: bool,
        ports: SessionPorts,
        checkpoints: Option<SharedCheckpoints>,
        mcp: Option<Box<dyn McpGatewayPort>>,
    ) -> Self {
        let id = create_session_id();
        let system = build_system(&cwd, ports.project_context.as_ref(), ports.skills.as_ref());
        let permissions = ports.config.load_permissions(&cwd);
        let prefs = ports.config.load_preferences();
        let permission_mode = prefs
            .mode
            .as_deref()
            .and_then(PermissionMode::parse)
            .unwrap_or(PermissionMode::FullAccess);
        let auto_compact_pct = prefs.auto_compact_pct.unwrap_or(80).clamp(50, 95);
        let env_rounds = std::env::var("FEROX_MAX_ROUNDS")
            .ok()
            .and_then(|v| v.parse::<usize>().ok());
        // 0 = unlimited (default: tidak ada batas ronde agar tugas besar tidak terputus di tengah jalan)
        let max_rounds = env_rounds.or(prefs.max_rounds).unwrap_or(0);
        let s = Self {
            id,
            cwd,
            client,
            ports,
            messages: vec![ChatMessage::system(system)],
            usage: UsageTracker::new(),
            checkpoints,
            mcp,
            sandbox,
            permissions,
            permission_mode,
            auto_compact_pct,
            max_rounds,
            active_skills: Vec::new(),
            steer_queue: Arc::new(Mutex::new(VecDeque::new())),
            bg_subagent_spawner: None,
        };
        if let Some(cp) = s.checkpoints.as_ref() {
            if let Ok(mut cp) = cp.lock() {
                cp.reset(&s.id);
            }
        }
        s
    }

    pub fn persist_model(&self, model: &str) {
        let mut prefs = self.ports.config.load_preferences();
        prefs.model = Some(model.to_string());
        self.ports.config.save_preferences(&prefs);
    }

    pub fn persist_sandbox(&self, enabled: bool) {
        let mut prefs = self.ports.config.load_preferences();
        prefs.sandbox = Some(enabled);
        self.ports.config.save_preferences(&prefs);
    }

    pub fn persist_mode(&self, mode: &str) {
        let mut prefs = self.ports.config.load_preferences();
        prefs.mode = Some(mode.to_string());
        self.ports.config.save_preferences(&prefs);
    }

    /// Ubah mode izin sesi (berlaku untuk ronde tool berikutnya) + persist.
    pub fn set_mode(&mut self, mode: PermissionMode) {
        self.permission_mode = mode;
        self.persist_mode(mode.as_str());
    }

    pub fn checkpoint_summaries(&self) -> Vec<CheckpointSummary> {
        self.checkpoints
            .as_ref()
            .and_then(|cp| cp.lock().ok())
            .map(|cp| cp.list_summaries(&self.cwd))
            .unwrap_or_default()
    }

    pub fn last_assistant_text(&self) -> Option<String> {
        self.messages
            .iter()
            .rev()
            .find(|m| m.role == "assistant")
            .and_then(|m| m.content.as_deref())
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty())
    }

    pub fn build_system_prompt(&self) -> String {
        build_system_with_active(
            &self.cwd,
            self.ports.project_context.as_ref(),
            self.ports.skills.as_ref(),
            &self.active_skills,
        )
    }

    pub fn is_skill_active(&self, name: &str) -> bool {
        self.active_skills.iter().any(|s| s == name)
    }

    /// Aktifkan skill untuk sesi berjalan dan segarkan system prompt.
    pub fn activate_skill(&mut self, name: &str) -> bool {
        if self.ports.skills.load(&self.cwd, name).is_none() {
            return false;
        }
        if !self.is_skill_active(name) {
            self.active_skills.push(name.to_string());
            self.refresh_system_prompt();
        }
        true
    }

    /// Nonaktifkan satu skill yang sedang aktif tanpa pernah mengaktifkannya bila belum aktif.
    pub fn deactivate_skill(&mut self, name: &str) -> bool {
        if let Some(pos) = self.active_skills.iter().position(|s| s == name) {
            self.active_skills.remove(pos);
            self.refresh_system_prompt();
            return true;
        }
        false
    }

    /// Toggle status aktif suatu skill: `Some(true)` = aktif, `Some(false)` = nonaktif, `None` = tidak ditemukan.
    pub fn toggle_skill(&mut self, name: &str) -> Option<bool> {
        if let Some(pos) = self.active_skills.iter().position(|s| s == name) {
            self.active_skills.remove(pos);
            self.refresh_system_prompt();
            return Some(false);
        }
        self.ports.skills.load(&self.cwd, name)?;
        self.active_skills.push(name.to_string());
        self.refresh_system_prompt();
        Some(true)
    }

    pub fn clear_active_skills(&mut self) -> usize {
        let count = self.active_skills.len();
        if count > 0 {
            self.active_skills.clear();
            self.refresh_system_prompt();
        }
        count
    }

    /// Segarkan pesan system pertama agar skill baru yang di-install langsung aktif di sesi berjalan.
    pub fn refresh_system_prompt(&mut self) {
        let sys = self.build_system_prompt();
        if let Some(first) = self.messages.first_mut() {
            if first.role == "system" {
                first.content = Some(sys);
                return;
            }
        }
        self.messages.insert(0, ChatMessage::system(sys));
    }

    /// Pindah direktori kerja sesi (`/cd <path>`), muat ulang izin & system prompt.
    pub fn change_dir(&mut self, new_cwd: PathBuf) {
        self.cwd = new_cwd;
        self.permissions = self.ports.config.load_permissions(&self.cwd);
        let cwd_ref = &self.cwd;
        let skills_port = &self.ports.skills;
        self.active_skills
            .retain(|name| skills_port.load(cwd_ref, name).is_some());
        self.refresh_system_prompt();
    }

    pub fn all_tools(&self) -> Vec<Value> {
        let mut defs = builtin_tool_defs();
        if let Some(mcp) = self.mcp.as_deref() {
            defs.extend(mcp.tool_defs());
        }
        defs
    }

    pub fn record_usage(&mut self, u: UsageRecord) {
        let model = self.client.model();
        self.usage.record(u, &model);
    }

    pub fn save(&self, force: bool) {
        if !force && !self.messages.iter().any(|m| m.role == "user") {
            return;
        }
        let queued = self
            .steer_queue
            .lock()
            .map(|q| q.iter().cloned().collect::<Vec<_>>())
            .unwrap_or_default();
        let rec = SessionRecord {
            id: self.id.clone(),
            cwd: self.cwd.to_string_lossy().into_owned(),
            model: self.client.model(),
            updated_at: Utc::now().timestamp_millis(),
            messages: self.messages.clone(),
            queued,
        };
        let _ = self.ports.sessions.save(&rec);
    }

    pub fn list_sessions(&self, limit: usize) -> Vec<SessionSummary> {
        self.ports.sessions.list(None, limit)
    }

    pub fn reset(&mut self) {
        self.active_skills.clear();
        if let Ok(mut q) = self.steer_queue.lock() {
            q.clear();
        }
        let sys = self.build_system_prompt();
        self.messages = vec![ChatMessage::system(sys)];
        self.id = create_session_id();
        if let Some(cp) = self.checkpoints.as_ref() {
            if let Ok(mut cp) = cp.lock() {
                cp.reset(&self.id);
            }
        }
        self.usage.reset();
    }

    pub fn resume(&mut self, reference: &str) -> ResumeResult {
        let key = reference.trim();
        let Some(loaded) = self.ports.sessions.load(key) else {
            return ResumeResult {
                ok: false,
                id: String::new(),
                turns: 0,
                queued: 0,
                reason: format!("sesi \"{key}\" tidak ditemukan"),
            };
        };
        self.active_skills.clear();
        if let Ok(mut q) = self.steer_queue.lock() {
            q.clear();
        }
        if !loaded.cwd.trim().is_empty() {
            let loaded_dir = PathBuf::from(&loaded.cwd);
            if loaded_dir.is_dir() {
                self.cwd = loaded_dir;
                self.permissions = self.ports.config.load_permissions(&self.cwd);
            }
        }
        self.messages = loaded.messages;
        self.refresh_system_prompt();
        self.id = loaded.id;
        if let Some(cp) = self.checkpoints.as_ref() {
            if let Ok(mut cp) = cp.lock() {
                cp.reset(&self.id);
            }
        }
        // Durable queue: antrean yang tersimpan ikut dimuat kembali — MENUNGGU
        // konfirmasi (tidak auto-jalan); jalankan via `/queue run` atau prompt baru.
        if let Ok(mut q) = self.steer_queue.lock() {
            *q = loaded.queued.into_iter().collect();
        }
        self.usage.reset();
        ResumeResult {
            ok: true,
            id: self.id.clone(),
            turns: count_user_turns(&self.messages),
            queued: self.queued_count(),
            reason: String::new(),
        }
    }

    /// Jumlah pesan dalam antrean durable.
    pub fn queued_count(&self) -> usize {
        self.steer_queue.lock().map(|q| q.len()).unwrap_or(0)
    }

    /// Snapshot isi antrean (untuk `/queue` & pengujian).
    pub fn queue_snapshot(&self) -> Vec<String> {
        self.steer_queue
            .lock()
            .map(|q| q.iter().cloned().collect())
            .unwrap_or_default()
    }

    /// Tambahkan pesan ke antrean durable.
    pub fn enqueue(&self, text: &str) {
        if let Ok(mut q) = self.steer_queue.lock() {
            q.push_back(text.to_string());
        }
    }

    /// Hapus item antrean berdasarkan posisi 1-based; kembalikan teks yang dihapus.
    pub fn queue_remove(&self, position: usize) -> Option<String> {
        self.steer_queue.lock().ok().and_then(|mut q| {
            if position == 0 || position > q.len() {
                return None;
            }
            q.remove(position - 1)
        })
    }

    /// Buat (atau pakai ulang) worktree isolasi untuk sesi ini.
    pub async fn worktree_create(&self) -> Result<PathBuf> {
        self.ports.worktrees.create(&self.id, &self.cwd).await
    }

    /// Daftar worktree repo saat ini.
    pub async fn worktree_list(&self) -> Result<Vec<WorktreeInfo>> {
        self.ports.worktrees.list(&self.cwd).await
    }

    /// Hapus worktree ke-`position` (1-based) dari daftar.
    pub async fn worktree_remove(&self, position: usize) -> Result<String> {
        let list = self.worktree_list().await?;
        let item = list
            .get(position.saturating_sub(1))
            .ok_or_else(|| anyhow::anyhow!("nomor worktree tidak valid (1-{})", list.len()))?;
        self.ports.worktrees.remove(Path::new(&item.path)).await
    }

    /// Bersihkan referensi worktree basi.
    pub async fn worktree_prune(&self) -> Result<String> {
        self.ports.worktrees.prune(&self.cwd).await
    }

    /// Client LLM untuk subagent delegate (provider/model override).
    /// Tanpa override → `None` (pemanggil memakai client sesi).
    pub async fn delegate_client(
        &self,
        provider: Option<&str>,
        model: Option<&str>,
    ) -> Result<Option<Arc<dyn LlmPort>>> {
        let p = provider.map(|s| s.trim()).filter(|s| !s.is_empty());
        let m = model.map(|s| s.trim()).filter(|s| !s.is_empty());
        if p.is_none() && m.is_none() {
            return Ok(None);
        }
        Ok(Some(
            self.ports
                .llm_factory
                .create(p.map(String::from), m.map(String::from))
                .await?,
        ))
    }

    /// Pindahkan item antrean dari posisi ke posisi (1-based).
    pub fn queue_move(&self, from: usize, to: usize) -> bool {
        let Ok(mut q) = self.steer_queue.lock() else {
            return false;
        };
        if from == 0 || to == 0 || from > q.len() || to > q.len() || from == to {
            return false;
        }
        let Some(item) = q.remove(from - 1) else {
            return false;
        };
        q.insert(to - 1, item);
        true
    }

    /// Kosongkan antrean durable.
    pub fn queue_clear(&self) {
        if let Ok(mut q) = self.steer_queue.lock() {
            q.clear();
        }
    }

    /// Fork sesi aktif menjadi sesi baru pada batas turn tertentu.
    /// `upto_turn = None` → seluruh riwayat; `Some(n)` → sampai akhir turn ke-n
    /// (potong sebelum user message ke-(n+1)). Sesi aktif berpindah menjadi
    /// fork-nya; sesi asli tetap tersimpan utuh di disk.
    pub fn fork(&mut self, upto_turn: Option<usize>) -> Result<String> {
        let cut = match upto_turn {
            None => self.messages.len(),
            Some(n) => {
                let mut seen = 0usize;
                let mut cut = self.messages.len();
                for (i, m) in self.messages.iter().enumerate() {
                    if m.role == "user" {
                        seen += 1;
                        if seen > n {
                            cut = i;
                            break;
                        }
                    }
                }
                cut.max(1) // system prompt selalu ikut
            }
        };
        let messages = self.messages[..cut].to_vec();
        let new_id = create_session_id();
        let queued = self
            .steer_queue
            .lock()
            .map(|q| q.iter().cloned().collect::<Vec<_>>())
            .unwrap_or_default();
        let rec = SessionRecord {
            id: new_id.clone(),
            cwd: self.cwd.to_string_lossy().into_owned(),
            model: self.client.model(),
            updated_at: Utc::now().timestamp_millis(),
            messages: messages.clone(),
            queued,
        };
        self.ports.sessions.save(&rec)?;
        // Sesi aktif menjadi fork-nya: id baru, checkpoint baru, usage segar.
        self.id = new_id.clone();
        self.messages = messages;
        if let Some(cp) = self.checkpoints.as_ref() {
            if let Ok(mut cp) = cp.lock() {
                cp.reset(&self.id);
            }
        }
        self.usage.reset();
        self.save(true);
        Ok(new_id)
    }

    pub fn undo(&mut self, reference: Option<&str>) -> UndoOutcome {
        let Some(cp_arc) = self.checkpoints.as_ref() else {
            return UndoOutcome {
                ok: false,
                reason: "checkpoint tidak aktif".to_string(),
                undone_count: 0,
                label: String::new(),
                restored: vec![],
                deleted: vec![],
                skipped: vec![],
            };
        };
        let mut cp = match cp_arc.lock() {
            Ok(g) => g,
            Err(_) => {
                return UndoOutcome {
                    ok: false,
                    reason: "checkpoint store terkunci (subagent background aktif?)".to_string(),
                    undone_count: 0,
                    label: String::new(),
                    restored: vec![],
                    deleted: vec![],
                    skipped: vec![],
                };
            }
        };
        let res = cp.undo(reference, &mut self.messages);
        if res.ok {
            self.save(true);
        }
        res
    }

    pub async fn compact(&mut self, instruction: &str) -> Result<CompactOutcome> {
        let res = compact_messages(self.client.as_ref(), &mut self.messages, instruction, 2).await?;
        if let Some(u) = res.usage {
            self.record_usage(u);
        }
        if res.compacted {
            self.save(false);
        }
        Ok(res)
    }

    pub fn close(&mut self) {
        if let Some(mcp) = self.mcp.as_mut() {
            mcp.close_all();
        }
    }
}
