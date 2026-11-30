---
name: ci-cd-devops
description: Build reliable CI/CD pipelines, Docker builds, automated quality gates, staged releases, and rollback-ready deployment workflows.
---

# CI/CD & DevOps

- Keep CI fast and deterministic: lock dependency versions, cache package registries and build artifacts, and fail fast on lint/typecheck/unit tests before slower integration jobs.
- Mirror local and CI commands exactly so failures reproduce locally in one command.
- Keep secrets strictly in CI secret stores or runtime env vars — never print them in logs or bake them into container layers.
- For containers: use minimal multi-stage builds, pin base image versions, run as a non-root user, and expose health checks.
- Every production rollout needs: a pre-flight checklist, backward-compatible migrations, observable health metrics, and a tested 1-step rollback path.
