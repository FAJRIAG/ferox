//! Application Service — definisi 10 tool bawaan (`tool_defs`) & dispatcher eksekusi berbasis Ports.

use crate::domain::policy::security::{
    evaluate_bash_permission_with_mode, PermissionDecision, PermissionMode, PermissionRules,
};
use crate::domain::ports::{
    BeforeWriteFn, ConfirmFn, FsToolsPort, McpGatewayPort, OutputFn, ShellRunnerPort,
    SkillRepoPort, WebClientPort,
};
use serde_json::{json, Value};
use std::path::Path;

pub struct ToolAdapters<'a> {
    pub fs: &'a dyn FsToolsPort,
    pub shell: &'a dyn ShellRunnerPort,
    pub skills: &'a dyn SkillRepoPort,
    pub web: &'a dyn WebClientPort,
    pub mcp: Option<&'a dyn McpGatewayPort>,
}

pub fn builtin_tool_defs() -> Vec<Value> {
    vec![
        json!({
            "type": "function",
            "function": {
                "name": "read_file",
                "description": "Read a text file. Returns its full content.",
                "parameters": {
                    "type": "object",
                    "properties": { "path": { "type": "string", "description": "Relative or absolute file path" } },
                    "required": ["path"]
                }
            }
        }),
        json!({
            "type": "function",
            "function": {
                "name": "write_file",
                "description": "Create or overwrite a text file with content.",
                "parameters": {
                    "type": "object",
                    "properties": {
                        "path": { "type": "string" },
                        "content": { "type": "string" }
                    },
                    "required": ["path", "content"]
                }
            }
        }),
        json!({
            "type": "function",
            "function": {
                "name": "list_dir",
                "description": "List files and folders in a directory.",
                "parameters": {
                    "type": "object",
                    "properties": { "path": { "type": "string", "description": "Directory path, \".\" for cwd" } },
                    "required": ["path"]
                }
            }
        }),
        json!({
            "type": "function",
            "function": {
                "name": "run_bash",
                "description": "Run a bash command and return stdout+stderr. Use for builds, tests, git, search. Dangerous commands may require user confirmation.",
                "parameters": {
                    "type": "object",
                    "properties": { "command": { "type": "string" } },
                    "required": ["command"]
                }
            }
        }),
        json!({
            "type": "function",
            "function": {
                "name": "edit_file",
                "description": "Replace an exact substring in a text file. old_string must match EXACTLY (including whitespace). If it occurs multiple times, either add surrounding context to make it unique or set replace_all=true.",
                "parameters": {
                    "type": "object",
                    "properties": {
                        "path": { "type": "string" },
                        "old_string": { "type": "string", "description": "Exact text to find" },
                        "new_string": { "type": "string", "description": "Replacement text" },
                        "replace_all": { "type": "boolean", "description": "Replace every occurrence (default false)" }
                    },
                    "required": ["path", "old_string", "new_string"]
                }
            }
        }),
        json!({
            "type": "function",
            "function": {
                "name": "glob",
                "description": "Find files by glob pattern (e.g. \"src/**/*.rs\", \"*.md\"). Skips node_modules, target, and .git. Returns matching paths, max 200.",
                "parameters": {
                    "type": "object",
                    "properties": {
                        "pattern": { "type": "string", "description": "Glob pattern, relative to path (default cwd)" },
                        "path": { "type": "string", "description": "Base directory, \".\" for cwd" }
                    },
                    "required": ["pattern"]
                }
            }
        }),
        json!({
            "type": "function",
            "function": {
                "name": "grep",
                "description": "Search file contents with a regular expression. Returns \"path:line: text\" matches, max 200. Use include to filter files by glob (e.g. \"*.rs\").",
                "parameters": {
                    "type": "object",
                    "properties": {
                        "pattern": { "type": "string", "description": "Regular expression" },
                        "path": { "type": "string", "description": "File or directory to search, \".\" for cwd" },
                        "include": { "type": "string", "description": "Glob filter for file names, e.g. \"*.rs\"" }
                    },
                    "required": ["pattern"]
                }
            }
        }),
        json!({
            "type": "function",
            "function": {
                "name": "skill",
                "description": "Load the full instructions of a skill listed under \"Available skills\" in the system prompt. Call it once before starting work that matches a skill description.",
                "parameters": {
                    "type": "object",
                    "properties": {
                        "name": { "type": "string", "description": "Skill name exactly as listed in the system prompt" }
                    },
                    "required": ["name"]
                }
            }
        }),
        json!({
            "type": "function",
            "function": {
                "name": "web_fetch",
                "description": "Fetch a public HTTP/HTTPS URL and return readable text (HTML stripped) or raw JSON/text. Max 20,000 chars.",
                "parameters": {
                    "type": "object",
                    "properties": {
                        "url": { "type": "string", "description": "Public http:// or https:// URL" },
                        "max_chars": { "type": "integer", "description": "Optional max characters to return (default 20000)" }
                    },
                    "required": ["url"]
                }
            }
        }),
        json!({
            "type": "function",
            "function": {
                "name": "web_search",
                "description": "Search the web and return top results (title, URL, snippet). Use web_fetch afterward if you need the full content of a result.",
                "parameters": {
                    "type": "object",
                    "properties": {
                        "query": { "type": "string", "description": "Search query" },
                        "max_results": { "type": "integer", "description": "Number of results (default 5, max 20)" }
                    },
                    "required": ["query"]
                }
            }
        }),
        json!({
            "type": "function",
            "function": {
                "name": "subagent",
                "description": "Spawn or control isolated subagents. Default action='run' launches an isolated subagent (`explorer`, `reviewer`, `worker`) with its own context window (pass multiple explorer/reviewer calls in parallel, or `background: true` to run async). Use action='status' to list active background subagents or action='stop' to cancel them immediately.",
                "parameters": {
                    "type": "object",
                    "properties": {
                        "action": {
                            "type": "string",
                            "enum": ["run", "status", "stop"],
                            "description": "Optional operation: 'run' (default — requires role + task), 'status' (list active background subagents), or 'stop' (stop running background subagent(s))."
                        },
                        "id": {
                            "type": "integer",
                            "description": "Optional numeric background subagent ID when action='stop' (omit to stop all running background subagents)."
                        },
                        "role": {
                            "type": "string",
                            "description": "Subagent mode for action='run': 'explorer' (fast read-only codebase/web research, parallel-safe), 'reviewer' (read-only code/security review, parallel-safe), or 'worker' (full read/write/edit/bash implementation & testing)"
                        },
                        "task": {
                            "type": "string",
                            "description": "Clear, self-contained assignment, target files/paths, and expected deliverable (required for action='run')"
                        },
                        "skill": {
                            "type": "string",
                            "description": "Optional skill name to auto-activate in the subagent (e.g. 'codebase-scout', 'frontend-ui', 'database-sql', 'security-audit', 'debugging')"
                        },
                        "provider": {
                            "type": "string",
                            "description": "Optional delegate_task override: run this subagent on a different OpenAI-compatible provider (e.g. 'anthropic', 'deepseek', 'groq', 'ollama'). Omit to inherit the parent's provider."
                        },
                        "model": {
                            "type": "string",
                            "description": "Optional delegate_task override: model for this subagent (e.g. 'deepseek-chat', 'claude-sonnet-4-5'). Omit to use the provider's default/saved model."
                        },
                        "background": {
                            "type": "boolean",
                            "description": "Optional: set true to launch this subagent asynchronously in the background so the user can monitor its live logs (Ctrl+O) and keep sending prompts immediately while it runs"
                        }
                    },
                    "required": []
                }
            }
        }),
    ]
}

/// Daftar tool untuk subagent (tanpa `subagent` agar bebas rekursi tak terbatas).
pub fn subagent_tool_defs(read_only: bool, mcp: Option<&dyn McpGatewayPort>) -> Vec<Value> {
    let mut defs: Vec<Value> = builtin_tool_defs()
        .into_iter()
        .filter(|d| {
            let name = d
                .get("function")
                .and_then(|f| f.get("name"))
                .and_then(|n| n.as_str())
                .unwrap_or("");
            if name == "subagent" {
                return false;
            }
            if read_only {
                is_read_only_tool(name)
            } else {
                true
            }
        })
        .collect();
    if !read_only {
        if let Some(m) = mcp {
            defs.extend(m.tool_defs());
        }
    }
    defs
}

/// Mengembalikan `true` jika tool murni read-only sehingga aman dijalankan paralel.
pub fn is_read_only_tool(name: &str) -> bool {
    matches!(
        name,
        "read_file" | "list_dir" | "glob" | "grep" | "skill" | "web_fetch" | "web_search"
    )
}

/// Eksekusi khusus tool read-only (tanpa kebutuhan `confirm` atau `before_write`),
/// sehingga beberapa tool call dalam satu ronde dapat berjalan paralel via `join_all`.
pub async fn execute_read_only_tool(
    name: &str,
    args: &Value,
    cwd: &Path,
    allow_private_web: bool,
    adapters: &ToolAdapters<'_>,
) -> Result<String, String> {
    match name {
        "read_file" => adapters.fs.read_file(args, cwd).map_err(|e| e.to_string()),
        "list_dir" => adapters.fs.list_dir(args, cwd).map_err(|e| e.to_string()),
        "glob" => adapters.fs.glob(args, cwd).map_err(|e| e.to_string()),
        "grep" => adapters.fs.grep(args, cwd).map_err(|e| e.to_string()),
        "skill" => {
            let skill_name = args.get("name").and_then(|v| v.as_str()).unwrap_or("");
            match adapters.skills.load(cwd, skill_name) {
                Some(body) => {
                    let trimmed = body.trim();
                    if trimmed.is_empty() {
                        Ok(format!("(skill \"{skill_name}\" is empty)"))
                    } else {
                        Ok(trimmed.to_string())
                    }
                }
                None => {
                    let names: Vec<String> = adapters
                        .skills
                        .discover(cwd)
                        .into_iter()
                        .map(|s| s.name)
                        .collect();
                    if names.is_empty() {
                        Ok("ERROR: no skills found. Create skills/<name>/SKILL.md or ~/.config/ferox/skills/<name>/SKILL.md.".to_string())
                    } else {
                        Ok(format!(
                            "ERROR: unknown skill \"{skill_name}\". Available: {}",
                            names.join(", ")
                        ))
                    }
                }
            }
        }
        "web_fetch" => {
            let url = args.get("url").and_then(|v| v.as_str()).unwrap_or("");
            let max_chars = args
                .get("max_chars")
                .and_then(|v| v.as_u64())
                .unwrap_or(20_000) as usize;
            Ok(adapters.web.fetch(url, max_chars, allow_private_web).await)
        }
        "web_search" => {
            let query = args.get("query").and_then(|v| v.as_str()).unwrap_or("");
            let max_results = args
                .get("max_results")
                .and_then(|v| v.as_u64())
                .unwrap_or(5) as usize;
            Ok(adapters.web.search(query, max_results, allow_private_web).await)
        }
        _ => Ok(format!("ERROR: {name} is not a read-only tool")),
    }
}

#[allow(clippy::too_many_arguments)]
pub async fn execute_tool(
    name: &str,
    args: &Value,
    cwd: &Path,
    sandbox: bool,
    allow_private_web: bool,
    permissions: &PermissionRules,
    mode: PermissionMode,
    adapters: &ToolAdapters<'_>,
    confirm: ConfirmFn<'_>,
    on_before_write: Option<BeforeWriteFn<'_>>,
    on_output: Option<OutputFn<'_>>,
) -> Result<String, String> {
    if is_read_only_tool(name) {
        return execute_read_only_tool(name, args, cwd, allow_private_web, adapters).await;
    }
    match name {
        "write_file" => adapters
            .fs
            .write_file(args, cwd, mode, confirm, on_before_write)
            .await
            .map_err(|e| e.to_string()),
        "edit_file" => adapters
            .fs
            .edit_file(args, cwd, mode, confirm, on_before_write)
            .await
            .map_err(|e| e.to_string()),
        "run_bash" => {
            let cmd = args.get("command").and_then(|v| v.as_str()).unwrap_or("");
            if cmd.trim().is_empty() {
                return Ok("ERROR: command must be a non-empty string".to_string());
            }
            match evaluate_bash_permission_with_mode(cmd, permissions, mode) {
                PermissionDecision::Deny(reason) => return Ok(format!("ERROR: {reason}")),
                PermissionDecision::Ask => {
                    if !confirm(format!("Run risky command?\n  $ {cmd}")).await {
                        return Ok("CANCELLED by user".to_string());
                    }
                }
                PermissionDecision::Allow => {}
            }
            let out = if sandbox {
                adapters
                    .shell
                    .exec_sandboxed(cmd, cwd, 60_000, 1024 * 1024, on_output)
                    .await
            } else {
                adapters
                    .shell
                    .exec_direct(cmd, cwd, 60_000, 1024 * 1024, on_output)
                    .await
            };
            Ok(out)
        }
        _ => {
            if let Some(mcp) = adapters.mcp {
                if mcp.is_mcp_tool(name) {
                    return Ok(mcp.call_tool(name, args).await);
                }
            }
            Ok(format!("ERROR: unknown tool: {name}"))
        }
    }
}
