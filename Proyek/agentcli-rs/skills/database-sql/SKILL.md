---
name: database-sql
description: Database schema design, safe reversible migrations, query tuning, indexing, transactions, and eliminating N+1 query bottlenecks.
---

# Database & SQL Engineering

- Design normalized schemas with explicit primary/foreign keys, `NOT NULL` constraints, unique constraints, and timestamps; denormalize only with measured read bottlenecks.
- Make schema migrations zero-downtime (expand-and-contract): add nullable columns/new indexes (`CONCURRENTLY` in Postgres) first, backfill in batches, switch reads/writes, then drop old columns in a later release.
- Always use parameterized queries / prepared statements — never interpolate untrusted input into SQL strings.
- Inspect slow queries with `EXPLAIN (ANALYZE, BUFFERS)` before adding indexes; verify composite index column order matches equality predicates first, then range/sort columns.
- Eliminate N+1 queries with joins, `WHERE id IN (...)` batching, or dataloaders; wrap multi-statement invariants in explicit transactions with bounded scope.
