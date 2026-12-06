//! Infrastructure FS Tools — adapter operasi filesystem (`read_file`, `write_file`, `edit_file`, `list_dir`, `glob`, `grep`).

use crate::domain::policy::diff::diff_text;
use crate::domain::policy::glob::glob_to_regex;
use crate::domain::policy::security::PermissionMode;
use crate::domain::ports::{BeforeWriteFn, ConfirmFn, FsToolsPort};
use anyhow::Result;
use async_trait::async_trait;
use ignore::WalkBuilder;
use regex::Regex;
use serde_json::Value;
use std::fs;
use std::path::{Path, PathBuf};

const MAX_READ_BYTES: u64 = 256 * 1024;
const MAX_WALK_FILES: usize = 5000;
const MAX_RESULTS: usize = 200;

pub struct StdFsTools;

fn expand_tilde(raw: &str) -> Option<PathBuf> {
    if raw == "~" || raw.starts_with("~/") || raw.starts_with("~\\") {
        let home = std::env::var("HOME")
            .or_else(|_| std::env::var("USERPROFILE"))
            .ok()?;
        if raw == "~" {
            return Some(PathBuf::from(home));
        }
        return Some(PathBuf::from(home).join(&raw[2..]));
    }
    None
}

fn resolve_path(cwd: &Path, raw: &str) -> PathBuf {
    if let Some(expanded) = expand_tilde(raw) {
        return expanded;
    }
    let p = Path::new(raw);
    if p.is_absolute() {
        p.to_path_buf()
    } else {
        cwd.join(p)
    }
}

/// True bila target tulis berada di dalam direktori kerja sesi.
/// File existing di-kanonikalisasi (menangkap symlink yang keluar dari cwd);
/// file baru memakai parent yang di-kanonikalisasi.
fn is_within_cwd(cwd: &Path, p: &Path) -> bool {
    let cwd_abs = fs::canonicalize(cwd).unwrap_or_else(|_| cwd.to_path_buf());
    let p_abs = if fs::symlink_metadata(p).is_ok() {
        fs::canonicalize(p).unwrap_or_else(|_| p.to_path_buf())
    } else {
        let parent = p.parent().unwrap_or(p);
        fs::canonicalize(parent)
            .map(|abs| abs.join(p.file_name().unwrap_or_default()))
            .unwrap_or_else(|_| p.to_path_buf())
    };
    // Fallback leksikal: parent belum ada / cwd non-kanonik (mis. /var → /private/var
    // di macOS) tidak boleh memicu prompt palsu untuk tulisan dalam cwd.
    p_abs.starts_with(&cwd_abs) || p.starts_with(cwd)
}

/// Tulis atomik: temp file di direktori target lalu `rename` — crash/kill di
/// tengah penulisan tidak menyisakan file terpotong. Target yang berupa
/// symlink diikuti (pola dotfiles) agar file aslinya yang diganti atomik,
/// bukan symlink-nya yang diganti file biasa.
fn write_atomic(path: &Path, content: &[u8]) -> std::io::Result<()> {
    let target = if fs::symlink_metadata(path).is_ok() {
        fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf())
    } else {
        path.to_path_buf()
    };
    let dir = target.parent().unwrap_or(Path::new("."));
    let name = target
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_else(|| "file".to_string());
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.subsec_nanos())
        .unwrap_or(0);
    let tmp = dir.join(format!(
        ".{name}.ferox-tmp-{}-{nanos}",
        std::process::id()
    ));
    let res = fs::write(&tmp, content).and_then(|_| fs::rename(&tmp, &target));
    if res.is_err() {
        let _ = fs::remove_file(&tmp);
    }
    res
}

/// Pemindaian file mematuhi `.gitignore`, `.git/info/exclude`, dan melewati direktori build/VCS.
fn walk_files(root: &Path, limit: usize) -> Vec<String> {
    let mut out = Vec::new();
    let max_files = limit.min(MAX_WALK_FILES);
    let mut builder = WalkBuilder::new(root);
    builder
        .hidden(true)
        .git_ignore(true)
        .git_global(true)
        .git_exclude(true)
        .ignore(true)
        .require_git(false)
        .follow_links(false)
        .filter_entry(|e| {
            if e.depth() == 0 {
                return true;
            }
            if e.file_type().map(|t| t.is_dir()).unwrap_or(false) {
                let name = e.file_name().to_string_lossy();
                if matches!(
                    name.as_ref(),
                    "node_modules" | "vendor" | ".git" | "target" | ".next" | "dist" | ".venv" | "__pycache__"
                ) {
                    return false;
                }
            }
            true
        });

    for entry in builder.build().flatten() {
        if out.len() >= max_files {
            break;
        }
        if entry.file_type().map(|t| t.is_file()).unwrap_or(false) {
            if let Ok(rel) = entry.path().strip_prefix(root) {
                out.push(rel.to_string_lossy().replace('\\', "/"));
            }
        }
    }
    out
}

/// Fallback pencocokan unik berbasis baris (mengabaikan perbedaan spasi/indentasi tipis)
/// hanya bila tepat 1 blok yang cocok agar edit tidak pernah ambigu.
fn apply_unique_trimmed_edit(src: &str, old_str: &str, new_str: &str) -> Option<String> {
    let old_lines: Vec<&str> = old_str.lines().collect();
    if old_lines.is_empty() {
        return None;
    }
    let old_trimmed: Vec<&str> = old_lines.iter().map(|l| l.trim()).collect();
    if old_trimmed.iter().all(|l| l.is_empty()) {
        return None;
    }

    // Kumpulkan rentang byte tiap baris (termasuk line ending `\n` / `\r\n`)
    let mut line_spans: Vec<(usize, usize, &str)> = Vec::new();
    let mut pos = 0usize;
    for seg in src.split_inclusive('\n') {
        let end = pos + seg.len();
        let body = seg.trim_end_matches(['\r', '\n']);
        line_spans.push((pos, end, body));
        pos = end;
    }
    if pos < src.len() {
        line_spans.push((pos, src.len(), &src[pos..]));
    }
    if line_spans.len() < old_trimmed.len() {
        return None;
    }

    let mut matches: Vec<(usize, usize, String)> = Vec::new();
    let n = old_trimmed.len();
    for i in 0..=(line_spans.len() - n) {
        let mut ok = true;
        for j in 0..n {
            if line_spans[i + j].2.trim() != old_trimmed[j] {
                ok = false;
                break;
            }
        }
        if ok {
            let start_b = line_spans[i].0;
            let end_b = line_spans[i + n - 1].1;
            let file_indent: String = line_spans[i]
                .2
                .chars()
                .take_while(|c| c.is_whitespace())
                .collect();
            matches.push((start_b, end_b, file_indent));
            if matches.len() > 1 {
                return None;
            }
        }
    }

    let (start_b, end_b, file_indent) = matches.pop()?;
    let old_indent: String = old_lines[0]
        .chars()
        .take_while(|c| c.is_whitespace())
        .collect();
    let eol = if src[start_b..end_b].contains("\r\n") {
        "\r\n"
    } else {
        "\n"
    };
    let trailing_nl = src[start_b..end_b].ends_with('\n');

    let mut adjusted = String::new();
    if !new_str.is_empty() {
        let new_lines: Vec<&str> = new_str.lines().collect();
        for (idx, line) in new_lines.iter().enumerate() {
            if idx > 0 {
                adjusted.push_str(eol);
            }
            if line.trim().is_empty() {
                continue;
            }
            let stripped = line.strip_prefix(&old_indent).unwrap_or(line);
            adjusted.push_str(&file_indent);
            adjusted.push_str(stripped);
        }
        if trailing_nl && !adjusted.ends_with('\n') {
            adjusted.push_str(eol);
        }
    }

    let mut next = String::with_capacity(src.len() + adjusted.len());
    next.push_str(&src[..start_b]);
    next.push_str(&adjusted);
    next.push_str(&src[end_b..]);
    Some(next)
}

#[async_trait]
impl FsToolsPort for StdFsTools {
    fn read_file(&self, args: &Value, cwd: &Path) -> Result<String> {
        let raw = args.get("path").and_then(|v| v.as_str()).unwrap_or("").trim();
        if raw.is_empty() {
            return Ok("ERROR: path is required".to_string());
        }
        let p = resolve_path(cwd, raw);
        let meta = fs::metadata(&p)?;
        if meta.is_dir() {
            return Ok(format!("ERROR: \"{raw}\" is a directory, use list_dir instead"));
        }
        if !meta.is_file() {
            return Ok(format!("ERROR: \"{raw}\" is not a regular file"));
        }
        if meta.len() > MAX_READ_BYTES {
            return Ok(format!("[file too large: {} bytes]", meta.len()));
        }
        Ok(fs::read_to_string(&p)?)
    }

    async fn write_file(
        &self,
        args: &Value,
        cwd: &Path,
        mode: PermissionMode,
        confirm: ConfirmFn<'_>,
        mut on_before_write: Option<BeforeWriteFn<'_>>,
    ) -> Result<String> {
        let raw = args.get("path").and_then(|v| v.as_str()).unwrap_or("").trim();
        if raw.is_empty() {
            return Ok("ERROR: path is required".to_string());
        }
        let Some(content) = args.get("content").and_then(|v| v.as_str()) else {
            return Ok("ERROR: content must be a string".to_string());
        };
        let p = resolve_path(cwd, raw);
        // File BARU di luar direktori kerja = jalur escape sandbox paling murah
        // (mis. /Library/LaunchAgents/...). Tetap wajib konfirmasi bahkan di
        // AutoAcceptEdits; hanya FullAccess (tanpa prompt) yang melewatinya.
        if fs::symlink_metadata(&p).is_err()
            && !is_within_cwd(cwd, &p)
            && !matches!(mode, PermissionMode::FullAccess)
            && !confirm(format!("Create new file OUTSIDE the working directory: {raw}?")).await
        {
            return Ok("CANCELLED by user (outside-cwd write)".to_string());
        }
        if fs::symlink_metadata(&p).is_ok() {
            if let Ok(existing) = fs::read_to_string(&p) {
                if existing == content {
                    return Ok(format!("unchanged {raw} (content identical)"));
                }
                if !mode.allows_auto_edit() {
                    let diff = diff_text(&existing, content, 40).unwrap_or_else(|| {
                        format!(
                            "({} → {} lines, too large for diff preview)",
                            existing.lines().count(),
                            content.lines().count()
                        )
                    });
                    if !confirm(format!("Overwrite {raw}?\n{diff}")).await {
                        return Ok("CANCELLED by user".to_string());
                    }
                }
            } else if !mode.allows_auto_edit()
                && !confirm(format!("Overwrite existing binary/non-UTF-8 file {raw}?")).await
            {
                return Ok("CANCELLED by user".to_string());
            }
        }
        if let Some(cb) = on_before_write.as_mut() {
            cb(&p);
        }
        if let Some(parent) = p.parent() {
            fs::create_dir_all(parent)?;
        }
        write_atomic(&p, content.as_bytes())?;
        Ok(format!("wrote {raw} ({} bytes)", content.len()))
    }

    async fn edit_file(
        &self,
        args: &Value,
        cwd: &Path,
        mode: PermissionMode,
        confirm: ConfirmFn<'_>,
        mut on_before_write: Option<BeforeWriteFn<'_>>,
    ) -> Result<String> {
        let raw = args.get("path").and_then(|v| v.as_str()).unwrap_or("").trim();
        if raw.is_empty() {
            return Ok("ERROR: path is required".to_string());
        }
        let old_str = args.get("old_string").and_then(|v| v.as_str()).unwrap_or("");
        if old_str.is_empty() {
            return Ok("ERROR: old_string must be a non-empty string".to_string());
        }
        let Some(new_str) = args.get("new_string").and_then(|v| v.as_str()) else {
            return Ok("ERROR: new_string must be a string".to_string());
        };
        let replace_all = args
            .get("replace_all")
            .and_then(|v| v.as_bool())
            .unwrap_or(false);

        let p = resolve_path(cwd, raw);
        let src = fs::read_to_string(&p)?;
        let count = src.matches(old_str).count();
        let (next, effective_count, fuzzy_used) = if count == 0 {
            if !replace_all {
                if let Some(patched) = apply_unique_trimmed_edit(&src, old_str, new_str) {
                    (patched, 1usize, true)
                } else {
                    return Ok(format!(
                        "ERROR: old_string not found in {raw}. Read the file again and copy the text exactly, including whitespace."
                    ));
                }
            } else {
                return Ok(format!(
                    "ERROR: old_string not found in {raw}. Read the file again and copy the text exactly, including whitespace."
                ));
            }
        } else if count > 1 && !replace_all {
            return Ok(format!(
                "ERROR: old_string occurs {count} times in {raw}. Add surrounding context to make it unique, or set replace_all=true."
            ));
        } else {
            // Rust `str::replace` / `str::replacen` adalah literal 100% (tidak mengkorupsi `$&`/`$$`/`$1`).
            let replaced = if replace_all && count > 1 {
                src.replace(old_str, new_str)
            } else {
                src.replacen(old_str, new_str, 1)
            };
            (replaced, count, false)
        };

        let diff = diff_text(&src, &next, 40).unwrap_or_else(|| {
            format!(
                "({} → {} lines, too large for diff preview)",
                src.lines().count(),
                next.lines().count()
            )
        });
        // Auto-accept edits: dalam AutoAcceptEdits/FullAccess, edit tanpa dialog.
        if !mode.allows_auto_edit() && !confirm(format!("Edit {raw}?\n{diff}")).await {
            return Ok("CANCELLED by user".to_string());
        }
        if let Some(cb) = on_before_write.as_mut() {
            cb(&p);
        }
        write_atomic(&p, next.as_bytes())?;
        let fuzzy_note = if fuzzy_used { " (whitespace-tolerant match)" } else { "" };
        Ok(format!(
            "edited {raw} ({effective_count} occurrence{} replaced{fuzzy_note})",
            if effective_count > 1 { "s" } else { "" }
        ))
    }

    fn list_dir(&self, args: &Value, cwd: &Path) -> Result<String> {
        let raw = args.get("path").and_then(|v| v.as_str()).unwrap_or(".");
        let p = resolve_path(cwd, if raw.is_empty() { "." } else { raw });
        let mut entries: Vec<String> = fs::read_dir(&p)?
            .flatten()
            .map(|e| {
                let kind = if e.file_type().map(|t| t.is_dir()).unwrap_or(false) {
                    "d"
                } else {
                    "-"
                };
                format!("{kind} {}", e.file_name().to_string_lossy())
            })
            .collect();
        entries.sort();
        let total = entries.len();
        entries.truncate(MAX_RESULTS);
        if entries.is_empty() {
            Ok("(empty)".to_string())
        } else if total > MAX_RESULTS {
            Ok(format!("{}\n(...{} more)", entries.join("\n"), total - MAX_RESULTS))
        } else {
            Ok(entries.join("\n"))
        }
    }

    fn glob(&self, args: &Value, cwd: &Path) -> Result<String> {
        let pat = args.get("pattern").and_then(|v| v.as_str()).unwrap_or("").trim();
        if pat.is_empty() {
            return Ok("ERROR: pattern is required".to_string());
        }
        let base_raw = args.get("path").and_then(|v| v.as_str()).unwrap_or(".");
        let base = resolve_path(cwd, base_raw);
        let re = glob_to_regex(pat)?;
        let hits: Vec<String> = walk_files(&base, MAX_WALK_FILES)
            .into_iter()
            .filter(|f| re.is_match(f))
            .collect();
        if hits.is_empty() {
            return Ok("(no matches)".to_string());
        }
        let shown = &hits[..hits.len().min(MAX_RESULTS)];
        let mut out = shown.join("\n");
        if hits.len() > shown.len() {
            out.push_str(&format!("\n(...{} more)", hits.len() - shown.len()));
        }
        Ok(out)
    }

    fn grep(&self, args: &Value, cwd: &Path) -> Result<String> {
        let pat = args.get("pattern").and_then(|v| v.as_str()).unwrap_or("");
        if pat.is_empty() {
            return Ok("ERROR: pattern is required".to_string());
        }
        let re = Regex::new(pat)?;
        let base_raw = args.get("path").and_then(|v| v.as_str()).unwrap_or(".");
        let target = resolve_path(cwd, base_raw);
        let meta = fs::metadata(&target)?;
        let is_single_file = meta.is_file();

        let files: Vec<(String, PathBuf)> = if is_single_file {
            let display = target
                .strip_prefix(cwd)
                .map(|r| r.to_string_lossy().replace('\\', "/"))
                .ok()
                .filter(|s| !s.is_empty())
                .unwrap_or_else(|| {
                    target
                        .file_name()
                        .map(|n| n.to_string_lossy().into_owned())
                        .unwrap_or_else(|| base_raw.to_string())
                });
            vec![(display, target.clone())]
        } else {
            walk_files(&target, MAX_WALK_FILES)
                .into_iter()
                .map(|rel| {
                    let full = target.join(&rel);
                    (rel, full)
                })
                .collect()
        };

        let name_re = match args.get("include").and_then(|v| v.as_str()).filter(|s| !s.is_empty()) {
            Some(inc) => Some(glob_to_regex(inc)?),
            None => None,
        };

        let mut lines = Vec::new();
        for (display, full) in files {
            if let Some(ref nre) = name_re {
                let base_name = full
                    .file_name()
                    .map(|n| n.to_string_lossy().into_owned())
                    .unwrap_or_default();
                if !nre.is_match(&base_name) {
                    continue;
                }
            }
            let Ok(m) = fs::metadata(&full) else {
                continue;
            };
            if !m.is_file() || m.len() > 2 * 1024 * 1024 {
                continue;
            }
            let Ok(content) = fs::read_to_string(&full) else {
                continue;
            };
            for (idx, line) in content.lines().enumerate() {
                if lines.len() >= MAX_RESULTS {
                    break;
                }
                if re.is_match(line) {
                    let clip: String = line.chars().take(200).collect();
                    lines.push(format!("{display}:{}: {clip}", idx + 1));
                }
            }
            if lines.len() >= MAX_RESULTS {
                break;
            }
        }

        if lines.is_empty() {
            Ok("(no matches)".to_string())
        } else {
            Ok(lines.join("\n"))
        }
    }

    fn list_workspace_files(&self, cwd: &Path, limit: usize) -> Vec<String> {
        let mut files = walk_files(cwd, limit);
        files.sort();
        files
    }

    fn resolve_dir(&self, cwd: &Path, raw: &str) -> Result<PathBuf> {
        let trimmed = raw.trim();
        let candidate = if trimmed.is_empty() {
            cwd.to_path_buf()
        } else {
            resolve_path(cwd, trimmed)
        };
        if !candidate.exists() {
            anyhow::bail!("direktori tidak ditemukan: {}", candidate.display());
        }
        if !candidate.is_dir() {
            anyhow::bail!("bukan direktori: {}", candidate.display());
        }
        Ok(fs::canonicalize(&candidate).unwrap_or(candidate))
    }
}
