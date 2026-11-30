---
name: migration-upgrade
description: Plan and execute safe migrations and upgrades for dependencies, runtimes, frameworks, APIs, config formats, and legacy systems using staged cutovers, compatibility shims, and rollback gates.
---

# Deprecation, Upgrades & System Migrations (Expert Playbook)

## When to Activate
Use when upgrading major frameworks/SDKs/languages, deprecating old APIs or config schemas, migrating from a legacy runtime/system to a new one, or sunsetting features with active users.

## Non-Negotiable Principles
1. **Never Do Big-Bang Blind Cutovers**: Break migrations into reversible phases (Inventory → Compatibility/Dual-Run → Parity Verification → Cutover → Sunset/Cleanup).
2. **Read Official Release Notes & Breaking Changes First**: Never upgrade a major version by bumping a number and hacking away compiler errors without reading the official migration guide.
3. **Preserve User State & Backward Compatibility**: Existing user config files, saved sessions, CLI flags, and stored data MUST either load seamlessly or auto-migrate idempotently with a safe backup.
4. **Verify Parity Quantitatively**: Before deleting a legacy system or flipping default traffic, run automated parity tests proving the replacement matches (or explicitly improves on) every critical behavior.
5. **Sunset Completely When Done**: Once cutover is verified and stable, actually delete dead shims, legacy paths, and obsolete tests — half-finished migrations are the #1 source of permanent codebase rot.

## Step-by-Step Migration Protocol

### Phase 1: Inventory & Blast-Radius Audit
- List every consumer, call site, config file, persisted data format, symlink, CI job, and doc referencing the old system (`grep` exhaustively across the repo).
- Classify each usage: **Public contract** (must preserve/deprecate gracefully) vs **Internal** (can migrate atomically).
- Identify version/data compatibility boundaries (e.g., can old config JSON be parsed by the new binary? Can old and new binaries read the same DB during rollout?).

### Phase 2: Choose the Right Migration Pattern
| Scenario | Proven Pattern |
|---|---|
| **Subsystem / Runtime Rewrite** (e.g., Node → Rust) | **Strangler Fig + Parity Harness**: build replacement alongside old, verify full behavioral parity via automated parity suite, cut over entry point/symlinks, then remove legacy code cleanly |
| **Database / Persisted Schema** | **Expand → Migrate → Contract**: add new column/field (optional with default) → dual-read/backfill → switch writers → drop old field in a subsequent release |
| **Config / Local File Format** | **Tolerant Reader + Idempotent Upgrader**: parse both v1 and v2 schemas (`#[serde(alias = "...")]`, `#[serde(default)]`), write v2 cleanly, never crash on unknown legacy keys |
| **Public API / CLI Flag Sunset** | **Deprecation Lifecycle**: introduce replacement → emit clear warning with exact replacement command & timeline → observe usage drop to zero → remove in next major version |
| **Major Dependency / Framework Upgrade** | **Stepwise Version Ladder**: upgrade one major version at a time (e.g., v17 → v18 → v19) using official codemods, running full test/lint/build at every step |

### Phase 3: Execute & Verify Parity
1. Keep lockfiles updated and clean (`Cargo.lock`, `package-lock.json`, `uv.lock`).
2. Run full automated verification after each phase: unit tests, integration tests, linter (`-D warnings`), release build, and parity/smoke suite.
3. Explicitly test **upgrade paths from old state** (e.g., feed an old v1 config/session fixture into the new version and assert clean migration with zero data loss).
4. Verify rollback: if cutover fails, confirm how to revert cleanly within minutes without corrupting state.

### Phase 4: Clean Decommissioning
- Delete superseded source directories, dead feature flags, temporary compatibility adapters (once past sunset window), and stale CI jobs.
- Update `README.md`, `AGENTS.md`, symlinks, and architecture docs so zero stale references remain.

## Anti-Patterns (Red Flags)
- Upgrading 15 unrelated major dependencies in one single giant commit so nobody can bisect which package broke runtime behavior.
- Deleting a legacy system before verifying parity on edge cases (error paths, CLI flags, TTY/PTY behavior, permissions, config loading).
- Leaving two parallel implementations alive forever ("we'll delete the old one next sprint") causing double maintenance and divergent bugs.
- Breaking persisted user configs/sessions silently on startup instead of providing tolerant defaults or automatic migration.

## Definition of Done
- Automated parity & upgrade-from-legacy tests pass cleanly.
- Rollback procedure is clear and safe.
- Dead legacy code/config/docs are cleanly retired (or tracked with an explicit sunset date if still in deprecation window).
