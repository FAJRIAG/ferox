---
name: api-design
description: Design stable, predictable REST, GraphQL, RPC, or library interfaces with clear type contracts, error semantics, pagination, idempotency, and backward compatibility.
---

# API & Interface Design

- Define explicit request/response schemas and error shapes before implementing handlers; never leak internal database models directly as public API payloads.
- Use consistent HTTP semantics: proper status codes (`200/201/204`, `400/401/403/404/409/422/429`, `5xx`), structured machine-readable error codes, and clear human-readable messages.
- Make mutating endpoints safe under retries (idempotency keys for `POST`, natural idempotency for `PUT`/`DELETE`) and paginate every unbounded list (`cursor` or `limit`/`offset` with a hard max).
- Preserve backward compatibility: add optional fields rather than renaming or changing types in place; deprecate before removing.
- Keep module/package public surfaces minimal — export only what callers genuinely need.
