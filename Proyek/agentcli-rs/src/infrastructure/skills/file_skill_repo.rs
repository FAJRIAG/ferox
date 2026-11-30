//! Infrastructure Skills Repository — pemindaian `SKILL.md` (100% kompatibel dengan ekosistem `skills.sh`).
//!
//! Urutan prioritas (nama sama di level lebih tinggi meng-override level di bawahnya):
//!   1. `<cwd>/skills/<nama>/SKILL.md` (proyek)
//!   2. `<cwd>/.agents/skills/<nama>/SKILL.md` (standar proyek `skills.sh`)
//!   3. `<cwd>/.agentcli/skills/<nama>/SKILL.md` (proyek tersembunyi)
//!   4. `~/.agents/skills/<nama>/SKILL.md` (standar global `skills.sh`)
//!   5. `~/.config/agentcli/skills/<nama>/SKILL.md` (global agentcli)
//!   6. 20 Built-in expert skills yang tertanam langsung di dalam binary (`include_str!`).

use crate::domain::ports::SkillRepoPort;
use crate::domain::skill::{parse_frontmatter, SkillInfo};
use crate::infrastructure::config::paths::{config_dir, config_home};
use std::collections::HashSet;
use std::fs;
use std::path::{Path, PathBuf};

const BUILTIN_SKILLS: &[(&str, &str)] = &[
    (
        "ai-agent-engineering",
        include_str!("../../../skills/ai-agent-engineering/SKILL.md"),
    ),
    (
        "api-design",
        include_str!("../../../skills/api-design/SKILL.md"),
    ),
    (
        "architecture-ddd",
        include_str!("../../../skills/architecture-ddd/SKILL.md"),
    ),
    (
        "ci-cd-devops",
        include_str!("../../../skills/ci-cd-devops/SKILL.md"),
    ),
    (
        "code-review",
        include_str!("../../../skills/code-review/SKILL.md"),
    ),
    (
        "codebase-scout",
        include_str!("../../../skills/codebase-scout/SKILL.md"),
    ),
    (
        "concurrency-async",
        include_str!("../../../skills/concurrency-async/SKILL.md"),
    ),
    (
        "database-sql",
        include_str!("../../../skills/database-sql/SKILL.md"),
    ),
    (
        "debugging",
        include_str!("../../../skills/debugging/SKILL.md"),
    ),
    (
        "documentation",
        include_str!("../../../skills/documentation/SKILL.md"),
    ),
    (
        "frontend-ui",
        include_str!("../../../skills/frontend-ui/SKILL.md"),
    ),
    (
        "git-workflow",
        include_str!("../../../skills/git-workflow/SKILL.md"),
    ),
    (
        "long-jobs",
        include_str!("../../../skills/long-jobs/SKILL.md"),
    ),
    (
        "migration-upgrade",
        include_str!("../../../skills/migration-upgrade/SKILL.md"),
    ),
    (
        "observability-sre",
        include_str!("../../../skills/observability-sre/SKILL.md"),
    ),
    (
        "performance",
        include_str!("../../../skills/performance/SKILL.md"),
    ),
    (
        "planning-spec",
        include_str!("../../../skills/planning-spec/SKILL.md"),
    ),
    (
        "refactor-clean",
        include_str!("../../../skills/refactor-clean/SKILL.md"),
    ),
    (
        "security-audit",
        include_str!("../../../skills/security-audit/SKILL.md"),
    ),
    (
        "tdd-testing",
        include_str!("../../../skills/tdd-testing/SKILL.md"),
    ),
];

pub struct FileSkillRepo;

impl SkillRepoPort for FileSkillRepo {
    fn discover(&self, cwd: &Path) -> Vec<SkillInfo> {
        let roots: Vec<PathBuf> = vec![
            cwd.join("skills"),
            cwd.join(".agents").join("skills"),
            cwd.join(".agentcli").join("skills"),
            config_home().join(".agents").join("skills"),
            config_dir().join("skills"),
        ];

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
                let name = meta
                    .get("name")
                    .cloned()
                    .filter(|s| !s.is_empty())
                    .unwrap_or(fallback_name);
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

        // Tambahkan built-in default skills yang tertanam di binary bila belum di-override
        for (fallback_name, raw_text) in BUILTIN_SKILLS {
            let (meta, body) = parse_frontmatter(raw_text);
            let name = meta
                .get("name")
                .cloned()
                .filter(|s| !s.is_empty())
                .unwrap_or_else(|| (*fallback_name).to_string());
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
                source: "built-in".to_string(),
            });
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
