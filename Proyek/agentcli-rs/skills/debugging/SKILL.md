---
name: debugging
description: Systematic scientific root-cause debugging for failing tests, crashes, regressions, and production bugs. Isolates root causes with falsifiable hypotheses before editing code.
---

# Root-Cause Debugging (Expert Playbook)

## When to Activate
Use whenever a test fails, a build breaks, runtime behavior diverges from expectations, a race/flake appears, or an unexpected error occurs. **Never guess-and-patch.**

## Non-Negotiable Principles
1. **Reproduce before theorizing**: Get a deterministic failing command, test case, or minimal repro script first. Read the FULL error message, exit code, and stack trace — never skim only the last line.
2. **One hypothesis, one variable**: Change one thing at a time and predict the exact outcome before running. Random multi-file edits destroy causality.
3. **Fix root cause, never mask symptoms**: Never add `.unwrap_or_default()`, empty `catch {}`, `sleep(500)`, or blind retry loops to silence a broken invariant.
4. **Trust runtime evidence over assumptions**: Inspect actual state, actual values, actual file paths, and actual versions — the bug almost always lives in an assumption you thought was "obviously true".
5. **Lock every fix with a regression test**: A bug is not fixed until a test fails before your patch and passes after it.

## Scientific Debugging Protocol

### Step 1: Capture Exact Failure Signal
- Run the exact failing command or test in isolation (`cargo test <name> -- --nocapture`, `pytest -vv -k <name>`, `npm test -- <file>`).
- Record: exact command, exit code, full stderr/stdout, environment/OS/toolchain differences, and whether the failure is 100% deterministic or intermittent.
- If it recently worked, immediately inspect recent changes: `git status`, `git diff`, `git log -n 10 --oneline`.

### Step 2: Narrow the Blast Radius (Binary Search the Problem)
- **Code path isolation**: Trace backwards from the exact failure line (`file:line`) through its callers and data inputs. Check every assumption at the boundary (types, encoding, nil/empty, ordering, path resolution, cwd, env vars).
- **History isolation**: If a regression was introduced between two commits, use `git bisect` (automated with a test command when possible) — `O(log N)` beats manual guessing every time.
- **Input minimization**: Shrink the failing input to the smallest payload that still triggers the bug. Often the minimal repro reveals the root cause immediately.

### Step 3: Form a Falsifiable Hypothesis
State explicitly before touching code:
> "I hypothesize the bug occurs because `[component X]` does `[behavior Y]` when `[condition Z]`. If true, inspecting/logging `[observation W]` will show `[value A]` instead of `[value B]`."

Verify the hypothesis with read-only inspection or temporary diagnostic logging/assertions. If the evidence contradicts your hypothesis, **discard it immediately** and formulate a new one.

### Step 4: Special Diagnostics by Bug Class
| Bug Class | High-Leverage Diagnostic Technique |
|---|---|
| **Intermittent / Flaky test** | Run 20–50x in a loop; inspect shared global state, temp-dir collisions, port reuse, wall-clock/timezone deps, or async ordering races |
| **Crash / Panic / Segfault** | Enable backtraces (`RUST_BACKTRACE=1`), check UTF-8 byte slicing vs char boundaries, integer underflow, null deref, or unguarded indexing |
| **Hang / Deadlock / Timeout** | Capture thread/task dump, inspect lock acquisition order, blocking I/O inside async runtime, unclosed pipe/stdin EOF, or orphaned child process group |
| **Wrong output / Stale state** | Verify which binary/artifact is actually executing (`which`, mtime, `--version`), check caches, stale config files, or shadowed env vars |
| **Network / HTTP / TLS error** | Inspect exact URL, method, headers (redact secrets), status code, raw response body, redirect chain, and proxy/DNS settings |
| **Build / Link / Type error** | Read the **first** compiler error (later errors are usually cascades), verify toolchain version and lockfile state |

### Step 5: Apply Minimal Root-Cause Fix & Verify
1. Remove any temporary debug prints/instrumentation.
2. Implement the smallest, cleanest fix directly addressing the proven root cause.
3. Add a focused regression test that reproduces the exact triggering condition.
4. Run: (a) the new regression test, (b) the full test suite, (c) linter/typecheck/build to confirm zero regressions.

## Anti-Patterns (Red Flags)
- **Shotgun debugging**: Editing 4 files simultaneously hoping the error disappears.
- **Fixing the test instead of the bug**: Weakening assertions or deleting failing tests without proving the spec changed.
- **Treating symptoms**: Wrapping a panic in `if let Ok(...)` or swallowing an error that indicates corrupted state.
- **Stale binary trap**: Editing source code and testing an outdated installed binary without rebuilding.
- **Stopping after 3 failed guesses**: If two hypotheses fail in a row, stop editing completely — step back, re-read the architecture from scratch, and question your foundational assumptions.

## Definition of Done
- Root cause is clearly explained with exact `file:line` evidence (not "somehow fixed").
- Minimal fix is applied with zero leftover debug artifacts.
- Regression test proves the failure is gone and the full relevant validation suite passes cleanly.
