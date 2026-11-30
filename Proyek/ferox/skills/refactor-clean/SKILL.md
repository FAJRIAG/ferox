---
name: refactor-clean
description: Perform safe, behavior-preserving refactoring and ruthless simplification. Eliminates duplication, dead code, speculative abstractions, and complexity while locking behavior with tests.
---

# Refactoring & Code Simplification (Expert Playbook)

## When to Activate
Use when simplifying tangled functions, eliminating duplication or over-engineering, untangling god-modules, replacing custom boilerplate with stdlib/native features, or cleaning up technical debt without changing external behavior.

## Non-Negotiable Principles
1. **Never mix refactoring with feature changes**: Keep structural refactors in their own clean commit/step so diffs remain auditable and regressions are trivially bisectable.
2. **Lock behavior BEFORE moving code**: Ensure existing tests cover the target behavior; if coverage is missing, write characterization tests *first* and verify they pass before refactoring.
3. **Simplest code that actually works (YAGNI)**: Delete dead flexibility, single-implementation wrappers, unused flags, and reinvented stdlib helpers. The best code is code you safely delete.
4. **Small, compiling steps**: Every intermediate edit should stay green (`check` / `test`). Avoid big-bang rewrites that stay broken for an hour.
5. **Clarity over cleverness**: Optimize for the next engineer reading the code at a glance — shallow nesting, explicit names, linear control flow, small cohesive functions.

## Step-by-Step Refactoring Protocol

### Phase 1: Establish Safety Net
- Read the target module and ALL its callers (`grep` for every symbol reference, including tests and reflection/config strings).
- Run existing tests + linter right now to confirm a green baseline.
- If the module lacks tests for subtle behaviors (error strings, edge cases, ordering), write quick characterization tests locking current observable behavior.

### Phase 2: Diagnose True Complexity (What Actually Hurts)
Target real structural defects, not cosmetic churn:
- **Deep nesting / arrow code** → flatten with early returns (`let Some(x) = ... else { return ... };`, guard clauses).
- **God functions (> 80–120 lines doing 4 unrelated things)** → extract cohesive domain helpers with clear inputs/outputs (avoid passing 8 mutable pointers; group related state in a small struct).
- **Boolean flag explosion** → replace `fn run(a, true, false, true)` with an explicit options struct or enum.
- **Duplicated logic across 3+ places** → unify only when the copies represent the *same* domain concept (Rule of Three — do NOT force unrelated code into a leaky shared abstraction just because two blocks look similar).
- **Speculative abstractions & dead code** → delete unused traits with 1 implementation (unless they are real I/O test/architecture ports), unused parameters, unreachable branches, and commented-out code.
- **Reinvented stdlib** → replace hand-rolled parsers/formatters/retry-math/path-joiners with standard library or existing workspace utilities.

### Phase 3: Execute Incrementally
- Prefer **Branch by Abstraction** or **Strangler Fig** for high-risk refactors: introduce clean helper/module → migrate callers one by one → run tests after each slice → delete old path.
- Keep public signatures stable unless explicitly refactoring an internal boundary; update all call sites atomically.
- Never silently change error messages, exit codes, serialization formats, or subtle side effects during a "pure refactor".

### Phase 4: Verify Zero Behavioral Drift
- Run full unit tests, integration/parity tests, strict linter (`clippy --all-targets -- -D warnings`, `eslint`), and release build.
- Inspect `git diff --stat` and `git diff`: a great simplification usually has a **net negative line count** or dramatically shallower control flow with zero unrelated edits.

## Anti-Patterns (Red Flags)
- **Premature abstraction**: Extracting a 3-line expression used once into a generic factory trait.
- **Over-fragmentation**: Shattering a clear 30-line sequential workflow into 12 tiny 2-line functions that force readers to bounce across the file.
- **Cosmetic diff churn**: Reordering imports, renaming working variables, or reformatting untouched files unrelated to the goal.
- **Silent behavior change disguised as refactor**: Changing sorting order, error status codes, or null handling while claiming "refactor only".
- **Big-bang rewrite**: Deleting a battle-tested module from scratch instead of refactoring iteratively with tests green at every step.

## Definition of Done
- All existing tests + any new characterization tests pass without weakening assertions.
- Strict linter and compiler produce zero warnings (no dead code, no unused imports).
- Code is measurably clearer, shorter, or better bounded while preserving 100% of external behavior.
