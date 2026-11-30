---
name: architecture-ddd
description: Structure codebases using Clean Architecture and Domain-Driven Design with strict inward dependencies, pure domain logic, explicit ports/traits, and thin delivery layers.
---

# Clean Architecture & DDD

- Enforce the Dependency Rule: **Domain** depends on nothing external (no I/O, HTTP, DB, or UI frameworks); **Application** orchestrates use cases solely via domain port traits/interfaces; **Infrastructure** implements ports; **Interfaces** wires dependencies at the Composition Root.
- Model business invariants inside pure domain entities and value objects so invalid states are unrepresentable and unit-testable in milliseconds without mocks of network/disk.
- Keep one canonical execution path per use case across CLI, TUI, HTTP, or workers — never duplicate business rules in controllers or UI components.
- Isolate adapter wiring in a single Composition Root; inject concrete implementations rather than reading global singletons deep inside logic.
- Guard layer boundaries with an automated architecture fitness check in CI.
