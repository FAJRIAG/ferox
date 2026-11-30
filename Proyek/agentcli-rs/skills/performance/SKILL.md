---
name: performance
description: Profile and optimize CPU, memory, I/O, network, database, and frontend performance using measure-first baselines, bottleneck ranking, algorithmic fixes, and before/after benchmarks.
---

# Performance Optimization (Expert Playbook)

## When to Activate
Use when response latency, throughput, startup time, memory usage, bundle size, UI frame rate, or database query cost misses targets — or when investigating performance regressions.

## Non-Negotiable Principles
1. **Measure first, optimize second**: Never optimize from intuition. Capture a reproducible baseline metric (p50/p95/p99 latency, RSS memory, alloc count, flamegraph, or Lighthouse/bundle report) BEFORE changing a single line.
2. **Attack the #1 bottleneck (Amdahl's Law)**: Optimizing a function that takes 3% of runtime yields at most a 3% speedup. Always find where > 50% of time or allocations actually go.
3. **Architecture & algorithms beat micro-tweaks**: Fixing `O(N^2)` → `O(N log N)`, eliminating N+1 I/O round-trips, or removing redundant work gives 10x–1000x gains; hand-unrolling loops gives 2% and hurts readability.
4. **Verify correctness AND improvement after**: Every optimization must pass all existing tests AND prove a real measured delta on the same benchmark harness.
5. **Know the cost of caching**: Caching trades memory and invalidation complexity for latency. Never add a cache until you have eliminated wasteful work and explicitly defined TTL/invalidation/bounded size.

## Step-by-Step Optimization Protocol

### Phase 1: Establish Reproducible Baseline
- Define the exact target metric and workload (realistic data size, concurrency, cold vs warm cache, release/production build — NEVER profile Rust `debug` or React `development` builds!).
- Record baseline numbers across multiple runs (report median + p95/p99, not a single lucky run).

### Phase 2: Profile the Right Layer
| Layer | Tools & Signals to Inspect |
|---|---|
| **Rust / Native CPU & Mem** | `cargo build --release`, `cargo bench` / `criterion`, `samply` / `Instruments` / `perf`, `dhat` / heaptrack; check allocations per iteration, cloning inside hot loops, regex recompilation, lock contention |
| **Node / TS / Browser** | Chrome DevTools Performance/Memory profiles, `--cpu-prof`, bundle analyzer (`source-map-explorer`), React Profiler; check main-thread long tasks (>50ms), layout thrashing, waterfall fetches, oversized deps |
| **Python** | `cProfile` + `snakeviz`, `py-spy`, `tracemalloc`; push tight loops to vectorized/C/built-in ops, reduce attribute lookup & per-item serialization overhead |
| **Database / Backend** | `EXPLAIN (ANALYZE, BUFFERS)`, slow query logs, connection pool wait times, lock waits, payload sizes, N+1 query counts per request |
| **Network / I/O** | Request waterfall, DNS/TLS reuse (HTTP keep-alive / connection pooling), compression (`gzip`/`zstd`/`br`), streaming vs full-buffer reads |

### Phase 3: Apply High-Leverage Optimization Levers (In Order)
1. **Eliminate unnecessary work**: Remove dead recomputation, duplicate queries, repeated regex/schema compilation (`OnceLock`/`LazyLock`), and unrequested fields/payloads.
2. **Fix algorithmic complexity**: Replace linear scans inside loops (`Vec::contains` in `O(N^2)`) with `HashSet`/`HashMap` or sorted binary search (`O(N)` / `O(N log N)`).
3. **Collapse I/O round-trips**: Batch queries (`IN` / `ANY`), pipeline/parallelize independent read-only I/O (`tokio::join!` / `Promise.all` with bounded concurrency), use HTTP connection pooling and buffered I/O (`BufReader`/`BufWriter`).
4. **Cut allocation & serialization churn**: Pre-allocate known capacities (`Vec::with_capacity`), reuse buffers, borrow (`&str`, `Cow<str>`) instead of cloning in hot paths, stream large files instead of reading entire gigabytes into RAM.
5. **Bounded caching (last resort)**: Add size-bounded LRU/TTL cache with hit/miss metrics and an explicit invalidation rule on writes.

### Phase 4: Guard Against Regressions
- Re-run the exact same release-mode benchmark and compare baseline vs optimized (e.g., `p95: 420ms -> 38ms (-91%), peak RSS: 180MB -> 44MB`).
- Check for trade-offs: did memory spike, did tail latency worsen under contention, did code clarity degrade disproportionately?
- Add a lightweight benchmark or performance assertion (e.g., max query count or payload cap) so future commits do not silently regress.

## Anti-Patterns (Red Flags)
- Benchmarking debug/unoptimized builds (`cargo test` instead of `--release`, dev-mode React).
- Premature `unsafe` code, custom allocators, or unreadable bit-hacks before profiling proves the function is even hot.
- Unbounded in-memory `HashMap` caches that slowly OOM production processes.
- Spawning unbounded parallel tasks (`Promise.all` over 10,000 items) that exhaust file descriptors, DB connections, or rate limits.
- Claiming "faster" without showing actual before/after numbers.

## Definition of Done
- Concrete before/after metrics from the same realistic release-mode workload are reported.
- All tests and invariants pass without weakening correctness or readability.
- Memory bounds, concurrency caps, and cache eviction rules (if any) are explicitly enforced.
