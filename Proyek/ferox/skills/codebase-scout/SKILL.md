---
name: codebase-scout
description: Rapidly map unfamiliar repositories, trace execution and data flows across files, identify architectural entry points and hotspots, and produce compressed high-signal context briefs.
---

# Codebase Scout & Architecture Mapping (Expert Playbook)

## When to Activate
Use when entering a new or unfamiliar repository, answering "how does X work?", locating where a bug or feature lives across many modules, or gathering exact file/symbol context before planning an edit.

## Non-Negotiable Principles
1. **Top-down, then targeted**: Map repo structure and manifests first; never open dozens of random files hoping to stumble on the answer.
2. **Evidence over memory**: Every claim about file paths, symbols, control flow, or config keys must come from actual tool output read in this session.
3. **Trace across boundaries**: Follow execution from entry point → router/dispatcher → use case → domain logic → I/O adapter → tests; never stop at the first grep hit.
4. **Budget context ruthlessly**: Use `glob` and `grep` to narrow candidates, then read targeted line ranges instead of dumping 2,000-line files unnecessarily.
5. **Parallelize read-only exploration**: Batch independent `glob`, `grep`, and `read_file` calls together to slash latency.

## Step-by-Step Reconnaissance Protocol

### Phase 1: Repository Shape & Ground Rules (First Pass)
Read in parallel:
- Top-level directory tree (`list_dir` / `glob` shallow)
- Project rules & docs (`AGENTS.md`, `CLAUDE.md`, `README.md`, `CONTRIBUTING.md`)
- Build/package manifests (`Cargo.toml`, `package.json`, `pyproject.toml`, `go.mod`, `Makefile`, CI workflows)

Extract: language/runtime, workspace layout, test/lint/build commands, dependency stack, and explicit architectural rules.

### Phase 2: Locate Entry Points & Composition Root
Find where the program boots and wires dependencies:
- CLI/binary: `main.*`, `cli/`, `cmd/`, argument parser definitions.
- Web/API server: router registration, middleware chain, dependency injection container.
- Frontend: root layout, router/pages, global state store, API client layer.
- Background jobs: queue consumers, cron schedules, worker bootstrap.

### Phase 3: Trace the Target Feature / Symbol
1. **Find definition & call sites**: `grep` for exact symbol, route path, CLI flag, error string, or config key.
2. **Follow data shape**: Inspect the input struct/schema, every transformation along the call graph, persistence reads/writes, and emitted output/events.
3. **Inspect tests & fixtures**: Test files often reveal the cleanest mental model, invariants, edge cases, and mock seams in the codebase.
4. **Check recent history (if relevant)**: `git log -n 10 --oneline -- <path>` reveals recent design intent, hot areas, and past bug fixes.

### Phase 4: Synthesize a Compressed Context Brief
Report findings concisely in a structured map so planning or implementation can start immediately:
- **Entry points & ownership**: `file:line` for bootstrap, core logic, I/O adapters, and tests.
- **Execution flow**: Linear or branching call chain (`A (file:L10) -> B (file:L45) -> C (file:L112)`).
- **Key invariants & constraints**: Layer boundaries, concurrency primitives, config/env knobs, error contracts.
- **Hotspots / Risks**: Tightly coupled callers, hidden global state, untested branches, or subtle side effects.

## Search Heuristics
- Search for **error messages, log strings, CLI flags, or HTTP paths** first — they are uniquely greppable and jump straight to the active code path.
- Search for **trait/interface implementations** (`impl Foo for`, `implements Foo`, `class .*\(Foo\)`) to avoid missing polymorphic dispatch targets.
- Check **config & environment variable reads** (`env::var`, `process.env`, `os.getenv`) to uncover hidden runtime behavior toggles.
- Exclude build/vendor noise (`.gitignore`-aware glob/grep, skip `target/`, `node_modules/`, `dist/`, lockfiles).

## Anti-Patterns (Red Flags)
- Guessing symbol names, config keys, or file paths from convention without reading the actual files.
- Reading entire generated files, lockfiles, or minified bundles into context.
- Stopping after finding a wrapper or trait definition without locating the concrete implementation wired at runtime.
- Returning a wall of raw file dumps instead of a synthesized map with `file:line` citations.

## Definition of Done
- Every key file, symbol, and boundary involved in the target area is cited with verified `file:line` references.
- The exact build, lint, and test commands for the target area are identified.
- Open ambiguities or hidden couplings are explicitly called out before any edit begins.
