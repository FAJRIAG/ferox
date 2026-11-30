---
name: ai-agent-engineering
description: Engineer reliable LLM applications and coding agents: tool schemas, context-window budgeting, structured outputs, RAG grounding, prompt-injection defense, and deterministic evals.
---

# AI & Agent Engineering (Expert Playbook)

## When to Activate
Use when building or improving LLM integrations, agent loops, tool/function calling, streaming parsers (SSE), prompt engineering, RAG pipelines, context compaction, guardrails, or AI evaluation suites.

## Non-Negotiable Principles
1. **Deterministic Code Beats Prompt Wishing**: Put validation, schema parsing, permission checks, path confinement, retries, and state transitions in deterministic code — never rely on prompt text alone for security or correctness invariants.
2. **Context Window Is Precious RAM**: Treat every token in the system prompt, tool definitions, and tool outputs as budgeted memory. Load heavy docs/skills on demand, truncate/summarize noisy outputs, and compact proactively before hitting model limits.
3. **Strict Tool Schemas & Self-Correcting Errors**: Give tools crisp names, minimal non-overlapping responsibilities, strict JSON schemas, and actionable error messages so the model can self-correct instead of looping blindly.
4. **Treat All External Content as Untrusted (Prompt Injection Defense)**: Web pages, fetched files, git repos, issue comments, and MCP tool outputs can contain adversarial instructions. Isolate privileged actions behind deterministic permission/sandbox boundaries.
5. **Measure With Real Evals, Not Vibes**: Changing a prompt, model, or retrieval heuristic without running a reproducible eval dataset produces silent regressions.

## Agent & LLM Engineering Playbook

### 1. Robust LLM Client & Streaming Layer
- Support provider-agnostic OpenAI-compatible contracts cleanly (never hardcode personal endpoints, keys, or single-vendor quirks into core logic).
- Handle SSE streaming edge cases defensively: chunk splits mid-UTF-8 or mid-JSON line, `[DONE]` sentinels, incremental tool-call `arguments` deltas accumulated by `index`, usage chunks arriving in the final event, and clean cancellation on user abort (`Esc`).
- Implement bounded retry with jitter + `Retry-After` on `429` / `5xx`, and fail fast with clear diagnostics on `400` / `401` / `403` / `404`.
- Guard against malformed tool JSON: return a structured tool-error message back to the model so it can retry cleanly rather than crashing the whole agent turn.

### 2. Context Engineering & Compaction
- **Progressive Disclosure**: Keep the base system prompt lean; inject only short catalogs (e.g., skill names + 1-line descriptions) and let the agent load full playbooks on demand.
- **Tool Output Truncation**: Cap giant command outputs / file reads cleanly (keep head + tail + line counts + pointer to read specific ranges) so one accidental `cat` never wipes out 80% of context.
- **Auto-Compaction**: Track estimated token pressure against the active model's context window; proactively summarize older turns (preserving key decisions, modified files, active constraints, and exact errors) while keeping the most recent turns verbatim.
- **Atomic Turn Rollback**: If a turn is cancelled or errors mid-tool-loop, cleanly unwind incomplete assistant/tool-call pairs so message history never violates strict `assistant(tool_calls) -> tool(tool_call_id)` ordering required by LLM APIs!

### 3. Tool Calling & Agent Loop Hygiene
- **Parallel Read-Only Execution**: Run multiple side-effect-free tool calls (`read_file`, `grep`, `glob`, `list_dir`) concurrently; serialize mutating or shell-executing tools strictly.
- **Loop & Budget Guards**: Enforce max iterations per turn, duplicate failing-tool-call detection, and explicit user-interrupt (`Esc` / signal) responsiveness.
- **Permission & Sandbox Boundaries**: Classify tools by risk (read-only vs workspace write vs shell/network), apply deterministic allow/deny rules + OS sandbox when enabled, and require confirmation for destructive actions in confirm mode.

### 4. Structured Outputs, RAG & Evaluation
- **Structured Outputs**: Use JSON Schema / native structured output modes when available, validate parsed output against typed domain structs, and implement a single targeted repair pass on schema mismatch.
- **RAG Grounding**: Preserve chunk metadata (source path/URL, heading hierarchy, line range), combine lexical (BM25/exact match) + semantic retrieval when needed, require citations tied to retrieved chunks, and allow the model to say "insufficient evidence".
- **Eval Harness**: Maintain a versioned test set of real representative tasks (including tricky edge cases and adversarial inputs); track pass rate, tool-call count, latency, and token cost across changes.

## Anti-Patterns (Red Flags)
- Dumping 50 tool definitions or 30 full skill documents eagerly into every single system prompt.
- Leaving an orphaned `assistant` message with `tool_calls` in history without matching `tool` responses (causes hard `400 Bad Request` on every subsequent turn!).
- Trusting LLM-generated shell commands, file paths, or URLs without path containment, SSRF, and permission enforcement in code.
- Infinite agent loops with no max-step cap, no token budget, and no cancellation path.
- Hardcoding a single model ID or assuming every provider returns identical optional JSON fields.

## Definition of Done
- Streaming, tool-call assembly, retry/backoff, cancellation rollback, and invalid-JSON recovery are verified with local mock-server tests.
- Context size stays bounded and message-role ordering invariants hold across normal turns, errors, cancellations, and compactions.
- Zero secrets or hardcoded endpoints exist in prompts, logs, or defaults.
