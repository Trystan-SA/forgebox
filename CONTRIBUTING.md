# Contributing to ForgeBox

Thank you for your interest in contributing to ForgeBox. This guide covers everything you
need to set up your development environment, write quality code, and get your changes merged.

## Table of Contents

- [Development Environment Setup](#development-environment-setup)
- [Code Style](#code-style)
- [Running Tests](#running-tests)
- [Pull Request Process](#pull-request-process)
- [Writing Plugins](#writing-plugins)
- [Building Custom Rootfs Images](#building-custom-rootfs-images)
- [Issue and PR Labels](#issue-and-pr-labels)
- [Code of Conduct](#code-of-conduct)
- [Communication Channels](#communication-channels)

## Development Environment Setup

### Prerequisites

| Dependency       | Minimum Version | Purpose                          |
|------------------|-----------------|----------------------------------|
| Rust             | stable (edition 2024) | Primary language           |
| Docker           | 24+             | Workbench containers and image   |
| Make             | 4.0+            | Build automation                 |
| watchexec        | latest          | Hot-reload (`make dev-watch`)    |

### Getting Started

```bash
# Clone the repository
git clone https://github.com/forgebox-dev/forgebox.git
cd forgebox

# Fetch Rust dependencies, build the workbench image, start the dev stack
make dev-setup

# Verify Docker is available (the workbench runs in containers)
docker version

# Build the workbench image
make workbench-image

# Build all binaries
make build

# Run the quick smoke test
make test-unit
```

### Docker Access

The workbench starts containers through Docker. Rootless Docker is
recommended: the `forgebox` process holds the Docker socket, and whoever
controls it controls Docker (specs/18.0.0-workbench-session.md, 18.7.1).

### Editor Setup

We recommend VS Code with rust-analyzer, or RustRover. A `.editorconfig` is provided at the repo root.

## Code Style

ForgeBox follows strict Rust style conventions enforced by CI.

- **Formatter:** `rustfmt`. Run `make fmt` before committing.
- **Linter:** `clippy` with `-D warnings`, configured in `Cargo.toml` and `clippy.toml`. Run `make lint`.
- **Errors:** `thiserror` in libraries, `anyhow` with `.context()` in binaries. No `unwrap` or `expect` outside tests. Never swallow an error.
- **Logging:** Use `tracing` exclusively (JSON subscriber). No `println!` in production code.
- **Async:** I/O functions are `async` and cancel-safe. Prefer `tokio::sync::mpsc` over `Mutex`; document task ownership.
- **Naming:** Avoid stutter (e.g., `vm::VmConfig` is wrong; `vm::Config` is correct).
- **Comments:** None in source code. Record decisions, constraints and rationale in the matching `specs/` chapter, in the same commit.
- **Unsafe:** `unsafe_code` is forbidden workspace-wide.

```bash
# Format all code
make fmt

# Run the linter
make lint

# Run both
make fmt lint
```

## Running Tests

ForgeBox has three test tiers.

### Unit Tests

Unit tests do not require Docker or external services. They run on any OS.

```bash
make test-unit
```

### Integration Tests

Integration tests need a throwaway PostgreSQL with pgvector
(`FORGEBOX_TEST_DATABASE_URL`). They are gated behind the `integration` cargo
feature.

```bash
make test-integration
```

### End-to-End Tests

E2E tests exercise the full stack: gateway, scheduler, sandbox lifecycle, and plugin
execution. They require a running ForgeBox instance (started by the test harness).

```bash
# Takes several minutes
make test-e2e
```

### Running Everything

```bash
make test       # unit + integration
make test-all   # unit + integration + e2e
```

### Test Conventions

- Use table-driven tests wherever possible.
- Unit tests live in a `#[cfg(test)] mod tests` next to the code under test.
- Integration tests live in `tests/` and sit behind the `integration` cargo feature.
- Use `rstest` for tables and `mockall` for trait mocks.

## Pull Request Process

1. **Fork** the repository and create a feature branch from `main`.
   ```bash
   git checkout -b feat/my-feature
   ```
2. **Write your code** following the style guide above.
3. **Add or update tests** to cover your changes.
4. **Run the full check suite:**
   ```bash
   make check
   make test
   ```
5. **Commit** with clear, descriptive messages. Use [Conventional Commits](https://www.conventionalcommits.org/) format:
   ```
   feat(scheduler): add priority queue for task ordering
   fix(gateway): handle nil auth token on WebSocket upgrade
   docs(plugins): add channel plugin example
   ```
6. **Push** and open a Pull Request against `main`.
7. **Fill out the PR template** completely. PRs missing the checklist will not be reviewed.
8. **Address review feedback** by pushing additional commits (do not force-push during review).

### PR Requirements

- All CI checks must pass (lint, unit tests, integration tests).
- At least one maintainer approval is required.
- Breaking changes require a discussion in GitHub Discussions before implementation.
- New features must include documentation updates.

## Writing Plugins

ForgeBox supports four plugin types:

| Type       | Interface         | Purpose                                      |
|------------|-------------------|----------------------------------------------|
| Provider   | `ProviderPlugin`  | Integrates LLM providers (OpenAI, Anthropic) |
| Channel    | `ChannelPlugin`   | Connects input sources (Slack, email, API)    |
| Tool       | `ToolPlugin`      | Exposes tools that run inside containers       |
| Storage    | `StoragePlugin`   | Backends for file and artifact persistence    |

All plugin interfaces are defined in `pkg/sdk/`. For a complete walkthrough with
code examples, see [specs/11.0.0-plugin-development.md](specs/11.0.0-plugin-development.md).

## Building a Custom Workbench Image

Workbench sessions run in a Docker container built from
`deploy/workbench/Dockerfile`.

```bash
# Build the default image
make workbench-image
```

To add tools, build your own image from it and name it under `workbench.image`.
An image must run its agent as a non-root user: the container is started with
capabilities dropped and `no-new-privileges` (specs/18.0.0-workbench-session.md,
18.7.1).

## Issue and PR Labels

| Label                | Description                                      |
|----------------------|--------------------------------------------------|
| `bug`                | Confirmed bug report                             |
| `enhancement`        | Feature request or improvement                   |
| `good first issue`   | Suitable for new contributors                    |
| `help wanted`        | Maintainers would appreciate community help      |
| `security`           | Security-related issue (may be restricted)        |
| `breaking-change`    | Introduces a breaking API or behavior change      |
| `needs-discussion`   | Requires community input before implementation    |
| `plugin`             | Related to the plugin system                      |
| `sandbox`            | Related to the container sandbox lifecycle        |
| `gateway`            | Related to the API gateway                        |
| `docs`               | Documentation improvements                        |
| `ci`                 | CI/CD pipeline changes                            |

## Code of Conduct

ForgeBox follows the [Contributor Covenant Code of Conduct](https://www.contributor-covenant.org/version/2/1/code_of_conduct/).
We are committed to providing a welcoming and inclusive experience for everyone.
See [CODE_OF_CONDUCT.md](CODE_OF_CONDUCT.md) for the full text.

Report unacceptable behavior to conduct@forgebox.dev.

## Communication Channels

- **GitHub Discussions:** Design proposals, feature requests, and general questions.
  Use this as the primary async communication channel.
- **Discord:** Real-time chat for contributors. Invite link: https://discord.gg/forgebox
- **GitHub Issues:** Bug reports and actionable tasks only. Not for questions.

For security vulnerabilities, see [SECURITY.md](SECURITY.md). Do not open public issues
for security reports.
