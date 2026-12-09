# ForgeBox

> ⚠️ **Work in progress.** Early development, no stable release, not ready for production.

**The open-source, self-hosted software factory. Every agent runs in its own
hardened container.**

![Factory editor — a manual input feeds Code, then Security and Review in parallel, joined by Q.A, which opens a pull request](specs/images/factory-editor.png)

ForgeBox works on your Git repositories in two modes:

- **Workbench**: you work with a coding agent (Claude Code, GitHub Copilot CLI)
  in its own terminal, inside a hardened Docker container per worker, with a
  live preview of the project.
- **Factory**: you draw production lines on a canvas: inputs (manual, GitHub,
  Linear, …), AI agents, scripts and routers, outputs (pull request, message,
  merge). Nothing runs a line yet.

A container shares the host kernel: install ForgeBox on a Linux VM you can
afford to lose.

## Quick Start

Requires Docker.

```bash
export FORGEBOX_FIRST_PASSWORD=$(openssl rand -base64 32)  # setup password
export FORGEBOX_DB_ENCRYPTION_KEY=$(openssl rand -hex 32)  # encrypts secrets in the DB, back it up
export ANTHROPIC_API_KEY=sk-...                            # optional, can be added later

make workbench-image
docker compose -f docker-compose.dev.yml up
```

Open http://localhost:3000, enter the setup password
(`echo $FORGEBOX_FIRST_PASSWORD`), then create the admin account. Outside local
development, serve the setup page over HTTPS only. Every variable is in
[`.env.example`](./.env.example).

## Development

```bash
make dev    # backend, dashboard and Postgres in Docker, synced with your edits
make test   # unit tests
make lint   # rustfmt + clippy
make help   # every target
```

## Layout

```
crates/   Rust workspace: the forgebox binary and one crate per domain
web/      dashboard (SvelteKit)
deploy/   Docker, Kubernetes, systemd, workbench image
specs/    specs and documentation
```

## Principles

- Every LLM-invoked tool runs in a hardened container, with no network unless a
  domain is allowlisted. Built for the workbench; the engine's tool calls still
  run on the host in `vm.mode: local` ([specs 10.0.0](specs/10.0.0-security-model.md)).
- The gateway is the only entry point.
- Deny by default; every grant is explicit.
- Providers, channels, tools and storage are plugins behind `crates/fb-sdk/`.

## Documentation

- [`specs/MANIFEST.md`](./specs/MANIFEST.md): positioning and principles.
- [`specs/`](./specs/): one chapter per domain.
- [`CONTRIBUTING.md`](./CONTRIBUTING.md), [`SECURITY.md`](./SECURITY.md),
  [`web/DESIGN_SYSTEM.md`](./web/DESIGN_SYSTEM.md).

## License

See [`LICENSE`](./LICENSE).
