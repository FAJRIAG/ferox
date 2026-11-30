---
name: git-workflow
description: Execute disciplined Git workflows including atomic commits, Conventional Commits, safe branching/rebasing, conflict resolution, git bisect, SemVer releases, and secret hygiene.
---

# Git Workflow & Versioning (Expert Playbook)

## When to Activate
Use when preparing commits, organizing branches, resolving merge/rebase conflicts, isolating regressions with `git bisect`, cutting releases/tags, or auditing history before pushing.

## Non-Negotiable Safety Rules
1. **Never commit secrets or junk**: Always inspect `git status` and `git diff --staged` before committing. Reject `.env*`, API keys, tokens, private keys, personal URLs, build artifacts, or temporary scratch files.
2. **Never rewrite shared history destructively**: Never `git push --force`, `git reset --hard`, or `git checkout -- .` on shared branches (`main`, `release/*`) or destroy uncommitted user work unless explicitly instructed.
3. **One commit = one coherent logical change**: Never bundle an unrelated refactor, formatting sweep, and bug fix into one massive commit — keep commits atomic, bisect-safe, and individually revertable.
4. **Every commit must build & pass tests**: Never commit broken intermediate states to a main or review branch.
5. **Respect hooks and signing**: Never pass `--no-verify` to bypass pre-commit/lint hooks unless the user explicitly asks and understands why.

## Step-by-Step Protocols

### 1. Pre-Commit Verification Ritual
Run before every commit:
```bash
git status -sb
git diff --stat
git diff --staged   # verify zero secrets, zero debug logs, exact intended hunks
```
- Stage explicitly by path (`git add path/to/file`) or interactively rather than blind `git add -A` when untracked files might exist.
- Verify the commit passes local tests, linter, and build.

### 2. Conventional Commits Standard
Format: `<type>(<scope>): <imperative summary <= 72 chars>`
- `feat`: new user-visible capability (bumps MINOR in SemVer)
- `fix`: bug fix (bumps PATCH in SemVer)
- `refactor`: behavior-preserving structural change
- `perf`: measurable performance improvement
- `test`: adding or improving tests
- `docs`: documentation-only changes
- `chore` / `ci` / `build`: tooling, pipelines, dependency maintenance
- Breaking change: append `!` (`feat(api)!: ...`) and include `BREAKING CHANGE:` in the commit body with exact migration guidance.
- In the commit body, explain **WHY** the change was made, key trade-offs, and verification evidence — not a filename listing (git already tracks changed files).

### 3. Safe Conflict Resolution (Merge & Rebase)
1. Never blindly pick `--ours` or `--theirs` without reading BOTH sides of every conflicted hunk.
2. Inspect the intent of each side using `git log -p -n 3 MERGE_HEAD -- <file>` (or `REBASE_HEAD`).
3. Preserve invariants from both branches, remove all conflict markers (`<<<<<<<`, `=======`, `>>>>>>>`), and re-run the full test suite + build after resolving.
4. If a rebase goes sideways, abort cleanly (`git rebase --abort`) rather than patching over mangled state.

### 4. Finding Regressions with `git bisect`
When a feature used to work and broke in an unknown commit:
```bash
git bisect start
git bisect bad HEAD
git bisect good <known-good-sha-or-tag>
git bisect run <deterministic-test-command>
git bisect reset
```
Always prefer an automated exit-code test script (`0` = good, `1` = bad, `125` = skip unbuildable commit).

### 5. Semantic Versioning & Release Cutting
- **MAJOR (`X.0.0`)**: Breaking public API/CLI/config/protocol changes.
- **MINOR (`0.X.0`)**: Backward-compatible new features or commands.
- **PATCH (`0.0.X`)**: Backward-compatible bug/security fixes.
- Release checklist:
  1. Ensure clean working tree on release branch and all CI/local gates pass.
  2. Bump version consistently across manifests (`Cargo.toml`, `package.json`, lockfile) and verify `--version` output.
  3. Update changelog/release notes from actual commits since previous tag (`git log <prev-tag>..HEAD --oneline`).
  4. Create an annotated tag (`git tag -a vX.Y.Z -m "Release vX.Y.Z"`), never move/delete a published tag.

## Anti-Patterns (Red Flags)
- Giant `WIP` / `misc fixes` / `update` commits mixing 15 unrelated files.
- Committing commented-out code, `console.log`/`dbg!`, `.DS_Store`, or machine-specific paths.
- Force-pushing over someone else's commits or running destructive git clean commands without checking untracked files.
- Amending a commit that has already been pushed to a shared branch.

## Definition of Done
- `git status` is clean, diff is strictly scoped, zero secrets exist in staged or committed diffs.
- Commit message follows Conventional Commits and accurately describes the change.
- Push succeeds cleanly with remote tracking up to date (only push when requested or part of workflow).
