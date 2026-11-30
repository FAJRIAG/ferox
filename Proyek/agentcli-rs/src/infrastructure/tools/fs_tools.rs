//! Infrastructure FS Tools — adapter operasi filesystem (`read_file`, `write_file`, `edit_file`, `list_dir`, `glob`, `grep`).

use crate::domain::policy::diff::diff_text;
use crate::domain::policy::glob::glob_to_regex;
use crate::domain::ports::{BeforeWriteFn, ConfirmFn, FsToolsPort};
use anyhow::Result;
use async_trait::async_trait;
use regex::Regex;
use serde_json::Value;
use std::fs;
use std::path::{Path, PathBuf};
use walkdir::WalkDir;

const MAX_READ_BYTES: u64 = 256 * 1024;
const MAX_WALK_FILES: usize = 5000;
const MAX_RESULTS: usize = 200;

pub struct StdFsTools;

fn resolve_path(cwd: &Path, raw: &str) -> PathBuf {
    let p = Path::new(raw);
    if p.is_absolute() {
        p.to_path_buf()
    } else {
        cwd.join(p)
    }
}

fn walk_files(root: &Path) -> Vec<String> {
    let mut out = Vec::new();
    let iter = WalkDir::new(root)
        .follow_links(false)
        .into_iter()
        .filter_entry(|e| {
            if e.depth() == 0 {
                return true;
            }
            if e.file_type().is_dir() {
                let name = e.file_name().to_string_lossy();
                if matches!(name.as_ref(), "node_modules" | ".git" | "target") || name.starts_with('.') {
                    return false;
                }
            }
            true
        });

    for entry in iter.flatten() {
        if out.len() >= MAX_WALK_FILES {
            break;
        }
        if entry.file_type().is_file() {
            if let Ok(rel) = entry.path().strip_prefix(root) {
                out.push(rel.to_string_lossy().replace('\\', "/"));
            }
        }
    }
    out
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
        if meta.len() > MAX_READ_BYTES {
            return Ok(format!("[file too large: {} bytes]", meta.len()));
        }
        Ok(fs::read_to_string(&p)?)
    }

    async fn write_file(
        &self,
        args: &Value,
        cwd: &Path,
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
        let old = fs::read_to_string(&p).ok();
        if let Some(ref existing) = old {
            if existing == content {
                return Ok(format!("unchanged {raw} (content identical)"));
            }
            let diff = diff_text(existing, content, 40).unwrap_or_else(|| {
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
        if let Some(cb) = on_before_write.as_mut() {
            cb(&p);
        }
        if let Some(parent) = p.parent() {
            fs::create_dir_all(parent)?;
        }
        fs::write(&p, content)?;
        Ok(format!("wrote {raw} ({} bytes)", content.len()))
    }

    async fn edit_file(
        &self,
        args: &Value,
        cwd: &Path,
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
        if count == 0 {
            return Ok(format!(
                "ERROR: old_string not found in {raw}. Read the file again and copy the text exactly, including whitespace."
            ));
        }
        if count > 1 && !replace_all {
            return Ok(format!(
                "ERROR: old_string occurs {count} times in {raw}. Add surrounding context to make it unique, or set replace_all=true."
            ));
        }

        // Rust `str::replace` / `str::replacen` adalah literal 100% (tidak mengkorupsi `$&`/`$$`/`$1`).
        let next = if replace_all && count > 1 {
            src.replace(old_str, new_str)
        } else {
            src.replacen(old_str, new_str, 1)
        };

        let diff = diff_text(&src, &next, 40).unwrap_or_else(|| {
            format!(
                "({} → {} lines, too large for diff preview)",
                src.lines().count(),
                next.lines().count()
            )
        });
        if !confirm(format!("Edit {raw}?\n{diff}")).await {
            return Ok("CANCELLED by user".to_string());
        }
        if let Some(cb) = on_before_write.as_mut() {
            cb(&p);
        }
        fs::write(&p, &next)?;
        Ok(format!(
            "edited {raw} ({count} occurrence{} replaced)",
            if count > 1 { "s" } else { "" }
        ))
    }

    fn list_dir(&self, args: &Value, cwd: &Path) -> Result<String> {
        let raw = args.get("path").and_then(|v| v.as_str()).unwrap_or(".");
        let p = resolve_path(cwd, if raw.is_empty() { "." } else { raw });
        let mut entries: Vec<String> = fs::read_dir(&p)?
            .flatten()
            .take(MAX_RESULTS)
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
        if entries.is_empty() {
            Ok("(empty)".to_string())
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
        let hits: Vec<String> = walk_files(&base)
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
            walk_files(&target)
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
}
