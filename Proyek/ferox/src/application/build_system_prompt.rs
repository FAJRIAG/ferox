//! Application Use Case — menyusun system prompt final (prompt dasar + project context + katalog skill).

use crate::domain::ports::{ProjectContextPort, SkillRepoPort};
use crate::domain::skill::format_skill_catalog;
use std::path::Path;

pub const BASE_SYSTEM: &str = "You are a CLI coding agent working in the user's project directory.\n\
Be terse and concrete. Use tools to read files, list directories, and run commands\n\
instead of guessing. Prefer the smallest correct change. After edits, summarize what\n\
you changed and why. Never invent file contents — read before editing.";

/// Aturan workspace eksplisit agar model tahu lokasi kerja & tidak membuat proyek di luar folder.
pub fn workspace_rules(cwd: &Path) -> String {
    format!(
        "\n\nEnvironment:\n\
- Working directory (workspace root): {cwd}\n\
- OS: {os} ({arch})\n\
- Every run_bash call starts a fresh shell inside the working directory; `cd` does NOT persist between calls. Chain with `&&` or use absolute paths.\n\
- Relative paths in file tools resolve against the working directory.\n\n\
Workspace rules:\n\
- Create new projects, apps, and files INSIDE the working directory. If it is empty and the user gives no folder name, scaffold directly into it (`.`); otherwise use a subfolder of it.\n\
- Never create or modify files outside the working directory (e.g. its parent folder) unless the user explicitly names that location.\n\
- If a command reports that the working directory no longer exists, stop and tell the user instead of retrying.\n\
- Subagents: use the `subagent` tool (`explorer` or `reviewer` for parallel read-only codebase research/audits; `worker` for isolated multi-step implementation) whenever delegating subtasks keeps context clean or speeds up exploration.",
        cwd = cwd.display(),
        os = std::env::consts::OS,
        arch = std::env::consts::ARCH,
    )
}

pub fn build_system(
    cwd: &Path,
    project_context: &dyn ProjectContextPort,
    skills_repo: &dyn SkillRepoPort,
) -> String {
    build_system_with_active(cwd, project_context, skills_repo, &[])
}

pub fn build_system_with_active(
    cwd: &Path,
    project_context: &dyn ProjectContextPort,
    skills_repo: &dyn SkillRepoPort,
    active_skills: &[String],
) -> String {
    let mut prompt = BASE_SYSTEM.to_string();
    prompt.push_str(&workspace_rules(cwd));

    let ctx = project_context.load_context(cwd);
    if !ctx.is_empty() {
        prompt.push_str("\n\nProject context (AGENTS.md/CLAUDE.md/GEMINI.md), follow it when relevant:\n");
        prompt.push_str(&ctx);
    }

    let skills = skills_repo.discover(cwd);
    let catalog = format_skill_catalog(&skills);
    if !catalog.is_empty() {
        prompt.push_str(
            "\n\nAvailable expert skills — when a user task matches one or more skills below, call the `skill` tool FIRST to load the full expert playbook before planning or editing:\n",
        );
        prompt.push_str(&catalog);
    }

    if !active_skills.is_empty() {
        let mut loaded_blocks = Vec::new();
        for name in active_skills {
            if let Some(body) = skills_repo.load(cwd, name) {
                let trimmed = body.trim();
                if !trimmed.is_empty() {
                    loaded_blocks.push(format!("<skill name=\"{name}\">\n{trimmed}\n</skill>"));
                }
            }
        }
        if !loaded_blocks.is_empty() {
            prompt.push_str(
                "\n\nActive pinned skills — the user explicitly activated these skills for this session. Follow their playbooks strictly:\n\n",
            );
            prompt.push_str(&loaded_blocks.join("\n\n"));
        }
    }

    prompt
}
