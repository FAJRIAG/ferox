---
name: security-audit
description: Defensive security auditing and hardening for source code, APIs, auth flows, user input handling, SSRF, injection paths, secrets management, and least privilege.
---

# Security Audit & Hardening

- Trace untrusted input from every source (HTTP params/headers/body, CLI args, file paths, env, webhooks) to dangerous sinks (SQL, shell exec, filesystem paths, HTML/DOM, URL fetchers, deserializers).
- Enforce strict defenses by class:
  - **Injection**: parameterized SQL, argument arrays instead of shell interpolation, context-aware output escaping.
  - **Path traversal**: canonicalize paths and verify containment within the allowed root; reject `..` and unsafe IDs.
  - **SSRF**: allow only `http`/`https`, block loopback/RFC1918/link-local/IPv6 ULA (`::1`, `169.254.169.254`, `10/8`, `172.16/12`, `192.168/16`, `fc00::/7`) including across HTTP redirects.
  - **Auth & Access Control**: verify authentication AND object-level authorization on every privileged action; fail closed.
  - **Secrets**: never hardcode keys, sanitize secret env vars before spawning child processes, restrict credential files to `0600`.
- Report concrete vulnerabilities with exact `file:line`, CWE category, exploit precondition, and minimal patch.
