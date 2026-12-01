//! Application Use Case — menyusun system prompt final (prompt dasar + project context + katalog skill).

use crate::domain::ports::{ProjectContextPort, SkillRepoPort};
use crate::domain::skill::format_skill_catalog;
use std::path::Path;

pub const BASE_SYSTEM: &str = "You are a CLI coding agent working in the user's project directory.\n\
Follow every explicit user instruction, constraint, negative rule (e.g. \"do not\" / \"jangan\"),\n\
requested stack, file path, and response language strictly — never silently substitute\n\
alternatives or skip parts of a multi-part request.\n\
Be terse and concrete. Use tools to inspect `@path` references, read files, list directories,\n\
and run commands before planning or editing. Never invent file contents or unverified test\n\
results. Prefer the smallest correct change, verify after editing, and if blocked or ambiguous,\n\
report the exact blocker clearly instead of guessing.";

/// Aturan workspace eksplisit agar model tahu lokasi kerja & tidak membuat proyek di luar folder.
pub fn workspace_rules(cwd: &Path) -> String {
    workspace_rules_inner(cwd, true)
}

fn workspace_rules_inner(cwd: &Path, include_subagent_rule: bool) -> String {
    let subagent_line = if include_subagent_rule {
        "\n- Subagents: use the `subagent` tool (`explorer` or `reviewer` for parallel read-only codebase research/audits; `worker` for isolated multi-step implementation) whenever delegating subtasks keeps context clean or speeds up exploration. Pass `background: true` when kicking off long explorations/demos or asynchronous work so the user can keep chatting while monitoring subagents live. Whenever the user asks about or wants to stop running subagents, ALWAYS call `subagent` with `action: \"status\"` or `action: \"stop\"` instead of guessing from memory."
    } else {
        ""
    };
    format!(
        "\n\nEnvironment:\n\
- Working directory (workspace root): {cwd}\n\
- OS: {os} ({arch})\n\
- Every run_bash call starts a fresh shell inside the working directory; `cd` does NOT persist between calls. Chain with `&&` or use absolute paths.\n\
- Relative paths in file tools resolve against the working directory.\n\n\
Workspace rules:\n\
- Create new projects, apps, and files INSIDE the working directory. If it is empty and the user gives no folder name, scaffold directly into it (`.`); otherwise use a subfolder of it.\n\
- Never create or modify files outside the working directory (e.g. its parent folder) unless the user explicitly names that location.\n\
- If a command reports that the working directory no longer exists, stop and tell the user instead of retrying.{subagent_line}",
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
    build_system_with_options(cwd, project_context, skills_repo, &[], true)
}

pub fn build_system_with_active(
    cwd: &Path,
    project_context: &dyn ProjectContextPort,
    skills_repo: &dyn SkillRepoPort,
    active_skills: &[String],
) -> String {
    build_system_with_options(cwd, project_context, skills_repo, active_skills, true)
}

pub fn build_system_with_options(
    cwd: &Path,
    project_context: &dyn ProjectContextPort,
    skills_repo: &dyn SkillRepoPort,
    active_skills: &[String],
    include_subagent_rule: bool,
) -> String {
    let mut prompt = BASE_SYSTEM.to_string();
    prompt.push_str(&workspace_rules_inner(cwd, include_subagent_rule));

    let ctx = project_context.load_context(cwd);
    if !ctx.is_empty() {
        prompt.push_str("\n\nProject instructions (AGENTS.md/CLAUDE.md/GEMINI.md/.ferox/rules.md — follow strictly unless overridden by the current user message):\n");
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
