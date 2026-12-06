//! Infrastructure Persistence — backend checkpoint berbasis hidden git refs.
//!
//! Snapshot tiap turn disimpan sebagai commit di `refs/ferox/<session>/<id>` —
//! tidak pernah menambah commit di branch pengguna. Keuntungan vs file JSON:
//! isi blob ter-deduplikasi oleh git, file binary aman, dan riwayat bisa
//! diinspeksi dengan `git rev-list refs/ferox/...`. Direktori non-git tetap
//! memakai `FileCheckpointStore` (dipilih di Composition Root).

use crate::domain::conversation::message::ChatMessage;
use crate::domain::conversation::session::validate_session_id;
use crate::domain::ports::{CheckpointPort, CheckpointSummary, UndoOutcome};
use anyhow::{anyhow, Result};
use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::Command;

const MAX_CHECKPOINTS: usize = 30;
const MAX_SNAPSHOT_BYTES: u64 = 512 * 1024;
/// Awalan namespace ref tersembunyi milik ferox (tidak pernah menyentuh branch user).
const REF_PREFIX: &str = "refs/ferox";

#[derive(Debug, Clone, Serialize, Deserialize)]
struct CheckpointMeta {
    label: String,
    #[serde(rename = "convoLength")]
    convo_length: usize,
    /// Path relatif repo yang ter-snapshot pada checkpoint ini.
    #[serde(default)]
    files: Vec<String>,
    /// File yang saat capture BELUM ada → saat undo harus dihapus.
    #[serde(default)]
    deleted: Vec<String>,
    /// File yang tidak bisa di-snapshot (di luar repo / terlalu besar).
    #[serde(default)]
    skipped: Vec<String>,
}

struct Draft {
    label: String,
    convo_length: usize,
    /// path absolut → sha blob isi file SEBELUM ditulis (None = skipped).
    blobs: BTreeMap<String, Option<String>>,
    /// path absolut → path relatif terhadap repo root (untuk tree entry).
    tree_rel: BTreeMap<String, String>,
    deleted: Vec<String>,
    skipped: Vec<String>,
}

pub struct GitCheckpointStore {
    session_id: String,
    /// Root repo git tempat semua operasi plumbing dijalankan.
    repo: PathBuf,
    draft: Option<Draft>,
}

impl GitCheckpointStore {
    pub fn new(session_id: &str, repo: PathBuf) -> Self {
        let mut s = Self {
            session_id: String::new(),
            // Kanonikalisasi: di macOS /var → /private/var — tanpa ini
            // strip_prefix path file yang di-canonicalize akan gagal.
            repo: std::fs::canonicalize(&repo).unwrap_or(repo),
            draft: None,
        };
        s.reset(session_id);
        s
    }

    fn git(&self, args: &[&str], stdin: Option<&str>) -> Result<String> {
        let mut child = Command::new("git")
            .arg("-C")
            .arg(&self.repo)
            .args(args)
            .stdin(if stdin.is_some() {
                std::process::Stdio::piped()
            } else {
                std::process::Stdio::null()
            })
            .stdout(std::process::Stdio::piped())
            .stderr(std::process::Stdio::piped())
            .spawn()
            .map_err(|e| anyhow!("gagal menjalankan git: {e}"))?;
        if let Some(input) = stdin {
            child
                .stdin
                .as_mut()
                .expect("stdin dipipe")
                .write_all(input.as_bytes())?;
        }
        let out = child.wait_with_output()?;
        let stdout = String::from_utf8_lossy(&out.stdout).trim().to_string();
        let stderr = String::from_utf8_lossy(&out.stderr).trim().to_string();
        if !out.status.success() {
            let detail = if stderr.is_empty() { stdout } else { stderr };
            return Err(anyhow!("git {}: {detail}", args.join(" ")));
        }
        Ok(stdout)
    }

    /// hash-object -w --stdin: simpan blob dari bytes (mendukung binary).
    fn store_blob(&self, path: &Path) -> Result<String> {
        let content = std::fs::read(path)?;
        let mut child = Command::new("git")
            .arg("-C")
            .arg(&self.repo)
            .args(["hash-object", "-w", "--stdin"])
            .stdin(std::process::Stdio::piped())
            .stdout(std::process::Stdio::piped())
            .stderr(std::process::Stdio::piped())
            .spawn()
            .map_err(|e| anyhow!("hash-object gagal dijalankan: {e}"))?;
        child
            .stdin
            .as_mut()
            .expect("stdin dipipe")
            .write_all(&content)?;
        let out = child.wait_with_output()?;
        if !out.status.success() {
            return Err(anyhow!(
                "hash-object gagal: {}",
                String::from_utf8_lossy(&out.stderr)
            ));
        }
        Ok(String::from_utf8_lossy(&out.stdout).trim().to_string())
    }

    fn ref_base(&self) -> String {
        format!("{REF_PREFIX}/{}", self.session_id)
    }

    /// Semua checkpoint refs sesi ini, terurut lama → baru:
    /// (refname, created_unix_detik, pesan commit = metadata JSON).
    fn list_refs(&self) -> Vec<(String, i64, String)> {
        let fmt = "%(refname)%00%(creatordate:unix)%00%(contents)";
        let raw = self
            .git(
                &["for-each-ref", &format!("--format={fmt}"), &self.ref_base()],
                None,
            )
            .unwrap_or_default();
        raw.lines()
            .filter(|l| !l.trim().is_empty())
            .filter_map(|line| {
                let mut it = line.splitn(3, '\u{0}');
                let refname = it.next()?.trim().to_string();
                let ts = it.next()?.trim().parse::<i64>().unwrap_or(0);
                let msg = it.next()?.to_string();
                Some((refname, ts, msg))
            })
            .collect()
    }

    fn parse_meta(msg: &str) -> Option<CheckpointMeta> {
        serde_json::from_str(msg.trim()).ok()
    }

    fn fail(reason: String) -> UndoOutcome {
        UndoOutcome {
            ok: false,
            reason,
            undone_count: 0,
            label: String::new(),
            restored: vec![],
            deleted: vec![],
            skipped: vec![],
        }
    }
}

impl CheckpointPort for GitCheckpointStore {
    fn reset(&mut self, session_id: &str) {
        self.session_id = validate_session_id(session_id).unwrap_or_else(|_| "default".to_string());
        self.draft = None;
    }

    fn begin_turn(&mut self, label: &str, convo_len: usize) {
        let clean_label: String = label
            .split_whitespace()
            .collect::<Vec<_>>()
            .join(" ")
            .chars()
            .take(60)
            .collect();
        self.draft = Some(Draft {
            label: clean_label,
            convo_length: convo_len,
            blobs: BTreeMap::new(),
            tree_rel: BTreeMap::new(),
            deleted: Vec::new(),
            skipped: Vec::new(),
        });
    }

    fn capture_file(&mut self, abs_path: &Path) {
        if self.draft.is_none() {
            return;
        }
        // File yang BELUM ada tidak bisa di-canonicalize → kanonikalisasi parent
        // (yang ada) lalu gabung nama file; tanpa ini path fallback (/var/...)
        // gagal strip_prefix terhadap repo kanonik (/private/var/...) di macOS.
        let norm = std::fs::canonicalize(abs_path).unwrap_or_else(|_| {
            let fallback = match abs_path.parent() {
                Some(parent) => std::fs::canonicalize(parent)
                    .map(|p| p.join(abs_path.file_name().unwrap_or_default())),
                None => Err(std::io::Error::other("tanpa parent")),
            };
            fallback.unwrap_or_else(|_| abs_path.to_path_buf())
        });
        let key = norm.to_string_lossy().into_owned();
        if self
            .draft
            .as_ref()
            .is_some_and(|d| d.blobs.contains_key(&key))
        {
            return;
        }
        // Hitung hasil capture TANPA meminjam draft (hindari borrow conflict).
        enum Capture {
            Blob { sha: String, rel: String },
            Deleted,
            Skipped,
        }
        let capture: Capture = {
            let rel = match norm.strip_prefix(&self.repo) {
                Ok(r) if !r.as_os_str().is_empty() => {
                    Some(r.to_string_lossy().replace('\\', "/"))
                }
                _ => None,
            };
            let Some(rel) = rel else {
                return;
            };
            match std::fs::metadata(abs_path) {
                Ok(meta) if !meta.is_file() => Capture::Skipped,
                Ok(meta) if meta.len() > MAX_SNAPSHOT_BYTES => Capture::Skipped,
                Ok(_) => match self.store_blob(abs_path) {
                    Ok(sha) => Capture::Blob { sha, rel },
                    Err(_) => Capture::Skipped,
                },
                Err(_) => Capture::Deleted,
            }
        };
        let Some(draft) = self.draft.as_mut() else {
            return;
        };
        match capture {
            Capture::Blob { sha, rel } => {
                draft.blobs.insert(key.clone(), Some(sha));
                draft.tree_rel.insert(key, rel);
            }
            Capture::Deleted => {
                draft.deleted.push(key.clone());
                draft.blobs.insert(key, None);
            }
            Capture::Skipped => draft.skipped.push(key),
        }
    }

    fn commit_turn(&mut self) -> bool {
        let Some(draft) = self.draft.take() else {
            return false;
        };
        if draft.blobs.is_empty() {
            return false;
        }
        (|| -> Result<()> {
            // 1. Bangun tree dari blob pre-write.
            let mut tree_input = String::new();
            for (abs, sha) in &draft.blobs {
                let Some(sha) = sha else { continue };
                let Some(rel) = draft.tree_rel.get(abs) else {
                    continue;
                };
                tree_input.push_str(&format!("100644 blob {sha}\t{rel}\n"));
            }
            let tree = self.git(&["mktree"], Some(&tree_input))?;
            // 2. Rangkai parent = checkpoint sebelumnya (riwayat bisa di-diff).
            let parent = self
                .list_refs()
                .last()
                .and_then(|(name, _, _)| name.rsplit('/').next().map(String::from));
            let meta = CheckpointMeta {
                label: draft.label.clone(),
                convo_length: draft.convo_length,
                files: draft.tree_rel.values().cloned().collect(),
                deleted: draft.deleted.clone(),
                skipped: draft.skipped.clone(),
            };
            let msg = serde_json::to_string(&meta)?;
            let commit = match parent {
                Some(p) => self.git(&["commit-tree", &tree, "-p", &p, "-m", &msg], None)?,
                None => self.git(&["commit-tree", &tree, "-m", &msg], None)?,
            };
            // 3. Simpan sebagai hidden ref (id = timestamp ms; +1 bila tabrakan).
            let mut id = Utc::now().timestamp_millis();
            let existing: BTreeSet<i64> = self
                .list_refs()
                .iter()
                .filter_map(|(n, _, _)| n.rsplit('/').next().and_then(|s| s.parse::<i64>().ok()))
                .collect();
            while existing.contains(&id) {
                id += 1;
            }
            self.git(
                &["update-ref", &format!("{}/{}", self.ref_base(), id), &commit],
                None,
            )?;
            // 4. Prune checkpoint terlama bila melewati batas.
            let mut refs = self.list_refs();
            if refs.len() > MAX_CHECKPOINTS {
                let excess = refs.len() - MAX_CHECKPOINTS;
                for (name, _, _) in refs.drain(..excess) {
                    let _ = self.git(&["update-ref", "-d", &name], None);
                }
            }
            Ok(())
        })()
        .inspect_err(|e| eprintln!("[ferox] checkpoint commit gagal: {e}"))
        .is_ok()
    }

    fn undo(&mut self, reference: Option<&str>, messages: &mut Vec<ChatMessage>) -> UndoOutcome {
        let refs = self.list_refs();
        if refs.is_empty() {
            return Self::fail("belum ada checkpoint untuk di-undo".to_string());
        }
        let target_idx = match reference.map(|s| s.trim()).filter(|s| !s.is_empty()) {
            None => refs.len() - 1,
            Some(raw) => match raw.parse::<usize>() {
                Ok(n) if n.to_string() == raw && n >= 1 && n <= refs.len() => n - 1,
                _ => {
                    return Self::fail(format!(
                        "checkpoint \"{raw}\" tidak valid (tersedia: 1..{})",
                        refs.len()
                    ))
                }
            },
        };

        let undone = (|| -> Result<UndoOutcome> {
            let (target_ref, _, target_msg) = &refs[target_idx];
            let target_meta =
                Self::parse_meta(target_msg).ok_or_else(|| anyhow!("metadata checkpoint rusak"))?;
            // Resolve nama ref → commit sha (refname berisi id timestamp, bukan sha).
            let target_commit = self.git(&["rev-parse", target_ref], None)?;

            // Pulihkan seluruh isi file pada checkpoint target.
            let ls = self.git(&["ls-tree", "-r", &target_commit], None)?;
            let mut restored = BTreeSet::new();
            for line in ls.lines().filter(|l| !l.trim().is_empty()) {
                // format: <mode> <type> <sha>\t<path>
                let Some((meta, path)) = line.split_once('\t') else {
                    continue;
                };
                let sha = meta.split_whitespace().nth(2).unwrap_or("");
                if sha.is_empty() {
                    continue;
                }
                let content = self.git(&["cat-file", "blob", sha], None)?;
                let dest = self.repo.join(path);
                if let Some(parent) = dest.parent() {
                    let _ = std::fs::create_dir_all(parent);
                }
                std::fs::write(&dest, content)?;
                restored.insert(dest.to_string_lossy().into_owned());
            }

            // File yang saat capture (target..terbaru) belum ada → dihapus.
            let mut deleted = BTreeSet::new();
            let mut skipped = BTreeSet::new();
            for (_, _, msg) in refs[target_idx..].iter() {
                let Some(meta) = Self::parse_meta(msg) else {
                    continue;
                };
                for p in &meta.deleted {
                    let p = Path::new(p);
                    if p.exists() {
                        let _ = std::fs::remove_file(p);
                    }
                    deleted.insert(p.to_string_lossy().into_owned());
                }
                for s in &meta.skipped {
                    skipped.insert(s.clone());
                }
            }
            for d in &deleted {
                restored.remove(d);
            }

            let undone_count = refs.len() - target_idx;
            // Checkpoint yang di-undo dianggap terkonsumsi → ref dibuang.
            for (name, _, _) in refs[target_idx..].iter() {
                let _ = self.git(&["update-ref", "-d", name], None);
            }
            if target_meta.convo_length >= 1 && target_meta.convo_length <= messages.len() {
                messages.truncate(target_meta.convo_length);
            }
            Ok(UndoOutcome {
                ok: true,
                reason: String::new(),
                undone_count,
                label: target_meta.label,
                restored: restored.into_iter().collect(),
                deleted: deleted.into_iter().collect(),
                skipped: skipped.into_iter().collect(),
            })
        })();
        undone.unwrap_or_else(|e| Self::fail(format!("undo git gagal: {e}")))
    }

    fn list_summaries(&self, cwd: &Path) -> Vec<CheckpointSummary> {
        self.list_refs()
            .iter()
            .enumerate()
            .filter_map(|(i, (_, ts, msg))| {
                let meta = Self::parse_meta(msg)?;
                Some(CheckpointSummary {
                    index: i + 1,
                    label: meta.label,
                    created_at: ts.saturating_mul(1000),
                    files: meta
                        .files
                        .iter()
                        .chain(meta.deleted.iter())
                        .map(|f| rel_display(cwd, f))
                        .collect(),
                })
            })
            .collect()
    }

    fn format_list(&self, cwd: &Path) -> String {
        let refs = self.list_refs();
        if refs.is_empty() {
            return "belum ada checkpoint pada sesi ini".to_string();
        }
        refs.iter()
            .enumerate()
            .filter_map(|(i, (_, ts, msg))| {
                let meta = Self::parse_meta(msg)?;
                let when = DateTime::from_timestamp_secs(*ts)
                    .map(|dt| dt.format("%Y-%m-%d %H:%M").to_string())
                    .unwrap_or_else(|| "?".to_string());
                let files: Vec<String> = meta
                    .files
                    .iter()
                    .chain(meta.deleted.iter())
                    .map(|f| rel_display(cwd, f))
                    .collect();
                Some(format!(
                    "{:>2}. [{}] \"{}\" ({} file: {})",
                    i + 1,
                    when,
                    meta.label,
                    files.len(),
                    files.join(", ")
                ))
            })
            .collect::<Vec<_>>()
            .join("\n")
    }

    fn format_undo_result(&self, res: &UndoOutcome, cwd: &Path) -> String {
        if !res.ok {
            return res.reason.clone();
        }
        let mut lines = vec![format!(
            "undo berhasil ({} checkpoint dikembalikan — \"{}\")",
            res.undone_count, res.label
        )];
        for f in &res.restored {
            lines.push(format!("  dipulihkan: {}", rel_display(cwd, f)));
        }
        for f in &res.deleted {
            lines.push(format!("  dihapus   : {}", rel_display(cwd, f)));
        }
        for f in &res.skipped {
            lines.push(format!("  dilewati  : {} (>512KB)", rel_display(cwd, f)));
        }
        lines.join("\n")
    }
}

fn rel_display(cwd: &Path, abs: &str) -> String {
    let p = Path::new(abs);
    p.strip_prefix(cwd)
        .ok()
        .map(|r| r.to_string_lossy().into_owned())
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| abs.to_string())
}
