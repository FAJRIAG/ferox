//! Infrastructure Skills Repository — pemindaian `SKILL.md` (proyek > .agentcli > global > bawaan).

use crate::domain::ports::SkillRepoPort;
use crate::domain::skill::{parse_frontmatter, SkillInfo};
use crate::infrastructure::config::paths::{bundled_skills_dir, config_dir};
use std::collections::HashSet;
use std::fs;
use std::path::{Path, PathBuf};

pub struct FileSkillRepo;

impl SkillRepoPort for FileSkillRepo {
    fn discover(&self, cwd: &Path) -> Vec<SkillInfo> {
        let mut roots: Vec<PathBuf> = vec![
            cwd.join("skills"),
            cwd.join(".agentcli").join("skills"),
            config_dir().join("skills"),
        ];
        if let Some(bundled) = bundled_skills_dir() {
            roots.push(bundled);
        }

        let mut seen = HashSet::new();
        let mut skills = Vec::new();
        for root in roots {
            let Ok(rd) = fs::read_dir(&root) else {
                continue;
            };
            let mut entries: Vec<_> = rd.flatten().collect();
            entries.sort_by_key(|e| e.file_name());
            for entry in entries {
                let p = entry.path();
                if !p.is_dir() {
                    continue;
                }
                let skill_file = p.join("SKILL.md");
                let Ok(text) = fs::read_to_string(&skill_file) else {
                    continue;
                };
                let (meta, body) = parse_frontmatter(&text);
                let fallback_name = entry.file_name().to_string_lossy().into_owned();
                let name = meta.get("name").cloned().filter(|s| !s.is_empty()).unwrap_or(fallback_name);
                if !seen.insert(name.clone()) {
                    continue;
                }
                let description = meta
                    .get("description")
                    .cloned()
                    .filter(|s| !s.is_empty())
                    .unwrap_or_else(|| "(tanpa deskripsi)".to_string());
                skills.push(SkillInfo {
                    name,
                    description,
                    body,
                    source: p.to_string_lossy().into_owned(),
                });
            }
        }
        skills
    }

    fn load(&self, cwd: &Path, name: &str) -> Option<String> {
        self.discover(cwd)
            .into_iter()
            .find(|s| s.name == name)
            .map(|s| s.body)
    }
}
