# ForgeBox

> ⚠️ **Work in progress.** ForgeBox is under active early development. Interfaces,
> commands, and deployment layout may change without notice, and there is no
> stable release yet. Not ready for production use.

Open-source AI automation platform. Runs AI-generated tasks in hardened
Docker containers so non-technical users in organizations can safely trigger AI
automation. A container shares the host kernel and is not a virtual machine:
install ForgeBox on a Linux VM that can be lost without harm.

![Automation editor — canvas with triggers, AI step, tool, and switch nodes](specs/images/automation-editor.png)

## Why ForgeBox

- **Safe by default**, every LLM-invoked tool is to run inside a hardened Docker
  container (non-root, no capabilities, no Docker socket). Workbench sessions do
  today; the engine's tool calls still run on the host in development mode, a
  recorded gap (specs/10.0.0-security-model.md).
- **No network unless granted**, containers have no internet access unless the task
  definition explicitly allowlists specific domains.
- **Pluggable** providers (OpenAI, Anthropic, ...), channels (Slack, webhook,
  email), tools, and storage backends are all plugins behind stable SDK interfaces.
- **Single entry point**, API, WebSocket, and admin dashboard all route through
  one gateway binary.

## Quick Start

Requires Docker. Everything else (Rust, Node, Postgres) runs in containers.

```bash
# Set provider API keys (or skip and add them later from the dashboard)
export ANTHROPIC_API_KEY=sk-...
export OPENAI_API_KEY=sk-...

# Setup password: asked once by the dashboard to create the first admin account.
# In production, always generate it randomly and remove it once setup is done.
export FORGEBOX_FIRST_PASSWORD=$(openssl rand -base64 32)

# Encryption key for provider credentials added at runtime via the dashboard.
# Required. Treat as a separate secret from the DB — backups need both.
export FORGEBOX_DB_ENCRYPTION_KEY=$(openssl rand -hex 32)

# Start the stack
docker compose -f docker-compose.dev.yml up
```

Services:

| Service   | Port | Description                                         |
| --------- | ---- | --------------------------------------------------- |
| backend   | 8420 | Rust API server (gateway)                             |
| backend   | 8421 | gRPC listener                                       |
| dashboard | 3000 | Vite dev server (web UI)                            |
| postgres  | 5432 | Required — single store for everything (+ pgvector) |

Open http://localhost:3000. The first-time setup page asks for `FORGEBOX_FIRST_PASSWORD` (`echo $FORGEBOX_FIRST_PASSWORD`), then lets you create the admin account. After 5 wrong attempts setup is locked for 15 minutes.

## Build Commands

```bash
make build            # Compile all binaries to ./bin/
make build-agent      # Build the sandbox agent (statically linked)
make dev              # Backend (watch) + dashboard (npm run dev) + Postgres in Docker
make test             # Unit tests
make test-integration # Integration tests (requires PostgreSQL)
make lint             # rustfmt + clippy
make workbench-image  # Build the workbench container image
```

## Repository Layout

```
cmd/                  # Binary entry points (gateway, scheduler, agent, CLI)
internal/             # Private application code
pkg/                  # Public libraries — plugin SDK, API client, permissions
plugins/              # Built-in providers, channels, tools, storage backends
web/                  # Admin dashboard (SvelteKit, embedded in gateway binary)
deploy/               # Docker Compose, Kubernetes, Terraform manifests
test/e2e/             # End-to-end test suites
specs/                # Specs and documentation (architecture, security, plugins)
```

## Architecture Principles

1. Container isolation is mandatory — no tool execution on the host (a gap is recorded for the engine's `local` mode).
2. The gateway is the only ingress path.
3. Deny-by-default networking and permissions; grants are explicit and additive.
4. Structured JSON logging via `slog` for audit trail and observability.
5. Plugin interfaces in `pkg/sdk/` are stable and versioned.

## Documentation

- [`CONTRIBUTING.md`](./CONTRIBUTING.md) — dev setup, code style, PR process, plugin authoring.
- [`SECURITY.md`](./SECURITY.md) — reporting vulnerabilities.
- [`web/DESIGN_SYSTEM.md`](./web/DESIGN_SYSTEM.md) — frontend design system.
- [`specs/`](./specs/) — specs, architecture, security model, plugin guide.

## License

See [`LICENSE`](./LICENSE).
