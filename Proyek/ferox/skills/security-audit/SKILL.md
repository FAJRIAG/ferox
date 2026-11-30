---
name: security-audit
description: Perform defensive security audits and code hardening using CWE source-to-sink taint tracing for injection, authN/authZ/IDOR, SSRF, path traversal, XSS/CSRF, crypto, and secrets.
---

# Security Audit & Hardening (Expert Playbook)

## When to Activate
Use when auditing repository code for vulnerabilities, implementing authentication/authorization, handling untrusted user/network/webhook input, spawning subprocesses, accessing files/URLs, or managing secrets and sandboxes.

## Non-Negotiable Security Principles
1. **Trace Sources to Sinks**: Every real vulnerability connects an **untrusted source** (HTTP params/headers/body, CLI args, filenames, git repos, webhook payloads, LLM tool outputs, env vars) to a **dangerous sink** (SQL, shell exec, filesystem write/read, HTML/DOM, outbound HTTP, deserializer, eval) without proper validation/encoding.
2. **Fail Closed Always**: If auth, permission check, signature verification, sandbox check, or allowlist lookup fails or errors, **DENY** by default.
3. **Defense in Depth**: Never rely on a single check (e.g., frontend validation or regex blocklist); enforce canonical parsing, allowlists, least privilege, and OS/process boundaries.
4. **Never Hardcode or Leak Secrets**: Zero API keys, tokens, passwords, private endpoints, or PII in source, git history, error responses, crash dumps, or child-process environments.
5. **Evidence-Backed Reporting**: Every audit finding must cite exact `file:line`, CWE ID, concrete exploit precondition/path, impact, and minimal remediated code.

## High-Priority Vulnerability Playbook (CWE Checklist)

### 1. Injection (SQL, Command, Template, Prompt)
- **SQLi (`CWE-89`)**: Strictly parameterized queries/bind parameters. For dynamic column names or sort directions, map against a compile-time `match` / allowlist — never interpolate strings.
- **Command Injection (`CWE-78`)**: Never build shell command strings (`sh -c`, `bash -c`, `eval`, `system`) with untrusted input. Pass `argv` arrays directly (`Command::new("git").args([...])`), and pass `--` before user-supplied paths/args so values starting with `-` cannot be parsed as flags (Argument Injection `CWE-88`, e.g., `git clone --upload-pack=...`).
- **SSTI / Code Eval (`CWE-94`)**: Never pass user input into template compilers, `eval`, `new Function`, or unsafe deserializers (`pickle`, `yaml.load` without SafeLoader).

### 2. Path Traversal & Arbitrary File Access (`CWE-22`, `CWE-59`)
- Validate path components strictly: reject `..`, `.`, null bytes, leading `/`, Windows drive prefixes, and backslashes in identifiers/names.
- Canonicalize the resolved path (`fs::canonicalize` / `path.resolve` + `realpath`) and assert `.starts_with(canonical_root)` BEFORE reading/writing/deleting.
- Watch for **symlink escapes** when cloning repos, extracting tar/zip archives (Zip Slip), or installing skills/packages — reject symlinks pointing outside the target root.

### 3. SSRF & Outbound Request Safety (`CWE-918`)
- Restrict schemes strictly to `http` and `https` (block `file://`, `gopher://`, `ftp://`, `data:`).
- Resolve DNS and block non-public IP ranges: loopback (`127.0.0.0/8`, `::1`), RFC1918 (`10/8`, `172.16/12`, `192.168/16`), link-local / cloud metadata (`169.254.0.0/16`, `fe80::/10`), CGNAT (`100.64/10`), IPv6 ULA (`fc00::/7`), and IPv4-mapped IPv6 (`::ffff:127.0.0.1`).
- Re-validate on **every HTTP redirect hop** (or disable auto-redirects and validate manually) and guard against DNS rebinding.
- Enforce response size caps and connect/read timeouts.

### 4. Authentication, Sessions & Broken Access Control (`CWE-287`, `CWE-639`, `CWE-862`)
- **IDOR / BOLA (`CWE-639`)**: Every endpoint accessing `/items/:id` MUST scope the query/check to the authenticated principal/tenant (`WHERE id = $1 AND owner_id = $2`), not just verify "user is logged in".
- **JWT / Tokens**: Enforce explicit algorithm allowlist (reject `alg: none` and HS256/RS256 confusion), validate `exp`, `iss`, `aud`, and use constant-time comparison (`subtle` / `crypto.timingSafeEqual`) for HMACs, API keys, and CSRF tokens.
- **Passwords**: Use Argon2id (preferred), scrypt, or bcrypt — never MD5, SHA-1, or unsalted SHA-256.
- **Session cookies**: Set `HttpOnly`, `Secure`, `SameSite=Lax` (or `Strict`), short TTL, and rotate session ID on privilege elevation/login.

### 5. Web Security (`CWE-79`, `CWE-352`, `CWE-942`)
- **XSS**: Rely on framework auto-escaping; forbid `dangerouslySetInnerHTML`/`innerHTML` unless sanitized with a battle-tested HTML sanitizer; validate user URLs (`href`/`src`) to reject `javascript:` / `data:text/html`.
- **CORS**: Never reflect arbitrary `Origin` headers alongside `Access-Control-Allow-Credentials: true`.
- **CSRF**: Enforce `SameSite` cookies + CSRF token (or custom header) on state-changing browser endpoints.

### 6. Secrets, Permissions & Supply Chain (`CWE-798`, `CWE-732`)
- Store local credentials with `0600` file permissions (atomic write, never world-readable).
- Scrub sensitive env vars (`*_API_KEY`, `*_SECRET`, `*_TOKEN`, `AWS_*`) before spawning untrusted tools or subprocesses.
- Never log `Authorization` headers, cookies, API keys, or full raw user payloads containing PII.

## Audit Output Format
For each confirmed vulnerability:
- **Severity & CWE**: `[CRITICAL/HIGH/MEDIUM/LOW] CWE-XXX — Title`
- **Location**: `path/to/file:line`
- **Source → Sink Trace**: Untrusted input → missing guard → dangerous sink.
- **Exploit Precondition & Impact**: What an attacker needs and what they gain.
- **Minimal Fix**: Exact concrete patch + regression security test to add.
