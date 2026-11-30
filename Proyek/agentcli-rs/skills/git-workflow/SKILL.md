---
name: git-workflow
description: Safe Git practices for inspecting changes, crafting atomic conventional commits, checking for secrets, and verifying builds before pushing.
---

# Git Workflow

- Always run `git status` and `git diff` before staging to verify every modified or untracked file belongs in the commit.
- Never commit `.env`, API keys, tokens, private keys, build outputs (`target/`, `dist/`, `node_modules/`), or temporary scratch files.
- Keep commits atomic (one purpose per commit) using clear Conventional Commits (`feat:`, `fix:`, `refactor:`, `test:`, `docs:`, `chore:`).
- Run project tests and linters before committing; never use `--no-verify` or force-push (`git push --force`) unless explicitly requested.
- Only push to remote when the user asks to push.
