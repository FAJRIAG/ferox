---
name: code-review
description: Conduct rigorous, evidence-backed multi-axis code reviews on diffs and PRs using P0-P3 severity tiers, checking correctness, concurrency, security, boundaries, and test coverage.
---

# Code Review (Expert Playbook)

## When to Activate
Use before committing, merging, or approving any code change — whether written by yourself, another agent, or a human.

## Non-Negotiable Rules
1. **Never review a hunk in isolation**: Read the full diff (`git diff` / `git diff --staged` / `git show`) AND read surrounding functions, callers, and type definitions in the actual files.
2. **Evidence over speculation**: Every finding MUST cite exact `file:line`, trace the concrete triggering input or interleaving, and prove why the current code fails.
3. **Prioritize real risk over style**: Focus on correctness, data integrity, security, concurrency, and contract regressions. Do not drown real bugs in formatting nitpicks.
4. **Verify tests actually prove the fix**: A passing test suite that mocks away the changed code or never exercises error branches gives false confidence.
5. **Know when to approve cleanly**: If the code is solid and no real defects exist, say so concisely — never manufacture fake issues to look thorough.

## Severity Classification Rubric
- **P0 — Critical / Blocker**: Data loss or corruption, security vulnerability (injection, auth bypass, SSRF, secret leak, path traversal), crash/panic on valid input, deadlock, or broken production build. Must fix before merge.
- **P1 — High / Bug**: Wrong behavior on real edge cases, partial-failure state inconsistency, resource/file-descriptor/process leak, race condition, breaking API/CLI contract change, or missing migration safety. Fix before merge.
- **P2 — Medium / Maintainability & Resilience**: Unhandled error swallowed silently, missing timeout/retry bound, architectural layer violation, misleading abstraction, or missing regression test for non-trivial logic.
- **P3 — Low / Suggestion**: Minor clarity improvement, small simplification, or non-blocking ergonomics note. Clearly label as optional.

## Multi-Axis Review Checklist

### Axis 1: Correctness & Edge Cases
- Boundary conditions: empty collections, `0`, negative numbers, `MAX_INT` overflow, single-element lists, duplicate keys.
- String/encoding hazards: UTF-8 multi-byte char slicing (byte index vs char index in Rust), CRLF vs LF, trailing whitespace, case sensitivity, locale/timezone assumptions.
- State transitions: What happens if an operation fails halfway through? Are files written atomically (temp + rename)? Is state rolled back on error or cancellation?
- Off-by-one errors in pagination, slicing, cursor movement, viewport scrolling, and loop termination.

### Axis 2: Error Handling & Failure Modes
- Are errors propagated with actionable context rather than swallowed (`let _ = ...`, empty `catch {}`, `.unwrap()` on fallible external input)?
- Are timeouts, payload size caps, and retry limits bounded so a slow upstream or malformed input cannot hang or OOM the process?
- Do error paths clean up locks, temp files, child process groups, and open handles?

### Axis 3: Concurrency & Async Safety
- Shared mutable state: lock ordering (deadlock risk?), holding a lock across `.await` or blocking I/O, TOCTOU (check-then-act) races.
- Cancellation safety: if a future/task is dropped or cancelled (`Esc`, `tokio::select!`, `AbortController`), does it leave corrupted state or orphaned child processes?
- Idempotency: what happens if the event, webhook, or retry fires twice?

### Axis 4: Security & Trust Boundaries
- Trace every untrusted input (HTTP, CLI args, env vars, files, external API responses) to sensitive sinks (SQL, shell, filesystem paths, HTML, outbound URLs).
- Check authN + object-level authZ on every privileged path; verify fail-closed defaults.
- Verify no hardcoded credentials, personal endpoints, or leaked secrets in logs/errors/git diff.

### Axis 5: Architecture & Scope Discipline
- Does the change respect layer boundaries (Domain/Application/Infrastructure/Interfaces) and project conventions (`AGENTS.md`)?
- Is the diff minimal and focused on one goal, or did unrelated refactors, debug prints, or dead code sneak in?
- Could stdlib or existing project utilities replace newly invented boilerplate?

### Axis 6: Test Quality
- Does a new/modified test actually fail if the bug is reintroduced?
- Are edge cases and negative paths tested, not just the sunny-day mock?
- Are tests deterministic (isolated temp dirs, no real network dependency, no arbitrary `sleep` races)?

## Review Output Format
1. **Verdict**: `APPROVE`, `APPROVE WITH NOTES`, or `REQUEST CHANGES`.
2. **Findings** (ordered P0 → P3):
   - `[P1] path/to/file.rs:142 — Short title`
   - **Failure scenario**: Exact input/sequence that breaks it.
   - **Minimal fix**: Concrete code change or strategy.
3. **Verification summary**: Commands run (or still needed) and coverage gaps noted.
