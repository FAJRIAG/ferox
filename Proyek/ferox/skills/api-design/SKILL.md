---
name: api-design
description: Design resilient REST, GraphQL, RPC, and library interfaces with backward compatibility, idempotency, cursor pagination, explicit error contracts, and strict validation.
---

# API & Interface Design (Expert Playbook)

## When to Activate
Use when designing, modifying, versioning, or reviewing HTTP REST endpoints, GraphQL schemas, gRPC/tRPC services, webhook payloads, CLI flags, or public module/SDK boundaries.

## Non-Negotiable Principles
1. **Contracts outlive implementations**: Design around consumer mental models and domain nouns/actions, never mirror internal database tables or ORM structs directly.
2. **Backward compatibility by default**: Additive changes are safe; renaming fields, changing types, narrowing enums, or tightening validation on existing fields is a breaking change.
3. **Validate at the boundary, trust inside**: Parse untrusted payloads into typed domain values at ingress; reject malformed input with deterministic, machine-readable errors before touching state.
4. **Make retries safe**: Every state-mutating network operation that can time out must define idempotency semantics.
5. **Explicit over implicit**: Never return unbounded lists, ambiguous `null` vs omitted semantics, or untyped `200 OK { "error": ... }` envelopes.

## Step-by-Step Protocol

### 1. Define the Contract First
Before writing handler or repository code, specify:
- **Resource & operation semantics**: HTTP method (`GET` safe/idempotent, `PUT`/`DELETE` idempotent, `POST` non-idempotent unless keyed, `PATCH` partial merge/JSON Patch).
- **Request schema**: Path params, query filters, headers (`Authorization`, `Idempotency-Key`, `If-Match`/`ETag`), body fields, min/max bounds, and strict unknown-field behavior.
- **Response schema**: Stable top-level JSON object (never bare top-level arrays — wrap in `{ "data": [...], "page": { ... } }` so metadata can be added without breaking clients).
- **Error contract**: Use RFC 9457 Problem Details or a single consistent envelope across the entire service:
  ```json
  {
    "error": {
      "code": "RESOURCE_CONFLICT",
      "message": "Human-readable explanation",
      "details": [{ "field": "email", "reason": "already_registered" }],
      "request_id": "req_01J..."
    }
  }
  ```

### 2. Enforce HTTP & Status Code Precision
| Outcome | Status | Notes |
|---|---|---|
| Synchronous create | `201 Created` | Include `Location` header + created representation |
| Async accepted job | `202 Accepted` | Return job ID + status polling URL |
| Empty success (delete) | `204 No Content` | Empty body, no `Content-Type` mismatch |
| Malformed syntax / JSON | `400 Bad Request` | Distinguish from domain validation if helpful |
| Missing/invalid credentials | `401 Unauthorized` | Include `WWW-Authenticate`; never leak account existence |
| Authenticated, forbidden | `403 Forbidden` | Or `404` when hiding resource existence (prevent IDOR enumeration) |
| Semantic validation failure | `422 Unprocessable Content` | Return structured per-field errors |
| Optimistic lock / duplicate | `409 Conflict` | Include conflicting field or current version/ETag |
| Quota / burst exceeded | `429 Too Many Requests` | Always include `Retry-After` and `X-RateLimit-*` headers |
| Upstream timeout / failure | `502` / `503` / `504` | Never mask upstream faults as `400` or `500` without classification |

### 3. Pagination, Filtering & Ordering
- **Default to keyset (cursor) pagination** for large or mutating datasets (`?limit=50&cursor=<opaque_token>`); enforce a hard `max_limit` (e.g., 100–200).
- Cursors must be opaque (base64url-encoded `(sort_key, tie_breaker_id)`) so clients never couple to internal columns.
- Always apply a deterministic tie-breaker (`ORDER BY created_at DESC, id DESC`) to prevent skipped or duplicated rows under concurrent writes.
- Only use offset pagination for small, bounded admin tables where total-page jumping is explicitly required.

### 4. Idempotency & Concurrency Control
- Accept `Idempotency-Key` (UUID/ULID) on `POST` mutations (payments, orders, job triggers).
- Persist `(actor_id, idempotency_key, request_hash, status, response_body)` atomically with the side effect; return `409` or `422` if the same key is reused with a different request payload.
- Protect read-modify-write endpoints against lost updates using `ETag` / `If-Match` or integer `version` fields (`412 Precondition Failed` / `409 Conflict` on mismatch).

### 5. Versioning & Evolution Strategy
- Prefer **additive evolution** (new optional fields, new endpoints, tolerant readers) over frequent major versions.
- When breaking changes are unavoidable: version explicitly (`/v1/`, `/v2/` or dated header `API-Version: 2026-01-01`), emit `Deprecation` and `Sunset` HTTP headers, and log legacy-version usage before removal.
- For webhooks: sign payloads with HMAC-SHA256 + timestamp header (reject replay > 5 min), include an immutable `event_id` for consumer deduplication, and deliver thin or versioned payloads.

### 6. Internal Module & SDK Boundaries
- Keep public surface area minimal: export only types and functions callers genuinely need; hide internal helpers and concrete adapters.
- Accept narrow interfaces/traits as inputs and return concrete, well-documented domain types.
- Use typed enums / discriminated unions instead of boolean flag soup (`fn fetch(x, true, false, true)` is a design smell).
- Keep error types actionable: callers must be able to match retryable vs terminal vs caller-bug errors without parsing error strings.

## Anti-Patterns (Red Flags)
- Exposing auto-increment DB IDs when enumeration leaks business volume or enables IDOR (prefer UUIDv7/ULID or opaque prefixed IDs like `ord_01J...`).
- Returning raw ORM entities that silently leak sensitive columns (`password_hash`, `internal_notes`, `reset_token`) when a migration adds a column.
- Mixing RPC verbs in REST paths (`/api/getAllUsersPost`) inconsistently with RESTful conventions in the same codebase.
- Changing field types from string to array or `null` to omitted in-place without versioning.
- Accepting unbounded arrays, unbounded strings, or unbounded `page_size` from untrusted callers.

## Definition of Done
- Contract (OpenAPI / GraphQL SDL / proto / typed Rust or TS interfaces) matches the implementation 1:1.
- Happy path, validation error (`400`/`422`), authz failure (`401`/`403`/`404`), conflict (`409`), and pagination edge cases (empty, single page, final page) are verified by automated tests.
- Existing consumers remain unbroken or breaking changes are explicitly versioned and documented.
