---
name: debugging
description: Systematic root-cause debugging workflow when tests fail, builds break, or runtime behavior diverges from expectations. Prevents blind trial-and-error edits.
---

# Root-Cause Debugging

- **Reproduce first**: run the failing test or minimal reproduction command and read the exact error message, exit code, and stack trace in full.
- **Inspect before editing**: read the failing function, its callers, and recent changes (`git diff`, `git log -n 5`) before touching code.
- **Form a falsifiable hypothesis**: state what you believe is broken and what observation would prove or disprove it.
- **Fix the root cause, not the symptom**: avoid swallowing errors, silencing warnings, or adding speculative retries that mask broken invariants.
- **Lock it with a regression test**: add or update a focused test that fails without the fix and passes with it, then re-run the full relevant test suite.
