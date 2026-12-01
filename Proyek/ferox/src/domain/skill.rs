//! Domain Skill — parser frontmatter minimal & katalog ringkas Agent Skills.

use std::collections::HashMap;

#[derive(Debug, Clone)]
pub struct SkillInfo {
    pub name: String,
    pub description: String,
    pub body: String,
    pub source: String,
}

/// Pisahkan frontmatter (`--- ... ---`) dari isi markdown.
pub fn parse_frontmatter(text: &str) -> (HashMap<String, String>, String) {
    let normalized = text.replace("\r\n", "\n");
    let Some(rest) = normalized.strip_prefix("---\n") else {
        return (HashMap::new(), text.to_string());
    };
    let mut head_lines: Vec<&str> = Vec::new();
    let mut offset = 0usize;
    let mut found_end = None;
    for seg in rest.split_inclusive('\n') {
        let line = seg.trim_end_matches('\n');
        offset += seg.len();
        if line == "---" {
            found_end = Some(offset);
            break;
        }
        head_lines.push(line);
    }
    if found_end.is_none() && rest.ends_with("---") {
        // Handle closing `---` on EOF without trailing newline
        let last_start = rest.rfind('\n').map(|i| i + 1).unwrap_or(0);
        if &rest[last_start..] == "---" {
            found_end = Some(rest.len());
            head_lines = rest[..last_start].lines().collect();
        }
    }
    let Some(body_start) = found_end else {
        return (HashMap::new(), text.to_string());
    };
    let body = rest[body_start..].to_string();

    let mut meta = HashMap::new();
    for line in head_lines {
        if let Some((k, v)) = line.split_once(':') {
            let key = k.trim();
            if key.is_empty() {
                continue;
            }
            let t = v.trim();
            let val = if (t.starts_with('"') && t.ends_with('"') && t.len() >= 2)
                || (t.starts_with('\'') && t.ends_with('\'') && t.len() >= 2)
            {
                t[1..t.len() - 1].to_string()
            } else {
                t.to_string()
            };
            meta.insert(key.to_string(), val);
        }
    }
    (meta, body)
}

/// Susun daftar katalog skill untuk disisipkan ke system prompt.
pub fn format_skill_catalog(skills: &[SkillInfo]) -> String {
    skills
        .iter()
        .map(|s| {
            let desc: String = s.description.chars().take(200).collect();
            format!("- {}: {}", s.name, desc)
        })
        .collect::<Vec<_>>()
        .join("\n")
}
