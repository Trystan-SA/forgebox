# ForgeBox — Build AI tasks inside Firecracker microVMs
# -------------------------------------------------------

BINARY       := forgebox
AGENT_BINARY := fb-agent
AGENT_TARGET := x86_64-unknown-linux-musl

CARGO        := cargo
PROFILE      ?= release
BIN_DIR      := bin
INSTALL_DIR  := /usr/local/bin
SYSTEMD_DIR  := /etc/systemd/system

ROOTFS_SCRIPT := scripts/build-rootfs.sh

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

.PHONY: all build build-agent dev dev-watch dev-setup test test-integration \
        lint fmt rootfs install uninstall docker clean help

all: build

# ---------- Build -----------------------------------------------------------

build: build-agent
	$(CARGO) build $(CARGO_PROFILE_FLAG) -p $(BINARY)
	@mkdir -p $(BIN_DIR)
	cp target/$(PROFILE_DIR)/$(BINARY) $(BIN_DIR)/$(BINARY)

build-agent:
	$(CARGO) build --release -p $(AGENT_BINARY) --target $(AGENT_TARGET)
	@mkdir -p $(BIN_DIR)
	cp target/$(AGENT_TARGET)/release/$(AGENT_BINARY) $(BIN_DIR)/$(AGENT_BINARY)

# ---------- Development -----------------------------------------------------

dev:
	@bash scripts/open-browser.sh http://localhost:3000 & \
	opener=$$!; trap 'kill $$opener 2>/dev/null' EXIT; \
	docker compose -f docker-compose.dev.yml up --build backend dashboard

dev-watch:
	@command -v watchexec >/dev/null 2>&1 || { \
		echo "watchexec is required for hot-reload: cargo install watchexec-cli"; exit 1; }
	watchexec -r -e rs,toml,yaml \
		-i 'target/**' -i 'bin/**' -i 'tmp/**' -i 'web/**' -i 'node_modules/**' \
		-i 'rootfs/**' -i 'deploy/**' -i 'specs/**' \
		-- $(CARGO) run -p $(BINARY) -- serve --config forgebox.yaml

dev-setup:
	@echo "==> Fetching Rust dependencies..."
	$(CARGO) fetch --locked
	rustup target add $(AGENT_TARGET)
	@echo "==> Checking KVM availability..."
	@bash scripts/setup-kvm.sh || true
	@echo "==> Building rootfs..."
	@bash $(ROOTFS_SCRIPT) || echo "WARN: rootfs build skipped (requires root + Linux)"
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

# ---------- Rootfs ----------------------------------------------------------

rootfs: build-agent
	@bash $(ROOTFS_SCRIPT)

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
	rm -f rootfs/*.ext4
	rm -f *.sock
	$(CARGO) clean

# ---------- Help ------------------------------------------------------------

help:
	@echo "ForgeBox build targets:"
	@echo "  build            Build forgebox and fb-agent (static musl) to bin/"
	@echo "  build-agent      Build fb-agent (statically linked)"
	@echo "  dev              Run backend, dashboard and Postgres in Docker"
	@echo "  dev-watch        Run the backend with hot-reload (watchexec + cargo run)"
	@echo "  dev-setup        Install deps, check KVM, build rootfs"
	@echo "  test             Run unit tests"
	@echo "  test-integration Run integration tests (needs PostgreSQL)"
	@echo "  lint             rustfmt --check + clippy -D warnings"
	@echo "  fmt              Format the code"
	@echo "  rootfs           Build Firecracker rootfs image"
	@echo "  install          Install binary + systemd unit"
	@echo "  docker           Build Docker image"
	@echo "  clean            Remove build artifacts"
