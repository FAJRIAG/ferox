---
name: planning-spec
description: Turn ambiguous requests into crisp technical specs and ordered vertical-slice implementation plans with explicit invariants, failure modes, non-goals, and verification gates.
---

# Spec-Driven Planning & Task Breakdown (Expert Playbook)

## When to Activate
Use before implementing any non-trivial feature, multi-file architectural change, migration, or ambiguous request where jumping straight into code risks rework or missed edge cases.

## Non-Negotiable Principles
1. **Read the codebase before planning**: Never design against an imagined architecture. Inspect existing modules, types, tests, and constraints (`AGENTS.md`) first.
2. **Surface hidden assumptions early**: If a requirement has genuinely ambiguous product or UX forks that cannot be resolved from the codebase, ask 1–3 crisp targeted questions instead of silently guessing.
3. **Define non-goals explicitly**: Stating what you will *not* change prevents scope creep and keeps diffs reviewable.
4. **Plan in vertical, testable slices**: Break work into small ordered increments where every slice compiles, passes tests, and delivers verifiable progress — never "edit 18 files, hope it compiles at the end".
5. **Design failure modes alongside happy paths**: Specify error handling, cancellation, partial failure, backward compatibility, and rollback upfront.

## Spec & Plan Blueprint

### 1. Problem & Goal Statement (3 lines max)
- **What** user/system problem is being solved and **why now**?
- **Success criteria**: Measurable outcomes that prove the task is done.
- **Non-goals**: Adjacent things deliberately left untouched.

### 2. Current State & Constraints (Codebase-Grounded)
- Exact files, symbols, and entry points affected (`path/to/file.rs`).
- Existing invariants that MUST NOT break (architecture layer rules, CLI/API compatibility, zero-hardcode policy, security boundaries, performance budgets).

### 3. Proposed Design & Contracts
- **Data structures & interfaces**: Exact structs/types, port traits, schema changes, CLI flags, or API request/response formats.
- **State transitions & edge cases**: Empty input, invalid input, duplicate action, network/IO error, timeout/cancellation, upgrade from older persisted state.
- **Key trade-offs**: If 2 viable approaches exist, state why the chosen design wins (simplicity, maintainability, zero new dependencies, performance).

### 4. Ordered Execution Steps (Vertical Slices)
For each step, specify:
- **Files to create/edit** (with exact architectural layer)
- **Concrete change**
- **Step verification** (exact command or unit test that proves this slice works before moving to the next)

Example slice order for Clean Architecture:
1. Domain types, error variants, and port trait + pure unit tests.
2. Application use case / command wiring + fake-adapter unit tests.
3. Infrastructure concrete adapter + integration test.
4. Interface (CLI/TUI/HTTP) wiring + end-to-end / PTY / parity verification.

### 5. Final Verification & Rollback Plan
- Exact test, lint, typecheck, build, and parity commands to run before completion.
- Rollback strategy if the change affects persisted config, DB schema, or deployed services.

## Complexity Calibration (Don't Over-Plan Trivial Tasks)
- **1–2 file bug fix or small tweak**: Skip formal spec; state root cause + minimal plan in 3 lines and execute.
- **Multi-file feature or new subsystem**: Write concise spec (sections 1–5 above), verify key assumptions, then execute slice-by-slice.
- **High-stakes / irreversible change (DB schema, auth, production migration)**: Subject the plan to adversarial review — ask "how could this fail at 10x load, during partial deploy, or under malicious input?" before writing code.

## Anti-Patterns (Red Flags)
- Writing vague hand-wavy tasks ("Step 1: Implement backend", "Step 2: Add frontend", "Step 3: Test").
- Inventing speculative extensibility frameworks, plugin systems, or config flags nobody asked for (YAGNI violation).
- Planning against nonexistent functions or outdated APIs without verifying the current codebase first.
- Mixing opportunistic refactoring of untouched modules into a feature plan.

## Definition of Done
- Every step maps to concrete files, clear boundaries, and an objective verification check.
- Edge cases, error paths, and backward compatibility are addressed before coding starts.
- Scope is minimal, crisp, and directly aligned with the user's goal.
