---
name: planning-spec
description: Turn ambiguous requests or large features into concrete specifications, explicit edge cases, acceptance criteria, and ordered incremental implementation tasks.
---

# Planning & Task Breakdown

- Clarify ambiguous requirements, target users, constraints, and non-goals up front instead of silently guessing.
- Write a concise spec before coding large changes: problem statement, exact contracts/interfaces, data/state changes, edge cases, and failure modes.
- Decompose work into small, independently verifiable vertical slices (each slice compiles, passes tests, and delivers a coherent behavior).
- Identify hidden dependencies, migration/compatibility risks, and rollback points before editing the first file.
- Define a concrete Definition of Done (commands to build, lint, test, and verify end-to-end) for every milestone.
