---
name: documentation
description: Write crisp, verifiable technical documentation, READMEs, Architecture Decision Records (ADRs), API references, and operational runbooks grounded in live codebase reality.
---

# Documentation & ADRs (Expert Playbook)

## When to Activate
Use when writing or updating a `README.md`, Architecture Decision Record (ADR), API reference, migration guide, onboarding doc, changelog, or operational runbook — or after shipping a major feature/architecture change.

## Non-Negotiable Principles
1. **Explain the WHY, not the obvious WHAT**: Code already shows *what* a loop does; docs must capture intent, domain invariants, constraints, trade-offs, and non-obvious operational behavior.
2. **100% Verified Against Live Code**: Every command, CLI flag, file path, env var, config key, and code snippet MUST be verified against the real repository before saving. Never write aspirational docs for unbuilt features.
3. **Scannable First, Deep Second**: Readers skim before they read. Put the 2-line summary, quickstart commands, and reference tables at the top; put deep rationale and edge cases below.
4. **One Source of Truth**: Link to authoritative definitions (schema files, config templates, ADRs) instead of duplicating long tables in three places that will inevitably drift out of sync.
5. **Write for the Tired Engineer at 3 AM**: Runbooks and troubleshooting sections must have exact copy-paste diagnostic commands, expected outputs, and safe recovery steps.

## Templates & Standards by Document Type

### 1. Project README Structure
Keep concise and executable end-to-end:
1. **Identity (2–3 lines)**: What it does, who it is for, and its core technical shape.
2. **Quickstart**: Prerequisites + exact copy-paste install, configure, and first-run commands.
3. **Core Workflows / Commands**: Compact table of common commands, flags, or shortcuts.
4. **Configuration**: Table of env vars / config files (`Key | Required | Default | Purpose`) — never include real secrets!
5. **Architecture & Layout**: High-level directory map linking to deeper docs/ADRs.
6. **Development & Verification**: Exact commands to test, lint, and build locally.

### 2. Architecture Decision Record (ADR)
Write an ADR whenever making a high-impact, hard-to-reverse choice (architecture pattern, database engine, protocol, security boundary, major dependency):
- **Status**: `Proposed | Accepted | Deprecated | Superseded by ADR-NNN`
- **Context**: The concrete problem, constraints, scale/perf targets, and forces at play.
- **Decision**: The exact choice made and its scope.
- **Alternatives Considered**: At least 2 real alternatives with objective pros/cons and why each was rejected.
- **Consequences**: Positive outcomes, negative trade-offs accepted, and follow-up obligations.

### 3. Operational Runbook
Structure around failure modes, not abstract system components:
- **Symptom / Alert**: Exact metric, log line, or user-visible error.
- **Immediate Triage (< 2 min)**: Read-only commands to confirm root cause and blast radius.
- **Mitigation / Rollback**: Exact safe command sequence to restore service first.
- **Verification**: How to confirm recovery (health check, metric return to baseline).
- **Escalation & Permanent Fix**: Where to file follow-ups and what artifacts/logs to preserve.

### 4. Changelogs & Release Notes
- Group by user-visible impact: **Breaking Changes** (with exact before/after migration steps) → **Added** → **Changed** → **Fixed** → **Security**.
- Write for users and operators, not raw git commit dumps (`Fix #123` is useless without stating what broke and how it behaves now).

### 5. Inline Code Comments & Docstrings
- **Public APIs**: Document contracts, preconditions, units (ms vs seconds, bytes vs chars), error variants, and panic/safety invariants.
- **Inline comments**: Reserve for subtle invariants, concurrency ordering, workarounds for upstream bugs (with issue link), and non-obvious performance tricks. Delete comments that merely narrate the next line.

## Anti-Patterns (Red Flags)
- Marketing fluff, vague buzzwords ("blazing fast, revolutionary, seamless") instead of concrete behavior and numbers.
- Copy-pasting outdated commands, wrong binary names, nonexistent flags, or deprecated env vars without checking the codebase.
- Including real API keys, tokens, internal hostnames, or personal paths in example configs (always use obvious placeholders like `sk-...`, `https://api.example.com/v1`).
- Giant walls of prose with zero headings, tables, or concrete examples.
- Leaving stale docs behind after renaming files, deleting commands, or changing defaults.

## Definition of Done
- Every file path, command, flag, and config key referenced in the doc is verified against the current repo.
- No secrets, personal endpoints, or broken relative links exist.
- Existing related docs (e.g., `README.md`, `AGENTS.md`, digests) stay consistent with the change.
