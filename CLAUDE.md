# CLAUDE.md — ForgeBox

## Specs (MANDATORY)

Source of truth lives in `/specs/`. One feature domain per file, named `X.0.0-<name>.md`.
Inside a file: `## X.Y.0` for sub-capabilities, `### X.Y.Z` for individual rules.

Workflow (non-negotiable):
1. Read the relevant spec before changing anything.
2. Implement strictly to spec — do not invent behavior.
3. New / changed behavior → update the spec (or create a new chapter) **in the same commit** as the code.
4. Re-check the spec before declaring work done.

If `/specs/` is missing a relevant chapter, create it.

`specs/MANIFEST.md` holds the product positioning and principles. Read it before any strategic or product-scope decision; numbered chapters must not contradict it.

## Overview

Open-source AI automation platform in Rust. Runs AI-generated tasks inside Firecracker microVMs so non-technical users can trigger automation safely. Cargo workspace, plugin system for providers / tools / channels / storage.

## Layout

```
crates/                 Cargo workspace (fb-sdk, fb-config, fb-crypto, fb-auth, fb-storage,
                        fb-providers, fb-brain, fb-permissions, fb-plugins, fb-engine,
                        fb-events, fb-tasktoken, fb-sessions, fb-telemetry, fb-vm,
                        fb-gateway, fb-agent, forgebox)
pkg/proto/              language-neutral .proto contracts
web/                    admin dashboard (embedded in gateway binary)
rootfs/                 microVM rootfs Dockerfiles + scripts
deploy/                 Compose / K8s / systemd manifests
specs/ (all specs and documentation), scripts/
```

## Run / Build

Local dev (no Rust/Node needed):
```bash
docker compose -f docker-compose.dev.yml up
# backend :8420, dashboard :3000, postgres :5432
# requires ANTHROPIC_API_KEY / OPENAI_API_KEY in env
```

Make targets: `build`, `build-agent`, `dev`, `dev-setup`, `test`, `test-integration`, `lint`, `fmt`, `rootfs`, `docker`, `clean`.

## Testing

- Table-driven tests by default (`rstest`).
- Integration: behind the `integration` cargo feature (`tests/`).
- Mock via traits only (`mockall`).
- Unit tests live in `#[cfg(test)] mod tests` next to the code.

## Code style

- Formatter: `rustfmt`. Lint: `clippy -D warnings`. `unsafe_code` forbidden.
- Errors: `thiserror` in libraries, `anyhow` + `.context()` in binaries. No `unwrap`/`expect` outside tests. Never swallow an error.
- Logging: `tracing` with a JSON subscriber only. Pass explicitly, no global state beyond the subscriber.
- Async I/O functions are cancel-safe.
- No type-name stutter (`vm::Config`, not `vm::VmConfig`).
- Prefer `tokio::sync::mpsc` over `Mutex`; task ownership is recorded in the specs, not in the code.
- **No comments in source code.** No `//`, `///`, `//!`, `/* */` (Rust), no `//` or `/* */` or `<!-- -->` (web/ TS, Svelte, SCSS). Comments go stale and mislead. Names, types and tests carry the meaning; every *why*, constraint, workaround or decision goes in the relevant `specs/` chapter in the same commit. Only functional directives stay (shebangs, `#[...]` attributes, `@ts-expect-error`-style pragmas, tool pragmas). Config, Dockerfile, Makefile and shell scripts are out of scope for this rule.

## Frontend

Design system in `web/DESIGN_SYSTEM.md` — read it before creating or modifying components. Defines palette, typography, spacing, component patterns, layout, SCSS architecture. All frontend code must follow it.

## Plugin interfaces (`crates/fb-sdk/`)

Stable surface — changes require an RFC + deprecation cycle.

- `ProviderPlugin` — `Complete`, `Stream`, `ListModels`, `Capabilities`.
- `ChannelPlugin` — `Listen`, `Send`, `Capabilities`.
- `ToolPlugin` — `Definition`, `Execute`, `Validate`.
- `StoragePlugin` — `Put`, `Get`, `List`, `Delete`, `Capabilities`.

All plugins implement `name()` and `init(config)`. Registered in `crates/fb-plugins/src/registry.rs`.

## Project skills

Local skills in `.claude/skills/`. Invoke via the `Skill` tool before acting on the trigger.

- **`create-pr-with-review`** — triggers on "create a PR" / "open a PR". Runs lint+build+test locally; opens the PR only if all pass; then dispatches a review subagent for Critical/High/Medium findings across security, code quality, architecture, and spec compliance.
- **`babysit`** — triggers on "merge this PR" / "get this merged" / "babysit this PR". Resolves conflicts (via `fix-merge-conflicts`), fixes failing CI (via `fix-ci`), handles straightforward review comments, then merges only after explicit confirmation.
- **`fix-ci`** — triggers on "fix the CI" / "CI is red". Finds failing PR checks, reads the logs, applies focused fixes until green.
- **`fix-merge-conflicts`** — triggers on "fix the conflicts" or a conflicting branch / PR. Resolves conflicts, validates build and tests, stages without pushing.
- **`make-pr-easy-to-review`** — triggers on "tidy this PR" / "clean up commits" / "make this easy to review". Cleans history and PR description without changing behavior.

New skills → `.claude/skills/<name>/SKILL.md` + one line here.

## Architecture (non-negotiable)

1. **VM isolation is mandatory.** All LLM-invoked tools run inside a Firecracker microVM. No host execution, no exceptions.
2. **Gateway is the only ingress.** API, WebSocket, dashboard — all through the gateway binary.
3. **No VM internet by default.** Tasks must explicitly allowlist domains.
4. **Least privilege.** Permission model is additive: deny by default, explicit grants only.
5. **Structured logging only** (`tracing` JSON) — required for audit + observability.
6. **`crates/fb-sdk/` is stable.** Changes need an RFC + deprecation cycle.
