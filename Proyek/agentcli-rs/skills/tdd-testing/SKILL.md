---
name: tdd-testing
description: Test-Driven Development and high-signal test engineering covering unit, integration, edge cases, and regression tests with isolated deterministic fixtures.
---

# Test-Driven Development & Testing

- Follow **Red → Green → Refactor**: write a failing test specifying the exact desired behavior first, implement the minimal code to pass, then clean up while staying green.
- Test **behavior and contracts**, not private implementation details — tests should survive internal refactoring cleanly.
- Cover critical paths systematically: happy path, empty/boundary inputs, malformed/UTF-8 inputs, error & cancellation paths, and concurrency/timeout limits.
- Keep tests 100% deterministic and isolated: use temporary directories, in-memory fakes/stub servers, and isolated config/home paths — never depend on external network or mutate the developer's real home directory.
- Run the targeted test while iterating, then the full test suite and strict linter before finishing.
