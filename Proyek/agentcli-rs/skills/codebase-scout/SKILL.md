---
name: codebase-scout
description: Rapid read-only codebase exploration to map repository structure, entry points, data flow, key abstractions, and dependency graphs before making changes.
---

# Codebase Exploration

- Start broad, then drill deep: inspect top-level directories, manifest files (`Cargo.toml`, `package.json`, `go.mod`, `pyproject.toml`), and project rules (`AGENTS.md`/`README.md`) first.
- Locate the real entry points (`main`, router, CLI parser, composition root) and trace one representative end-to-end request/command through every layer.
- Use `glob` and `grep` in parallel to find definitions, callers, and tests rather than reading unrelated files sequentially.
- Produce a crisp architecture map: directory roles, key types/functions with exact paths, state/storage locations, and how to build & test.
- Never guess file paths, symbols, or conventions — verify directly from files before proposing edits.
