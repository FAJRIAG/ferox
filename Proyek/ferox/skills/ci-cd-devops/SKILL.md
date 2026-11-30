---
name: ci-cd-devops
description: Build fast, reproducible CI/CD pipelines, hardened Docker builds, supply-chain pinning, zero-downtime deployment workflows, and automated rollback gates.
---

# CI/CD, Containers & DevOps (Expert Playbook)

## When to Activate
Use when authoring or debugging GitHub Actions / GitLab CI workflows, Dockerfiles, Compose/Kubernetes manifests, release pipelines, artifact signing, caching, or deployment rollouts.

## Non-Negotiable Principles
1. **Local & CI Parity**: Every CI quality gate must be runnable locally with a single documented command; never hide critical build logic only inside YAML inline scripts.
2. **Fail Fast, Fail Loud**: Order checks from fastest to slowest (format/lint → typecheck → unit tests → integration/E2E → build/package) so broken PRs fail in seconds, not 20 minutes.
3. **Immutable & Reproducible Artifacts**: Build once, verify the exact built artifact, and promote the same immutable digest (SHA256) across staging → production. Never rebuild per environment.
4. **Least Privilege & Supply-Chain Hygiene**: Pin third-party actions/images by full commit SHA or digest, scope `permissions:` to minimum required, and never print or leak secrets into logs.
5. **Every Deploy Has a Verified Rollback**: Never ship a release or infrastructure change without a concrete, tested rollback path.

## Step-by-Step Protocol

### 1. Pipeline Architecture (GitHub Actions / CI)
- Set explicit top-level `permissions: { contents: read }` and elevate only on the specific job that needs write access (e.g., release upload).
- Add `concurrency: { group: ${{ github.workflow }}-${{ github.ref }}, cancel-in-progress: true }` on PR branches (never cancel in-progress production deploy jobs!).
- Always set explicit `timeout-minutes` on every job to prevent hung runners from burning quota.
- Use lockfiles strictly (`npm ci`, `cargo test --locked`, `pip install --require-hashes`, `uv sync --frozen`).
- Cache dependency registries and incremental build artifacts keyed on OS + toolchain version + lockfile hash.

### 2. Quality Gate Ordering
1. **Static checks**: formatter (`rustfmt --check`, `prettier --check`), strict linter (`clippy -D warnings`, `eslint`), static type check.
2. **Security & supply chain**: secret scan, dependency vulnerability audit (`cargo audit`, `npm audit --audit-level=high`), license check if required.
3. **Tests**: unit tests → integration/contract tests → smoke/PTY/E2E tests.
4. **Artifact build**: release binary / container image built with version metadata (`git rev-parse --short HEAD`, build timestamp).

### 3. Container & Dockerfile Hardening
- **Multi-stage builds**: Compile in a full builder stage; copy only the compiled binary/runtime assets into a minimal final image (`distroless`, `alpine`, or `debian-slim`).
- **Non-root execution**: Create and switch to an unprivileged `USER` (fixed UID/GID); drop Linux capabilities and mount root filesystem read-only where supported.
- **Layer caching**: Copy manifest & lockfiles first, install/fetch dependencies, THEN copy source code so code edits never invalidate dependency cache layers.
- **Always include `.dockerignore`**: Exclude `.git`, `node_modules`, `target`, `.env*`, test fixtures, and editor artifacts.
- **Graceful shutdown**: Use exec-form `ENTRYPOINT ["app"]` (never shell-form `CMD app`) so PID 1 receives `SIGTERM` cleanly and drains in-flight requests.
- **Health probes**: Distinguish liveness (process deadlocked?) from readiness (can accept traffic / dependencies healthy?).

### 4. Zero-Downtime Deployment & Rollout Safety
- **Database changes first**: Follow Expand → Migrate → Contract so old and new application binaries run safely side-by-side during rolling/canary deploys.
- **Staged rollout**: Deploy to staging/canary (e.g., 5% → 25% → 100%) and verify error rate, p95/p99 latency, and saturation metrics before advancing.
- **Environment separation**: Never share production secrets, databases, or buckets with CI/staging. Use OIDC federation (AWS/GCP/Cloudflare) over long-lived static cloud keys.

### 5. Debugging Failing Pipelines
- Read the exact failing step log and exit code first — never blindly re-run flaky CI hoping it turns green.
- Reproduce in the same container/toolchain version locally (`act`, `docker run`, or matching toolchain).
- Fix root causes of flakiness (unpinned transitive deps, missing `wait-for` healthchecks, shared mutable temp dirs, timezone/locale assumptions).

## Anti-Patterns (Red Flags)
- `uses: third-party/action@main` or `FROM node:latest` (unpinned mutable tags break reproducibility and invite supply-chain compromise).
- Interpolating untrusted PR titles, branch names, or issue bodies directly into `run: echo "${{ github.event.pull_request.title }}"` (shell injection in CI — pass via `env:` instead).
- `continue-on-error: true` or `|| true` silencing real test/lint failures.
- Baking `.env` files, SSH keys, or tokens into Docker build layers (`ARG SECRET` persists in image history — use BuildKit `--mount=type=secret`).
- Pipelines without `timeout-minutes` or release jobs that mutate tags in place.

## Definition of Done
- Workflow YAML / Dockerfile passes syntax and linter validation (`actionlint` / `hadolint` when available) and runs cleanly end-to-end.
- All secrets use secret stores or OIDC; zero credentials exist in VCS, Docker layers, or build logs.
- Rollback command/procedure is verified and documented.
