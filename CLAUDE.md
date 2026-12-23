# CLAUDE.md — ForgeBox

## Method (MANDATORY): DDD, SDD, TDD

Every change of behaviour goes through three disciplines, in this order. Each feeds the next. Every skill and command that writes, fixes or reviews code applies them.

1. **DDD — Domain-Driven Design.** Name the domain first: its terms, its owner, its rules (see Domain).
2. **SDD — Spec-Driven Development.** Write those rules in `specs/`, in the domain's words, before the code (see Specs).
3. **TDD — Test-Driven Development.** Turn each rule into a failing test, then write the code that makes it pass (see Testing).

Work is done when every spec rule points at the code that implements it and the test that proves it.

## Domain — DDD (MANDATORY)

- **One language.** The terms of `specs/` are the names of types, tables, routes and UI labels. One word per concept, one concept per word; no synonym. A new term enters the spec first. A divergence that already exists is recorded in the spec, not spread.
- **One owner.** A crate is a bounded context. A concept is defined in one crate; the others reach it through a trait. `crates/fb-sdk/` holds plugin contracts only.
- **Rules live in the domain.** Validations, invariants and state transitions are types and pure functions in the owning crate: an enum for a closed set, a parsing constructor for a constrained value, so that an invalid state cannot be built. Handlers, queries and components hold no rule; they call.
- **Actions, not CRUD.** A change of state is named after what happens in the domain (`take`, `send`, `reject`). Whatever must be all-or-nothing is one store operation.
- **No I/O in domain logic.** PostgreSQL, HTTP and outside services sit behind traits.
- **Dashboard.** Same language. Domain logic lives in plain `.ts` modules under `web/src/lib/`, not in components.

## Specs — SDD (MANDATORY)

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

Open-source AI automation platform in Rust. Runs AI-generated tasks in hardened Docker containers so non-technical users can trigger automation safely. Cargo workspace, plugin system for providers / tools / channels / storage.

## Layout

```
crates/                 Cargo workspace (fb-sdk, fb-config, fb-crypto, fb-auth, fb-storage,
                        fb-providers, fb-permissions, fb-plugins, fb-engine,
                        fb-events, fb-tasktoken, fb-telemetry, fb-vm,
                        fb-workbench, fb-github, fb-gateway, fb-agent,
                        forgebox)
pkg/proto/              language-neutral .proto contracts
web/                    admin dashboard (embedded in gateway binary)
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

Other targets: `make help`.

## Testing — TDD (MANDATORY)

Unit and integration tests are part of the work, not a follow-up. Red, green, refactor: write the test, watch it fail for the right reason, write the minimum code to pass, then clean up with the tests green.

- Every new or changed behaviour ships with a unit test in the same commit. A bug fix starts with a test that fails without it.
- It also ships with an integration test when it touches SQL or a migration, a store, an HTTP or WebSocket route, a client for an outside service, or the wiring between crates. A mock does not stand in for PostgreSQL.
- Run the tests before declaring work done: `make lint`, `make test`, `make test-integration`, and in `web/`: `npm run typecheck`, `npm test`. Report the commands and their real results. Work whose tests were not run is not done; say so when a suite could not run.
- Never delete, skip, `#[ignore]` or loosen a test to get a pass.
- `make test-integration` needs `FORGEBOX_TEST_DATABASE_URL` pointing at a throwaway PostgreSQL with pgvector, never the development database.
- Table-driven tests by default (`rstest`; Vitest `it.each` in `web/`).
- Dashboard logic lives in plain `.ts` modules under `web/src/lib/`, each with a `*.test.ts` next to it.
- Integration: behind the `integration` cargo feature (`tests/`).
- Mock via traits only (`mockall`).
- Unit tests live in `#[cfg(test)] mod tests` next to the code.

## Code style

- Formatter: `rustfmt`. Lint: `clippy -D warnings`. `unsafe_code` forbidden.
- Errors: `thiserror` in libraries, `anyhow` + `.context()` in binaries. No `unwrap`/`expect` outside tests. Never swallow an error.
- Async I/O functions are cancel-safe.
- No type-name stutter (`vm::Config`, not `vm::VmConfig`).
- Prefer `tokio::sync::mpsc` over `Mutex`; task ownership is recorded in the specs, not in the code.
- **No comments in source code.** No `//`, `///`, `//!`, `/* */` (Rust), no `//` or `/* */` or `<!-- -->` (web/ TS, Svelte, SCSS). Comments go stale and mislead. Names, types and tests carry the meaning; every *why*, constraint, workaround or decision goes in the relevant `specs/` chapter in the same commit. Only functional directives stay (shebangs, `#[...]` attributes, `@ts-expect-error`-style pragmas, tool pragmas). Config, Dockerfile, Makefile and shell scripts are out of scope.

## Frontend

Design system in `web/DESIGN_SYSTEM.md` — read it before creating or modifying components. Defines palette, typography, spacing, component patterns, layout, SCSS architecture. All frontend code must follow it. The design rules are in `specs/21.0.0-design.md` (tooltips on buttons among them): read it for every design task. **Every turn that touches `web/` (a new screen, a tweak, a layout, a colour, an icon, a copy change, a follow-up to an earlier UI change) starts by invoking `minimal-ui`, then `ux-initiative`, with the `Skill` tool, and by reading `web/DESIGN_SYSTEM.md`.** Having invoked them earlier in the session does not count: invoke them again on each such turn. Then the work is complete, every state is covered (default, hover, focus, disabled, loading, error, empty, narrow width), colour never carries meaning alone, and the screen is looked at in the browser before it is called done. A change to `web/` made without these steps is not done.

## Plugin interfaces (`crates/fb-sdk/`)

- `ProviderPlugin` — `Complete`, `Stream`, `ListModels`, `Capabilities`.
- `ChannelPlugin` — `Listen`, `Send`, `Capabilities`.
- `ToolPlugin` — `Definition`, `Execute`, `Validate`.
- `StoragePlugin` — `Put`, `Get`, `List`, `Delete`, `Capabilities`.

All plugins implement `name()` and `init(config)`. Registered in `crates/fb-plugins/src/registry.rs`.

## Project skills

Local skills in `.claude/skills/`; each one's frontmatter holds its trigger. Invoke via the `Skill` tool before acting on the trigger: `create-pr-with-review`, `babysit`, `fix-ci`, `fix-merge-conflicts`, `make-pr-easy-to-review`, `deslop`, `no-comments`, `minimal-ui`, `ux-initiative`.

Commands in `.claude/commands/`: `develop` (build a feature: domain, then spec, then tests, then code) and `review` (review the working tree against the three disciplines; it runs the tests, and a gap in the domain, the spec or the tests is critical).

New skills go in `.claude/skills/<name>/SKILL.md` and in the list above.

## Architecture (non-negotiable)

1. **Container isolation is mandatory.** All LLM-invoked tools run inside a hardened Docker container: non-root user, capabilities dropped, `no-new-privileges`, closed network with an allowlist, no access to the host's Docker socket. A container shares the host kernel and is not a virtual machine: the Linux VM on which ForgeBox is installed is the outer boundary. Built for workbench sessions; the engine's tool calls still run on the host in `vm.mode: local`, a recorded gap (specs 10.0.0, 19.0.0). Never claim an isolation that is not built.
2. **Gateway is the only ingress.** API, WebSocket, dashboard — all through the gateway binary.
3. **No sandbox internet by default.** Tasks must explicitly allowlist domains.
4. **Least privilege.** Permission model is additive: deny by default, explicit grants only.
5. **Structured logging only** — `tracing` with a JSON subscriber, passed explicitly, no global state beyond the subscriber. Required for audit + observability.
6. **`crates/fb-sdk/` is stable.** Changes need an RFC + deprecation cycle.
