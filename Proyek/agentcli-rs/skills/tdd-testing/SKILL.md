---
name: tdd-testing
description: Practice disciplined Test-Driven Development (Red-Green-Refactor) with deterministic unit, integration, contract, and property tests that catch real regressions without flakiness.
---

# Test-Driven Development & Verification (Expert Playbook)

## When to Activate
Use when implementing new business logic, fixing any bug, adding a parser/validator/state machine, refactoring risky code, or repairing flaky or low-confidence test suites.

## Non-Negotiable Principles
1. **Red → Green → Refactor**: Watch the test FAIL for the *right* reason first (proves the test actually exercises the bug/feature), implement the minimal code to turn it GREEN, then refactor while staying green.
2. **Test Behavior, Not Private Implementation**: Assert observable outputs, state transitions, error contracts, and side effects at public boundaries — never assert private helper call order so refactoring never breaks valid tests.
3. **Zero Flakiness Tolerance**: Tests MUST be 100% deterministic across machines, CPUs, timezones, and parallel runs. Never rely on wall-clock `sleep()`, real external internet hosts, fixed global ports, or shared mutable `~/.config` directories.
4. **Minimize Mocks; Prefer Real Logic + In-Memory Fakes**: Mock only slow/nondeterministic external boundaries (HTTP LLM endpoints, external APIs, clocks, OS prompts) via domain ports. Never mock the unit under test!
5. **Negative Paths Are Mandatory**: Every happy-path test needs sibling tests for invalid input, boundary values, empty state, and failure recovery.

## The Practical Test Pyramid

| Layer | Purpose | Characteristics |
|---|---|---|
| **Unit Tests (Bulk)** | Pure domain logic, parsers, validators, state machines, policies | Milliseconds, zero disk/network, pure in-memory inputs/outputs |
| **Integration / Contract Tests** | Application use cases + real filesystem/SQLite/local mock HTTP server (`127.0.0.1:0`) | Tests real serialization, permissions, retry backoff, DB constraints, error mapping |
| **E2E / PTY / Parity Smoke** | Real compiled binary, CLI flags, TTY/PTY interactions, full architecture audit | Few high-value journeys verifying wiring end-to-end |

## High-Signal Test Design Patterns

### 1. Boundary & Equivalence Matrix
For every parser, numeric bound, slicer, or validator, test:
- **Empty / Zero / None**: `""`, `[]`, `0`, missing optional fields.
- **Minimum / Maximum / Off-by-one**: `limit = 1`, `limit = max`, `limit = max + 1`, single-element list, exact buffer boundary.
- **Hostile / Tricky Encoding**: multi-byte UTF-8 (`"🚀 café 日本語"`), CRLF (`\r\n`), leading/trailing whitespace, `../traversal`, special regex/glob chars (`*`, `?`, `[`, `]`).
- **Error & Retry Paths**: HTTP `429` with `Retry-After`, `500` transient then `200`, `401` immediate fail without retry, malformed JSON, truncated stream, cancelled task.

### 2. Arrange → Act → Assert (AAA) Clarity
- Keep each test focused on **one clear contract** with a descriptive name (`rejects_path_traversal_in_skill_spec`, not `test_skill_3`).
- Isolate filesystem & config state with unique per-test temp directories (`tempdir` + `AGENTCLI_HOME` / explicit repo constructor) and clean up reliably.
- Bind local mock HTTP/TCP servers to port `0` (OS-assigned ephemeral port) so parallel tests never collide on `localhost:8080`.
- Inject clocks/IDs/RNGs through traits/parameters rather than sleeping or calling `SystemTime::now()` directly in logic under test.

### 3. Bug-Fix Regression Protocol
1. Write a minimal test reproducing the exact reported bug.
2. Run ONLY that test and confirm it **FAILS** with the reported symptom.
3. Implement the smallest root-cause fix.
4. Re-run the test (confirm **PASS**), then run the entire test suite + linter to ensure zero side effects.

### 4. Eliminating Flaky Tests
When encountering a flaky test, check these top 5 culprits immediately:
1. Shared temp dir, shared env var mutation across parallel threads (`std::env::set_var` races!), or shared `~/.config` files.
2. Fixed sleep (`sleep(100ms)`) racing CPU load instead of event/condition synchronization (`wait_for` / channel / barrier).
3. Unordered `HashMap`/`HashSet` iteration order asserted against exact string output without sorting.
4. Hardcoded localhost port collisions.
5. Timezone, locale, or current-date boundary assumptions.

## Anti-Patterns (Red Flags)
- **Tautological mock test**: Mocking every dependency to return canned data and asserting the mock was called, proving zero real behavior.
- **Over-asserting brittle snapshots**: Asserting exact ANSI escape byte sequences or timestamps instead of semantic behavior.
- **Ignoring test failures or deleting failing tests** to make CI green.
- **Testing only happy paths** while error handling, permission denials, and cancellation paths remain 0% covered.

## Definition of Done
- Every new behavior and bug fix has a focused, deterministic automated test that fails without the code change and passes with it.
- Full test suite runs cleanly with zero warnings, zero skipped broken tests, and zero pollution of user home/workspace directories.
