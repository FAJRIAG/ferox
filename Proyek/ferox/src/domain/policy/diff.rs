//! Domain Policy — diff baris berbasis `similar` untuk preview konfirmasi write/edit.

use similar::{ChangeTag, TextDiff};

/// Hitung diff baris (`- old` / `+ new`), dibatasi `max_lines`.
pub fn diff_text(old_text: &str, new_text: &str, max_lines: usize) -> Option<String> {
    let old_count = old_text.lines().count();
    let new_count = new_text.lines().count();
    if old_count > 1500 || new_count > 1500 {
        return None;
    }

    let diff = TextDiff::from_lines(old_text, new_text);
    let mut ops = Vec::new();
    for change in diff.iter_all_changes() {
        match change.tag() {
            ChangeTag::Delete => ops.push(format!("- {}", change.value().trim_end_matches('\n'))),
            ChangeTag::Insert => ops.push(format!("+ {}", change.value().trim_end_matches('\n'))),
            ChangeTag::Equal => {}
        }
    }
    if ops.is_empty() {
        return Some("(no changes)".to_string());
    }
    let shown = &ops[..ops.len().min(max_lines)];
    let mut out = shown.join("\n");
    if ops.len() > shown.len() {
        out.push_str(&format!("\n... ({} more changed lines)", ops.len() - shown.len()));
    }
    Some(out)
}
