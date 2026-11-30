---
name: observability-sre
description: Instrument production systems with structured logs, OpenTelemetry traces, RED/USE metrics, SLO burn alerts, and lead calm, evidence-driven incident triage and postmortems.
---

# Observability & Site Reliability Engineering (Expert Playbook)

## When to Activate
Use when adding logging, metrics, distributed tracing, health checks, or alerts to a service — or when triaging a live/recent production incident, diagnosing blind spots, or writing a blameless postmortem.

## Non-Negotiable Principles
1. **Answer "Why Is It Slow/Failing?" in < 2 Minutes**: Instrumentation exists to narrow unknowns fast under pressure, not to dump unstructured `println!` noise into disks.
2. **Structured, Correlated, Redacted Logs**: Every log entry must be structured (key-value/JSON), carry correlation IDs (`request_id`, `trace_id`, `session_id`, `job_id`), and NEVER emit secrets, tokens, passwords, or raw PII.
3. **Control Metric Cardinality**: Never put unbounded values (`user_id`, `request_id`, raw URL path with UUIDs, email, stack trace) in metric labels/tags — high-cardinality labels explode time-series DBs and crash monitoring.
4. **Alert on User-Facing Symptoms, Not Noisy Internals**: Page humans only on actionable SLO burn or imminent outage (error rate, latency SLO, saturation hitting cliff), never on transient CPU blips.
5. **Mitigate First, Root-Cause Second During Incidents**: Restore service (rollback, feature-flag off, fail over, shed load) before spending 40 minutes dissecting a subtle bug while users are down.

## The Three Pillars Done Right

### 1. Metrics (RED + USE)
- **For every request-driven service (RED)**:
  - **Rate**: requests/sec grouped by `service`, `route_template` (e.g., `/v1/orders/:id`), `method`.
  - **Errors**: error count grouped by `status_class` (`4xx`/`5xx`) and `error_kind` (bounded enum).
  - **Duration**: histogram with explicit SLO-aligned buckets (`p50`, `p95`, `p99` — NEVER averages alone!).
- **For every resource/dependency (USE)**:
  - **Utilization**: DB connection pool active/max, CPU, memory RSS, worker queue occupancy.
  - **Saturation**: queued tasks waiting, pool wait duration, thread/FD exhaustion, rate-limit drops.
  - **Errors**: upstream timeouts, retry counts, circuit-breaker open transitions.

### 2. Structured Logging Levels
| Level | Exact Meaning |
|---|---|
| `ERROR` | Actionable failure: request failed unexpectedly, invariant broken, job exhausted retries (requires attention) |
| `WARN` | Degraded or recoverable anomaly: retry triggered, fallback used, approaching quota/context limit, deprecated path hit |
| `INFO` | Key lifecycle milestones: startup/shutdown, config summary (sanitized), migration complete, completed request/turn summary |
| `DEBUG` / `TRACE` | Detailed diagnostic state disabled by default in production, toggled dynamically per module (`RUST_LOG`) |

Log **wide events** (one rich structured summary event per request/turn with status, duration_ms, retries, model/db timing, error code) rather than 25 scattered `"entering function X"` lines.

### 3. Distributed Tracing (OpenTelemetry)
- Propagate `traceparent` / W3C Trace Context across HTTP, gRPC, queues, and background jobs.
- Create spans at real architectural boundaries (ingress handler, DB query, external HTTP/LLM call, tool execution) with low-overhead attributes (`db.system`, `http.status_code`, `retry.attempt`) and `record_error` on failure.

## Live Incident Triage Protocol
1. **Assess Blast Radius & Severity**: What percentage of users/requests are impacted? Since what exact timestamp?
2. **Check What Changed**: Recent deploys, config/flag flips, dependency outages, traffic spikes, certificate/secret expirations, DB migrations.
3. **Mitigate Immediately**: Roll back the suspect deploy, disable the feature flag, scale capacity, or shed non-critical load. Verify metrics recover.
4. **Preserve Evidence**: Capture logs, trace IDs, metric snapshots, and heap/CPU profiles BEFORE restarting/destroying sick instances.
5. **Blameless Postmortem**:
   - Timeline (UTC timestamps: detection → triage → mitigation → full recovery)
   - Root cause & contributing factors (systemic weaknesses, not "human error")
   - What worked well / what slowed detection or recovery
   - Concrete action items with owners (prevent recurrence, speed detection, automate mitigation)

## Anti-Patterns (Red Flags)
- Logging full HTTP headers (`Authorization: Bearer ...`), raw request bodies with secrets, or stack traces on expected `404`/`422` user errors.
- Using `user_id` or raw URL paths as Prometheus/OTel metric labels.
- Catching an error, logging `"something went wrong"` without the underlying error/cause/context, and continuing silently.
- Health check `/healthz` that queries 5 external third-party APIs (causes cascading restarts when one dependency blips — separate `/livez` from `/readyz`).

## Definition of Done
- Critical paths emit structured, secret-free logs with correlation IDs, bounded-cardinality metrics, and failure classification.
- Health/readiness checks distinguish liveness from dependency readiness.
- Errors include enough context to diagnose the failing layer without redeploying debug prints.
