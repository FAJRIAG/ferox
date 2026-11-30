---
name: architecture-ddd
description: Enforce Clean Architecture, Hexagonal Ports & Adapters, and Domain-Driven Design boundaries so business logic stays pure, testable, and decoupled from I/O and UI frameworks.
---

# Clean Architecture & DDD (Expert Playbook)

## When to Activate
Use when designing a new module/service, adding tools/adapters/interfaces, refactoring tangled dependencies, reviewing architectural boundaries, or untangling business logic mixed with HTTP/DB/UI code.

## Non-Negotiable Architectural Invariants
1. **Dependency Rule (Inward Only)**: Source-code dependencies MUST point strictly inward toward Domain. Inner layers NEVER import outer layers, frameworks, or concrete I/O drivers.
2. **Pure Domain Core**: Domain models, value objects, invariants, and port traits contain zero filesystem, network, clock, randomness, environment, or UI dependencies.
3. **Ports Owned by the Core**: Define traits/interfaces in Domain/Application using domain terminology (e.g., `OrderRepository`, `PaymentGateway`), never adapter terminology (e.g., `PostgresClient`, `ReqwestWrapper`).
4. **Single Composition Root**: Instantiate concrete adapters and wire them into use cases in exactly one bootstrap module (`container` / `main`). Never construct concrete I/O adapters deep inside use cases.
5. **One Execution Path Across Delivery Surfaces**: CLI, TUI, HTTP API, gRPC, and background workers all call the same Application use cases; delivery layers only parse input, invoke use cases, and render output.

## Layer Responsibility Matrix

| Layer | Owns | Allowed Imports | Strictly Forbidden |
|---|---|---|---|
| **Domain** | Entities, Value Objects, Aggregates, Domain Errors, Pure Policies, Port Traits | Domain + pure std/serialization/parsing | DB drivers, HTTP clients, `fs`, `process`, async runtimes (where avoidable), UI frameworks, outer layers |
| **Application** | Use Cases / Interactors, Orchestration, Transaction boundaries, DTOs, Registry | Domain + Application | Concrete DB/HTTP/FS/OS adapters, UI/TUI/Web framework types, `Infrastructure`, `Interfaces` |
| **Infrastructure** | Concrete Port implementations (SQL, HTTP, FS, OS sandbox, LLM clients, Cache) | Domain + Infrastructure + I/O crates | Delivery/UI crates (`ratatui`, React, Express controllers), `Application` (unless explicit adapter), `Interfaces` |
| **Interfaces** | Composition Root, CLI/TUI/HTTP/GraphQL handlers, View Models, Input Parsing | All layers (wires Infra → App) | Duplicating domain rules or bypassing Application use cases |

## Step-by-Step Design Protocol

### 1. Identify Bounded Contexts & Ubiquitous Language
- Inspect existing modules and docs first; adopt the domain terms already used by the business and codebase.
- Separate concepts that share a name across contexts (e.g., `User` in Auth vs `Customer` in Billing vs `Author` in Publishing) rather than creating one giant god-model.

### 2. Model Invariants with Types (Make Illegal States Unrepresentable)
- Replace primitive obsession (`String`, `i64`, `bool`) with validated Value Objects (`Email`, `Money { minor_units, currency }`, `NonEmptyPath`, `SkillName`).
- Model lifecycles as explicit state machines / tagged enums (`OrderState::Draft | Confirmed { at } | Shipped { tracking } | Cancelled { reason }`) instead of 6 nullable columns.
- Enforce aggregate invariants inside aggregate methods so external code cannot mutate an entity into a half-valid state.

### 3. Introduce New Capabilities in the Right Order
When adding a feature (e.g., a new external integration or tool):
1. **Domain**: Define the value types, error enum, and port trait.
2. **Application**: Implement or extend the use case against the trait (testable immediately with in-memory fakes/mocks — zero real network or disk!).
3. **Infrastructure**: Implement the real adapter fulfilling the domain port; translate external library errors into domain errors at this boundary.
4. **Interfaces**: Wire the adapter in the Composition Root and expose it through the delivery layer (CLI/TUI/HTTP).

### 4. Keep Use Cases Cohesive & Thin
- One use case = one cohesive user/system intention (`create_order`, `run_turn`, `dispatch_slash_command`).
- If a use case grows multiple unrelated responsibilities, split by domain capability, not by arbitrary technical helper files (`utils.rs`, `helpers.ts`, `common.py` are architectural black holes).

### 5. Guard Against Accidental Coupling
- Never leak database models, HTTP request/response objects, or third-party SDK structs across a port boundary — map them at the Infrastructure adapter edge.
- Never pass global singletons or environment variables directly inside Domain/Application — inject explicit config structs via the Composition Root.
- Enforce boundary rules automatically in CI (import lint, `cargo` crate splits, `dependency-cruiser`, or automated parity/architecture audit scripts).

## Anti-Patterns (Red Flags)
- **Anemic Domain + Fat Controller**: Business rules living inside HTTP handlers, React components, or TUI event loops.
- **Leaky Abstraction**: A repository port returning `sqlx::Row` or `reqwest::Response` or accepting raw SQL strings.
- **Pass-Through Layer Bloat**: Creating 4 boilerplate wrapper layers for a 5-line pure helper — apply Clean Architecture to real boundaries (I/O, state, domain policies), not trivial math.
- **Circular Module Dependencies**: Domain importing Application or Infrastructure importing Interfaces.
- **Duplicated Business Rules**: Slight variations of validation or loop logic copy-pasted across TUI, REPL, and headless/API paths.

## Definition of Done
- Every new file sits in the exact architectural layer matching its responsibility.
- Domain and Application logic can be unit-tested with pure in-memory fakes without touching disk, network, or UI.
- Static/automated layer-dependency audit reports zero forbidden cross-layer imports.
- All delivery surfaces reuse the single Application use case path.
