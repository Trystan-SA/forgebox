# ForgeBox — Run AI work in sandboxes
# -------------------------------------------------------

BINARY       := forgebox

CARGO        := cargo
PROFILE      ?= release
BIN_DIR      := bin
INSTALL_DIR  := /usr/local/bin
SYSTEMD_DIR  := /etc/systemd/system

# Docker
VERSION       ?= $(shell git describe --tags --always --dirty 2>/dev/null || echo "dev")
DOCKER_IMAGE  := forgebox
DOCKER_TAG    ?= $(VERSION)

ifeq ($(PROFILE),release)
CARGO_PROFILE_FLAG := --release
PROFILE_DIR := release
else
CARGO_PROFILE_FLAG :=
PROFILE_DIR := debug
endif

.PHONY: all build dev dev-watch dev-setup test test-integration \
        lint fmt install uninstall docker workbench-image clean help

all: build

# ---------- Build -----------------------------------------------------------

build:
	$(CARGO) build $(CARGO_PROFILE_FLAG) -p $(BINARY)
	@mkdir -p $(BIN_DIR)
	cp target/$(PROFILE_DIR)/$(BINARY) $(BIN_DIR)/$(BINARY)

# ---------- Development -----------------------------------------------------

dev:
	@bash scripts/open-browser.sh http://localhost:3000 & \
	opener=$$!; bash scripts/dev-sync.sh & syncer=$$!; \
	trap 'kill $$opener $$syncer 2>/dev/null' EXIT; \
	docker compose -f docker-compose.dev.yml up --build backend dashboard

dev-watch:
	@command -v watchexec >/dev/null 2>&1 || { \
		echo "watchexec is required for hot-reload: cargo install watchexec-cli"; exit 1; }
	watchexec -r -e rs,toml,yaml \
		-i 'target/**' -i 'bin/**' -i 'tmp/**' -i 'web/**' -i 'node_modules/**' \
		-i 'deploy/**' -i 'specs/**' \
		-- $(CARGO) run -p $(BINARY) -- serve --config forgebox.yaml

dev-setup:
	@echo "==> Fetching Rust dependencies..."
	$(CARGO) fetch --locked
	@echo "==> Building the workbench image..."
	@$(MAKE) workbench-image
	@echo "==> Starting development stack..."
	docker compose -f docker-compose.dev.yml up -d
	@echo "==> Dev setup complete. Services running on http://localhost:8420 (API) and http://localhost:3000 (dashboard)"

# ---------- Testing ---------------------------------------------------------

test:
	$(CARGO) test --workspace

# Needs FORGEBOX_TEST_DATABASE_URL pointing at PostgreSQL with pgvector.
test-integration:
	$(CARGO) test --workspace --features integration

# ---------- Linting ---------------------------------------------------------

lint:
	$(CARGO) fmt --all --check
	$(CARGO) clippy --workspace --all-targets -- -D warnings

fmt:
	$(CARGO) fmt --all

# ---------- Workbench image -------------------------------------------------

WORKBENCH_IMAGE ?= forgebox/workbench:latest
AGENTS ?= copilot claude

workbench-image:
	docker build -f deploy/workbench/Dockerfile --build-arg AGENTS="$(AGENTS)" -t $(WORKBENCH_IMAGE) deploy/workbench

# ---------- Install ---------------------------------------------------------

install: build
	install -m 0755 $(BIN_DIR)/$(BINARY) $(INSTALL_DIR)/$(BINARY)
	@if [ -d /run/systemd/system ]; then \
		install -m 0644 deploy/systemd/forgebox.service $(SYSTEMD_DIR)/forgebox.service; \
		systemctl daemon-reload; \
		echo "Installed systemd unit. Enable with: systemctl enable --now forgebox"; \
	fi

uninstall:
	rm -f $(INSTALL_DIR)/$(BINARY)
	rm -f $(SYSTEMD_DIR)/forgebox.service
	@if [ -d /run/systemd/system ]; then systemctl daemon-reload; fi

# ---------- Docker ----------------------------------------------------------

docker:
	docker build -f deploy/docker/Dockerfile -t $(DOCKER_IMAGE):$(DOCKER_TAG) .

# ---------- Clean -----------------------------------------------------------

clean:
	rm -rf $(BIN_DIR)
	rm -f *.sock
	$(CARGO) clean

# ---------- Help ------------------------------------------------------------

help:
	@echo "ForgeBox build targets:"
	@echo "  build            Build forgebox to bin/"
	@echo "  dev              Run backend, dashboard and Postgres in Docker"
	@echo "  dev-watch        Run the backend with hot-reload (watchexec + cargo run)"
	@echo "  dev-setup        Install deps, build the workbench image, start the stack"
	@echo "  test             Run unit tests"
	@echo "  test-integration Run integration tests (needs PostgreSQL)"
	@echo "  lint             rustfmt --check + clippy -D warnings"
	@echo "  fmt              Format the code"
	@echo "  workbench-image  Build the workbench sandbox image"
	@echo "  install          Install binary + systemd unit"
	@echo "  docker           Build Docker image"
	@echo "  clean            Remove build artifacts"
