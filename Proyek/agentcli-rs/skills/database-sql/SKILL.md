---
name: database-sql
description: Design relational schemas, zero-downtime expand-contract migrations, composite B-tree/partial indexes, EXPLAIN ANALYZE query optimizations, and deadlock-safe transactions.
---

# Database & SQL Engineering (Expert Playbook)

## When to Activate
Use when designing tables/schemas, writing migrations, investigating slow queries or lock contention, eliminating N+1 ORM patterns, or implementing transactional consistency.

## Non-Negotiable Principles
1. **Schema enforces truth**: Put `NOT NULL`, `UNIQUE`, `CHECK`, and `FOREIGN KEY` constraints in the database — application validation alone always leaks under races, scripts, and multiple writers.
2. **Never lock production tables during migrations**: Assume every production table has millions of rows and active traffic; use online/concurrent DDL and Expand → Migrate → Contract.
3. **Measure queries with `EXPLAIN (ANALYZE, BUFFERS)`**: Never guess index effectiveness from intuition; inspect actual row estimates, index scans vs seq scans, heap fetches, and buffer hits/reads.
4. **Keep transactions short and deterministic**: Never perform HTTP calls, LLM requests, file I/O, or long sleeps inside an open database transaction.
5. **Parameterized queries always**: Zero string concatenation or interpolation of user data into SQL — even for `ORDER BY` or column names (use strict allowlists for identifiers).

## Step-by-Step Protocol

### 1. Schema & Data Modeling
- **Primary keys**: Use `BIGINT GENERATED ALWAYS AS IDENTITY` or time-ordered `UUIDv7` (avoid random UUIDv4 as clustered PKs on huge write-heavy tables due to B-tree page splits).
- **Money & precise decimals**: Store integer minor units (`BIGINT`, e.g., cents) + ISO-4217 currency code, or `NUMERIC(p, s)` — never `FLOAT`/`DOUBLE`.
- **Timestamps**: Always store UTC (`TIMESTAMPTZ` in Postgres, ISO-8601 UTC or epoch ms in SQLite) with `created_at` and `updated_at`.
- **Soft deletes vs hard deletes**: If using `deleted_at`, remember standard `UNIQUE(email)` breaks re-creation — use a partial unique index `UNIQUE (email) WHERE deleted_at IS NULL`.
- **JSONB discipline**: Use `JSONB` for truly semi-structured/extensible metadata; promote columns that need joins, foreign keys, sorting, or frequent aggregation into first-class relational columns.

### 2. Indexing Mastery
- **Composite index column order (Equality → Sort → Range)**:
  1. Columns filtered with `=` first (most selective or always-present tenant/foreign key first, e.g., `tenant_id`).
  2. Columns used in `ORDER BY` (matching sort direction if mixed `ASC`/`DESC`).
  3. Columns filtered with range operators (`>`, `<`, `BETWEEN`).
- **Covering indexes**: Use `INCLUDE (col1, col2)` (Postgres) to enable Index-Only Scans on hot read paths without bloating key comparison trees.
- **Partial indexes**: Add `WHERE status = 'pending'` for queue/outbox tables so the index stays tiny even when 99% of historical rows are `'completed'`.
- **Foreign keys**: Always index foreign-key columns on child tables (Postgres does NOT auto-index FKs; missing FK indexes cause full table scans and lock amplification on parent `DELETE`/`UPDATE`).
- **Avoid over-indexing**: Every extra index slows `INSERT`/`UPDATE`/`DELETE`, bloats WAL, and blocks HOT updates in Postgres.

### 3. Zero-Downtime Migrations (Expand → Migrate → Contract)
| Unsafe Operation | Zero-Downtime Safe Pattern |
|---|---|
| `CREATE INDEX idx ON big_table(col)` | `CREATE INDEX CONCURRENTLY idx ON big_table(col)` (outside transaction block) |
| `ALTER TABLE t ADD COLUMN c TEXT NOT NULL` (with volatile default or rewrite) | Add nullable → backfill in small batches (1k–5k rows, throttled) → `ADD CONSTRAINT ... NOT VALID` → `VALIDATE CONSTRAINT` → `SET NOT NULL` |
| `ALTER TABLE t RENAME COLUMN a TO b` | Expand: add `b`, dual-write `a` & `b` → backfill `b` → switch reads to `b` → Contract: stop writing `a`, drop `a` in a later release |
| `ALTER TABLE t DROP COLUMN c` | Remove all app/ORM reads & writes first, deploy, verify zero usage, then drop column |
| Bulk `UPDATE big_table SET ...` | Batch by primary key range with `LIMIT` + brief pause to avoid vacuum bloat and replication lag |

Always set `lock_timeout = '3s'` and `statement_timeout = '30s'` in migration sessions so a blocked DDL aborts cleanly instead of queuing all production reads/writes behind an `ACCESS EXCLUSIVE` lock!

### 4. Query Optimization & N+1 Elimination
- **Eliminate N+1 queries**: Replace per-row loop queries with `JOIN`, `WHERE id = ANY($1)` / `IN (...)` batch loading, or `LATERAL` joins / CTEs.
- **Sargable predicates**: Never wrap an indexed column in a function (`WHERE LOWER(email) = ...` or `WHERE DATE(created_at) = ...`) unless a matching expression index exists; rewrite date filters as half-open ranges (`created_at >= $1 AND created_at < $2`).
- **Keyset pagination over deep `OFFSET`**: `OFFSET 100000` scans and discards 100k rows; use `WHERE (created_at, id) < ($1, $2) ORDER BY created_at DESC, id DESC LIMIT 50`.
- **Prevent `SELECT *`**: Project only required columns to cut network I/O, avoid deserializing huge `TEXT`/`JSONB` blobs, and allow Index-Only Scans.

### 5. Transactions, Isolation & Deadlock Prevention
- **Deadlock elimination**: When locking multiple rows (`SELECT ... FOR UPDATE`), always acquire locks in a **strict deterministic order** (e.g., `ORDER BY id ASC`).
- **Queue/worker claiming**: Use `SELECT ... FOR UPDATE SKIP LOCKED` to distribute jobs cleanly without contention.
- **Upserts**: Prefer atomic `INSERT ... ON CONFLICT (...) DO UPDATE` over check-then-insert (`SELECT` then `INSERT` races under concurrency).
- **Connection pooling**: Size pools carefully (typically small per app instance, fronted by PgBouncer/pooler); never leak uncommitted transactions back to the pool.

## Anti-Patterns (Red Flags)
- Unbounded `SELECT` queries without `LIMIT` on user-growing tables.
- Running `CREATE INDEX` without `CONCURRENTLY` on live large tables.
- Holding a DB transaction open while calling an external API or waiting for user input.
- Mixing ORM lazy-loading inside templates/serialization loops (silent N+1 explosion).
- Adding `OFFSET` pagination or `COUNT(*)` over millions of rows on every page load.

## Definition of Done
- Migrations are reversible or have a documented rollback plan, set `lock_timeout`, and preserve compatibility with the currently running app version.
- Critical queries are verified via `EXPLAIN (ANALYZE, BUFFERS)` or integration tests against realistic row counts.
- Constraints, indexes, and concurrency edge cases (duplicate insert, concurrent update) are covered by tests.
