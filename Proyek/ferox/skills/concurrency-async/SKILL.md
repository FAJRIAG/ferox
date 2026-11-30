---
name: concurrency-async
description: Design and debug concurrent, multi-threaded, and async systems safely. Prevents race conditions, deadlocks, lock-across-await bugs, cancellation leaks, and unbounded fan-out.
---

# Concurrency, Async & Distributed Reliability (Expert Playbook)

## When to Activate
Use when writing or debugging async Rust (`tokio`), Node/TS promises, Go goroutines, Python `asyncio`, worker pools, queues, locks, HTTP retries, streaming pipelines, or distributed state synchronization.

## Non-Negotiable Principles
1. **Structured Concurrency Over Detached Chaos**: Every spawned task MUST have an owner, a cancellation signal, and a bounded lifetime. Avoid fire-and-forget tasks unless explicitly supervised with error logging and graceful shutdown.
2. **Bound Everything**: Every queue/channel, worker pool, parallel fan-out, retry loop, and I/O operation MUST have explicit capacity limits and timeouts. Unbounded concurrency turns slow upstreams into OOM crashes.
3. **Never Block Async Runtime Threads**: Never run heavy CPU loops, synchronous filesystem/network I/O, or blocking mutexes inside an async worker thread — offload CPU/blocking work (`spawn_blocking`, worker threads).
4. **Design for Cancellation Safety**: Assume any `.await` or `select!` branch can be dropped mid-execution. State mutations must remain consistent and child resources (sockets, subprocesses, temp files) must clean up via RAII/finally.
5. **Network Calls Will Fail and Duplicate**: Every remote call needs a connect timeout, read timeout, bounded jittered retry (only on retryable faults!), and idempotency key on mutations.

## Critical Failure Modes & Defenses

### 1. Deadlocks & Lock Contention
- **Lock Ordering**: If two locks `A` and `B` must be held simultaneously, acquire them in a single strict global order everywhere — better yet, eliminate nested locks entirely by cloning minimal data or using message passing (channels).
- **Never Hold a Lock Across `.await`**: Holding `std::sync::Mutex` across an `.await` blocks executor threads and causes deadlocks. Even with async mutexes, keep the critical section strictly memory-only: lock → read/mutate/clone → drop guard → `.await`.
- **Prefer Message Passing / Actor Ownership**: Owning mutable state inside a single task receiving typed commands over a bounded channel (`mpsc::channel(N)`) eliminates an entire class of lock-ordering bugs.

### 2. Cancellation & Resource Cleanup
- **Subprocess Cleanup**: Put child processes in their own process group (`setpgid`) with `kill_on_drop(true)` and an RAII drop guard sending `SIGTERM` (then `SIGKILL`) to `-pgid` so cancelling a task never leaks zombie subtrees.
- **State Rollback on Cancel**: If a multi-step operation (e.g., an agent turn, streaming write, or batch import) is cancelled mid-flight, atomically roll back partial state (truncate uncommitted messages, delete `.tmp` file) instead of leaving corrupted half-written artifacts.
- **Channel Draining**: Handle `Closed` / `Canceled` cleanly without panicking (`unwrap()` on `send()`/`recv()` panics during shutdown races).

### 3. Bounded Fan-Out & Backpressure
- Never run `join_all` / `Promise.all` over an unbounded user list.
- Enforce a concurrency cap using a `Semaphore` / `buffer_unordered(MAX_CONCURRENCY)` / worker pool (e.g., 4–16 concurrent requests).
- Use **bounded channels** so slow consumers exert backpressure on producers instead of buffering gigabytes in RAM.

### 4. Retries, Jitter & Circuit Breaking
- **Retry ONLY transient failures**: network reset, DNS timeout, HTTP `408`, `429` (respect `Retry-After`!), `500`, `502`, `503`, `504`.
- **NEVER retry**: `400`, `401`, `403`, `404`, `422`, deterministic parse errors, or non-idempotent writes without an idempotency key.
- **Exponential backoff with full jitter**: `delay = random(0, min(cap, base * 2^attempt))` prevents synchronized thundering herds when an upstream recovers.
- **Total retry budget**: Cap both attempt count AND total elapsed wall time.

### 5. Race Conditions (TOCTOU & Lost Updates)
- **Filesystem**: Never `if !exists(p) { write(p) }` when concurrent writers exist — write to a unique temp file in the same directory and `rename` atomically (or use `O_CREAT | O_EXCL`).
- **Database / Shared State**: Replace read-check-write with atomic SQL (`INSERT ... ON CONFLICT`, `UPDATE ... WHERE version = $old`, `SELECT ... FOR UPDATE SKIP LOCKED`) or compare-and-swap (CAS).

## Anti-Patterns (Red Flags)
- `std::thread::sleep` or synchronous `fs::read` inside hot `tokio` async handlers.
- Spawning background tasks in a loop with no `JoinHandle` tracking or `CancellationToken`.
- Retrying failed requests immediately in a tight loop (`0ms` delay) or retrying `4xx` validation/auth errors.
- Using `sleep(100ms)` in code or tests to "wait for another thread to finish".
- Ignoring partial errors in concurrent batches instead of collecting/propagating failures explicitly.

## Definition of Done
- Every concurrent boundary has explicit bounds (concurrency limit, channel capacity, timeout, retry cap).
- Cancellation and error teardown paths leave zero leaked tasks, locks, temp files, or orphan child processes.
- Concurrent behavior (parallelism, retry/backoff, cancellation/rollback) is verified with deterministic tests.
