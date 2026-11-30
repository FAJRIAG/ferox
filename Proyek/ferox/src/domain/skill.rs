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
    let Some(end_idx) = rest.find("\n---") else {
        return (HashMap::new(), text.to_string());
    };
    let head = &rest[..end_idx];
    let after = &rest[end_idx + 4..];
    let body = after.strip_prefix('\n').unwrap_or(after).to_string();

    let mut meta = HashMap::new();
    for line in head.lines() {
        if let Some((k, v)) = line.split_once(':') {
            let key = k.trim();
            if key.is_empty() {
                continue;
            }
            let val = v.trim().trim_matches(|c| c == '"' || c == '\'').to_string();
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
