---
name: code-review
description: Systematic evidence-backed code review for diffs, pull requests, and modified files. Checks correctness, edge cases, error handling, concurrency, and security with exact file/line references.
---

# Code Review

- Read the full diff (`git diff` / `git diff --staged`) and inspect surrounding context of every touched function — never judge a hunk in isolation.
- Prioritize findings by real impact:
  1. **Critical / Bug**: data corruption, crashes, race conditions, security vulnerabilities (injection, SSRF, secret leaks, auth bypass), broken error paths.
  2. **Edge cases & contracts**: off-by-one, empty/null inputs, UTF-8 slicing, resource/process leaks, partial failure rollback.
  3. **Maintainability**: dead code, duplicated logic, architectural boundary violations.
- Anchor every finding to exact `file:line`, explain the concrete failure scenario, and give the minimal fix.
- Verify whether tests actually cover the changed behavior; flag untested risky branches.
- Do not invent nitpicks when code is clean — state clearly if no defects are found.
