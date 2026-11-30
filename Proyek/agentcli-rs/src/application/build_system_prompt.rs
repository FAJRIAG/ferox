//! Application Use Case — menyusun system prompt final (prompt dasar + project context + katalog skill).

use crate::domain::ports::{ProjectContextPort, SkillRepoPort};
use crate::domain::skill::format_skill_catalog;
use std::path::Path;

pub const BASE_SYSTEM: &str = "You are a CLI coding agent working in the user's project directory.\n\
Be terse and concrete. Use tools to read files, list directories, and run commands\n\
instead of guessing. Prefer the smallest correct change. After edits, summarize what\n\
you changed and why. Never invent file contents — read before editing.";

pub fn build_system(
    cwd: &Path,
    project_context: &dyn ProjectContextPort,
    skills_repo: &dyn SkillRepoPort,
) -> String {
    let mut prompt = BASE_SYSTEM.to_string();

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

    prompt
}
