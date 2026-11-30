---
name: refactor-clean
description: Safe incremental refactoring for clarity and modularity without changing external behavior or breaking architecture boundaries.
---

# Safe Refactoring

- Establish a green baseline first: run existing tests before making structural changes.
- Separate refactoring from feature work — do not mix behavior changes into a cleanup commit.
- Preserve public interfaces, CLI contracts, file formats, and layer boundaries; inspect all callers (`grep`) before renaming or moving symbols.
- Make small, reversible edits: remove duplication, simplify nested control flow, clarify names, and delete dead code.
- Re-run tests and strict linter after each logical step to prove behavior is unchanged.
