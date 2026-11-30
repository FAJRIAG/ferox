---
name: performance
description: Evidence-driven performance profiling and optimization across CPU, memory, I/O, network, database queries, and frontend Core Web Vitals.
---

# Performance Optimization

- **Measure before optimizing**: capture a reproducible baseline (latency p50/p95, throughput, allocations, bundle size, or `EXPLAIN ANALYZE`) and identify the real bottleneck first.
- Fix algorithmic & I/O bottlenecks before micro-optimizations: eliminate O(n^2) loops on large inputs, N+1 queries, redundant serialization, blocking calls on async event loops, and sequential independent I/O (batch or parallelize).
- Reduce unnecessary allocations and copies in hot paths; stream large payloads instead of buffering entire files/responses into memory.
- Cache only with an explicit invalidation strategy, bounded size/TTL, and measured hit-rate benefit.
- Re-measure after every change and keep only optimizations that show clear, verified improvement without sacrificing correctness.
