//! Kontrak Port (Dependency Inversion) — `trait` murni yang diimplementasikan oleh `infrastructure/`.

use crate::domain::conversation::message::ChatMessage;
use crate::domain::conversation::session::{SessionRecord, SessionSummary};
use crate::domain::conversation::usage::UsageRecord;
use crate::domain::policy::security::{PermissionMode, PermissionRules};
use crate::domain::skill::SkillInfo;
use crate::domain::update::{UpdateInfo, UpdateOutcome};
use anyhow::Result;
use async_trait::async_trait;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::future::Future;
use std::path::{Path, PathBuf};
use std::pin::Pin;
use std::sync::{Arc, Mutex};

/// Preferensi persisten pengguna (`~/.config/ferox/config.json`).
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct UserPreferences {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub provider: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub base_url: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub api_key: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub model: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sandbox: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mode: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub auto_compact_pct: Option<u8>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub max_rounds: Option<usize>,
}

impl UserPreferences {
    /// True bila pengguna sudah pernah menyelesaikan setup provider/endpoint.
    pub fn is_configured(&self) -> bool {
        self.provider
            .as_deref()
            .map(|s| !s.trim().is_empty())
            .unwrap_or(false)
            || self
                .base_url
                .as_deref()
                .map(|s| !s.trim().is_empty())
                .unwrap_or(false)
    }
}

/// Ringkasan satu checkpoint untuk picker interaktif `/undo`.
#[derive(Debug, Clone)]
pub struct CheckpointSummary {
    pub index: usize,
    pub label: String,
    pub created_at: i64,
    pub files: Vec<String>,
}

/// Event live dari satu giliran agent (`run_turn`) ke delivery interface (TUI/REPL/Headless).
#[derive(Debug, Clone)]
pub enum TurnEvent {
    RoundStart {
        round: usize,
        max_rounds: usize,
    },
    /// Pesan status transien (mis. HTTP retry/backoff, auto-compact, eksekusi paralel).
    Status(String),
    ReasoningDelta(String),
    ToolCallDelta {
        index: usize,
        name: String,
        arg_bytes: usize,
    },
    ContentDelta(String),
    Usage(UsageRecord),
    AssistantMessage {
        content: Option<String>,
        streamed_text: String,
        has_tool_calls: bool,
    },
    ToolStart {
        name: String,
        summary: String,
        round: usize,
    },
    ToolOutput {
        name: String,
        chunk: String,
    },
    /// Progres langsung subagent paralel/worker agar user bisa memantau ronde, role, & aktivitasnya.
    SubagentProgress {
        id: usize,
        role: String,
        task: String,
        round: usize,
        status: String,
        detail: Option<String>,
        done: bool,
        error: bool,
    },
    /// Prompt antrean pengguna yang disisipkan ke turn aktif di sela ronde tool.
    SteeredUserMessage(String),
    ToolResult {
        name: String,
        summary: String,
        result: String,
        error: bool,
        duration_ms: u64,
    },
    MaxRounds(usize),
}

pub type EventCallback<'a> = &'a mut (dyn FnMut(TurnEvent) + Send);
pub type ConfirmFn<'a> = &'a mut (dyn FnMut(String) -> Pin<Box<dyn Future<Output = bool> + Send>> + Send);
pub type OutputFn<'a> = &'a mut (dyn FnMut(String) + Send);
pub type BeforeWriteFn<'a> = &'a mut (dyn FnMut(&Path) + Send);

#[async_trait]
pub trait LlmPort: Send + Sync {
    fn base_url(&self) -> &str;
    fn model(&self) -> String;
    fn set_model(&self, model: String);

    async fn chat(
        &self,
        messages: &[ChatMessage],
        tools: Option<&[Value]>,
        stream: bool,
        on_event: Option<EventCallback<'_>>,
    ) -> Result<(ChatMessage, UsageRecord)>;

    async fn fetch_models(&self, filter: Option<&str>) -> Result<Vec<String>>;

    /// Unix ms saat limit usage direset, bila provider memberitahunya pada
    /// respons 429 terakhir (auto-resume, P03 Fase 2c). Default: tidak tahu.
    fn last_usage_limit_reset(&self) -> Option<i64> {
        None
    }
}

/// Intent auto-resume yang dipersist saat turn gagal karena limit usage —
/// dirantai ke `session_id` agar survive restart dan bisa dijalankan ulang.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PendingResume {
    pub session_id: String,
    pub prompt: String,
    /// Unix ms saat turn dijadwalkan dijalankan ulang.
    pub resume_at: i64,
    pub created_at: i64,
}

pub trait SessionRepoPort: Send + Sync {
    fn save(&self, record: &SessionRecord) -> Result<String>;
    fn list(&self, cwd: Option<&str>, limit: usize) -> Vec<SessionSummary>;
    fn load(&self, reference: &str) -> Option<SessionRecord>;
}

#[derive(Debug, Clone)]
pub struct UndoOutcome {
    pub ok: bool,
    pub reason: String,
    pub undone_count: usize,
    pub label: String,
    pub restored: Vec<String>,
    pub deleted: Vec<String>,
    pub skipped: Vec<String>,
}

pub trait CheckpointPort: Send + Sync {
    fn reset(&mut self, session_id: &str);
    fn begin_turn(&mut self, label: &str, convo_len: usize);
    fn capture_file(&mut self, abs_path: &Path);
    fn commit_turn(&mut self) -> bool;
    fn undo(&mut self, reference: Option<&str>, messages: &mut Vec<ChatMessage>) -> UndoOutcome;
    fn list_summaries(&self, _cwd: &Path) -> Vec<CheckpointSummary> {
        Vec::new()
    }
    fn format_list(&self, cwd: &Path) -> String;
    fn format_undo_result(&self, res: &UndoOutcome, cwd: &Path) -> String;
}

/// Checkpoint store yang dapat dibagi dengan subagent background (Arc<Mutex>)
/// agar setiap `write_file`/`edit_file` BG worker ikut ter-snapshot oleh
/// checkpoint turn induk yang sedang aktif (dapat dipulihkan via `/undo`).
pub type SharedCheckpoints = Arc<Mutex<dyn CheckpointPort>>;

/// Metadata satu git worktree (hasil `git worktree list --porcelain`).
#[derive(Debug, Clone)]
pub struct WorktreeInfo {
    pub path: String,
    pub branch: String,
    pub head: String,
}

/// Port isolasi thread-per-worktree: ferox membuat worktree git per sesi
/// agar beberapa agent bisa bekerja paralel tanpa saling menimpa.
#[async_trait]
pub trait WorktreePort: Send + Sync {
    /// Buat (atau pakai ulang) worktree untuk sesi; branch `ferox/<session_id>`.
    async fn create(&self, session_id: &str, repo_cwd: &Path) -> Result<PathBuf>;
    /// Daftar worktree milik repo di `repo_cwd`.
    async fn list(&self, repo_cwd: &Path) -> Result<Vec<WorktreeInfo>>;
    /// Hapus worktree pada `path` (git menolak bila masih ada perubahan).
    async fn remove(&self, path: &Path) -> Result<String>;
    /// Bersihkan referensi admin worktree yang direktorinya sudah hilang.
    async fn prune(&self, repo_cwd: &Path) -> Result<String>;
}

/// Pabrik `LlmPort` untuk delegate_task: subagent dapat berjalan di
/// provider/model lain sesuai argumen opsional tool `subagent`.
#[async_trait]
pub trait LlmFactoryPort: Send + Sync {
    async fn create(
        &self,
        provider: Option<String>,
        model: Option<String>,
    ) -> Result<Arc<dyn LlmPort>>;
}

pub trait ConfigStorePort: Send + Sync {
    fn load_preferences(&self) -> UserPreferences;
    fn save_preferences(&self, prefs: &UserPreferences);
    fn load_permissions(&self, cwd: &Path) -> PermissionRules;
    fn load_history(&self) -> Vec<String>;
    fn append_history(&self, entry: &str);
    /// Intent auto-resume setelah limit usage (P03 Fase 2c).
    fn load_pending_resume(&self) -> Option<PendingResume> {
        None
    }
    fn save_pending_resume(&self, _pending: &Option<PendingResume>) {}
    /// Tugas terjadwal (P03 Fase 2d).
    fn load_schedules(&self) -> Vec<crate::domain::schedule::ScheduleTask> {
        Vec::new()
    }
    fn save_schedules(&self, _tasks: &[crate::domain::schedule::ScheduleTask]) {}
    fn reset_all(&self) -> Result<()> {
        Ok(())
    }
}

/// Hasil pencarian skill publik dari direktori `https://skills.sh/`.
#[derive(Debug, Clone)]
pub struct RemoteSkillEntry {
    pub id: String,
    pub source: String,
    pub skill_id: String,
    pub name: String,
    pub installs: u64,
}

#[derive(Debug, Clone)]
pub struct SkillInstallOutcome {
    pub installed: Vec<String>,
    pub target_dir: String,
}

pub trait SkillRepoPort: Send + Sync {
    fn discover(&self, cwd: &Path) -> Vec<SkillInfo>;
    fn load(&self, cwd: &Path, name: &str) -> Option<String>;
}

#[async_trait]
pub trait SkillRegistryPort: Send + Sync {
    async fn search(&self, query: &str, limit: usize) -> Result<Vec<RemoteSkillEntry>>;
    async fn install(&self, spec: &str, cwd: &Path, global: bool) -> Result<SkillInstallOutcome>;
    fn remove(&self, name: &str, cwd: &Path, global: bool) -> Result<bool>;
}

pub trait ProjectContextPort: Send + Sync {
    fn load_context(&self, cwd: &Path) -> String;
}

#[async_trait]
pub trait McpGatewayPort: Send + Sync {
    async fn reload(&mut self);
    fn tool_defs(&self) -> Vec<Value>;
    fn is_mcp_tool(&self, name: &str) -> bool;
    async fn call_tool(&self, name: &str, args: &Value) -> String;
    fn format_status(&self) -> String;
    fn connected_count(&self) -> usize;
    fn close_all(&mut self);
}

#[async_trait]
pub trait ShellRunnerPort: Send + Sync {
    async fn exec_direct(
        &self,
        command: &str,
        cwd: &Path,
        timeout_ms: u64,
        max_bytes: usize,
        on_output: Option<OutputFn<'_>>,
    ) -> String;

    async fn exec_sandboxed(
        &self,
        command: &str,
        cwd: &Path,
        timeout_ms: u64,
        max_bytes: usize,
        on_output: Option<OutputFn<'_>>,
    ) -> String;

    fn format_sandbox_status(&self, enabled: bool) -> String;
}

#[async_trait]
pub trait WebClientPort: Send + Sync {
    async fn fetch(&self, url: &str, max_chars: usize, allow_private: bool) -> String;
    async fn search(&self, query: &str, max_results: usize, allow_private: bool) -> String;
}

#[async_trait]
pub trait FsToolsPort: Send + Sync {
    fn read_file(&self, args: &Value, cwd: &Path) -> Result<String>;
    async fn write_file(
        &self,
        args: &Value,
        cwd: &Path,
        mode: PermissionMode,
        confirm: ConfirmFn<'_>,
        on_before_write: Option<BeforeWriteFn<'_>>,
    ) -> Result<String>;
    async fn edit_file(
        &self,
        args: &Value,
        cwd: &Path,
        mode: PermissionMode,
        confirm: ConfirmFn<'_>,
        on_before_write: Option<BeforeWriteFn<'_>>,
    ) -> Result<String>;
    fn list_dir(&self, args: &Value, cwd: &Path) -> Result<String>;
    fn glob(&self, args: &Value, cwd: &Path) -> Result<String>;
    fn grep(&self, args: &Value, cwd: &Path) -> Result<String>;
    /// Daftar file relatif workspace (mematuhi `.gitignore`) untuk autocomplete `@file`.
    fn list_workspace_files(&self, _cwd: &Path, _limit: usize) -> Vec<String> {
        Vec::new()
    }
    /// Validasi & normalisasi direktori target untuk `/cd <path>`.
    fn resolve_dir(&self, cwd: &Path, raw: &str) -> Result<PathBuf> {
        Ok(cwd.join(raw))
    }
}

#[derive(Debug, Clone)]
pub struct BackgroundSubagentRequest {
    pub role: String,
    pub task: String,
    pub skill: Option<String>,
    pub cwd: PathBuf,
    pub sandbox: bool,
    /// Mode izin sesi induk saat spawn (agar kebijakan konfirmasi konsisten).
    pub mode: PermissionMode,
    /// delegate_task: provider/model kustom untuk subagent background.
    pub provider: Option<String>,
    pub model: Option<String>,
}

#[derive(Debug, Clone)]
pub struct BackgroundSubagentInfo {
    pub id: usize,
    pub role: String,
    pub task: String,
}

/// Port opsional untuk menjalankan & mengendalikan subagent secara asinkron di background (mis. TUI).
pub trait BackgroundSubagentSpawner: Send + Sync {
    fn spawn(&self, req: BackgroundSubagentRequest) -> Result<usize, String>;
    fn list_running(&self) -> Vec<BackgroundSubagentInfo> {
        Vec::new()
    }
    fn stop(&self, _id: Option<usize>) -> Result<Vec<usize>, String> {
        Ok(Vec::new())
    }
}

#[async_trait]
pub trait UpdaterPort: Send + Sync {
    /// Cek versi terbaru di GitHub Releases (`force=false` memakai cache lokal agar 0ms & hemat kuota).
    async fn check_update(&self, force: bool) -> Result<Option<UpdateInfo>>;
    /// Unduh rilis terbaru sesuai OS/CPU, verifikasi SHA-256, dan timpa binary aktif secara atomik.
    async fn self_update(&self) -> Result<UpdateOutcome>;
}
