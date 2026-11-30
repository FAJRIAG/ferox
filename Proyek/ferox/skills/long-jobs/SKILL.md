---
name: long-jobs
description: Execute and supervise long-running builds, test suites, migrations, downloads, and local dev servers safely with bounded timeouts, clean log inspection, and zero orphan processes.
---

# Long-Running Jobs & Process Hygiene (Expert Playbook)

## When to Activate
Use when running commands that take more than a few seconds or stay alive indefinitely: full release builds, large integration/E2E suites, database migrations/backfills, Docker builds, downloads, or local dev servers.

## Non-Negotiable Principles
1. **Never block blindly without visibility**: Long commands must either run with explicit progress/log redirection or structured background supervision — never leave a terminal hanging indefinitely with no timeout.
2. **Zero orphan processes**: Every spawned background server, watcher, or subprocess MUST have a tracked PID/process group and an explicit teardown path before finishing.
3. **Read the real signal, not 50,000 lines of noise**: Redirect verbose build/test logs to a temp file when output is huge, then inspect exit code + first error + tail context.
4. **Respect idempotency & partial state**: Before retrying a failed migration, download, or build job, check what partial state was already written so retries do not corrupt or duplicate work.
5. **Kill cleanly, then escalate**: Send `SIGTERM` to the process group first so servers flush state and release ports; escalate to `SIGKILL` only if unresponsive after a brief grace period.

## Step-by-Step Execution Protocol

### 1. Pre-Flight Check Before Starting Heavy Jobs
- Estimate duration and resource impact (CPU, RAM, disk space, network, locks).
- Verify prerequisites in < 2 seconds first (required binaries on `PATH`, free disk space, target port not already bound, credentials present) so you do not fail at minute 8 of a 10-minute build.
- For builds/tests, run the **narrowest fast check first** (single unit test / `cargo check` / `tsc --noEmit`) before triggering a full workspace release build.

### 2. Running Bounded Long Commands (Builds, Tests, Migrations)
- Combine strict shell safety: `set -o pipefail` so piped commands never mask a non-zero exit code!
  - Bad: `cargo test | tail -n 30` (returns `tail`'s exit code `0` even when tests FAIL!).
  - Good: `set -o pipefail; cargo test 2>&1 | tee /tmp/test.log | tail -n 60` or save log and inspect exit status explicitly.
- Always enforce a sensible timeout on commands that can hang on network/locks/interactive prompts (pass `--no-interactive`, `--yes`, `CI=true`, `GIT_TERMINAL_PROMPT=0` so tools never hang waiting for stdin!).

### 3. Supervising Daemons & Dev Servers
When starting a local server for testing/verification:
1. Check if the port is already occupied (`lsof -iTCP:<port> -sTCP:LISTEN -nP`).
2. Start with stdout/stderr logged to a deterministic file and capture PID (`$!`).
3. Wait for readiness using a **bounded active readiness loop** (e.g., poll health endpoint every 0.5s up to 15s max) — never use blind `sleep 10` hoping it booted.
4. Verify the PID is still alive during the wait loop; if it exited early, print the log immediately instead of waiting out the full timeout.
5. Always stop the server (`kill -TERM <pid>`) when verification completes unless the user explicitly asked to keep it running.

### 4. Handling Stalls, Interrupts, and Failures
- When a job stalls: inspect process tree (`ps -ef` / `pgrep -P`), open sockets/files, and last log lines to identify whether it is waiting on stdin, a lock, DNS/network, or CPU compilation.
- When a test/build fails with huge output: locate the **FIRST** compiler error or failing assertion (later errors are usually cascades), not just the bottom summary line.
- For batch migrations/backfills: process in checkpointed chunks with progress logging (`processed X / Y, cursor = Z`) so interruption resumes cleanly without reprocessing from zero.

## Anti-Patterns (Red Flags)
- Piping a test/build command into `head`/`tail`/`grep` without `set -o pipefail` and mistakenly thinking exit code `0` means success.
- Running interactive commands (`git`, `ssh`, `npm init`, `apt`, `sudo`) without non-interactive flags inside non-TTY automation, causing silent hangs.
- Polling a background task in a tight busy-wait loop (`while true; do ...; done` without sleep or max iterations).
- Leaving zombie dev servers, database containers, or test watchers running on localhost ports after finishing a task.
- Ignoring partial temp files or lockfiles left behind after cancelling a job.

## Definition of Done
- Exact exit code and verification summary of the job are confirmed (never inferred from truncated logs).
- Any temporary daemons, watchers, or scratch files spawned solely for testing are cleanly terminated/removed.
- If a failure occurred, the exact root error from the log is surfaced cleanly.
