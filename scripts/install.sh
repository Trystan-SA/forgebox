#!/usr/bin/env bash
# install.sh — Install ForgeBox on a Linux host that runs Docker
# ================================================================
set -euo pipefail

INSTALL_DIR="${INSTALL_DIR:-/usr/local/bin}"
CONFIG_DIR="${CONFIG_DIR:-/etc/forgebox}"
DATA_DIR="${DATA_DIR:-/var/lib/forgebox}"
WORKBENCH_IMAGE="${WORKBENCH_IMAGE:-forgebox/workbench:latest}"
AGENTS="${AGENTS:-copilot claude}"
SERVICE_USER="${SERVICE_USER:-forgebox}"
ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"

fail() { echo "install: $*" >&2; exit 1; }

[ "$(id -u)" -eq 0 ] || fail "run as root (sudo $0)"
[ "$(uname -s)" = "Linux" ] || fail "Linux only"
command -v docker >/dev/null || fail "Docker is required: https://docs.docker.com/engine/install/"
docker info >/dev/null 2>&1 || fail "the Docker daemon does not answer: start it (systemctl start docker)"
[ -x "$ROOT/bin/forgebox" ] || fail "bin/forgebox is missing: run 'make build' first"

echo "==> Creating the $SERVICE_USER user"
id "$SERVICE_USER" >/dev/null 2>&1 || useradd --system --home-dir "$DATA_DIR" --shell /usr/sbin/nologin "$SERVICE_USER"
getent group docker >/dev/null || fail "the docker group does not exist"
usermod -aG docker "$SERVICE_USER"

echo "==> Installing the binary, the configuration and the service"
install -d -o "$SERVICE_USER" -g "$SERVICE_USER" "$DATA_DIR"
install -d "$CONFIG_DIR"
install -m 0755 "$ROOT/bin/forgebox" "$INSTALL_DIR/forgebox"
[ -f "$CONFIG_DIR/forgebox.yaml" ] || install -m 0640 -g "$SERVICE_USER" "$ROOT/forgebox.example.yaml" "$CONFIG_DIR/forgebox.yaml"
install -m 0644 "$ROOT/deploy/systemd/forgebox.service" /etc/systemd/system/forgebox.service
systemctl daemon-reload

echo "==> Building the workbench image $WORKBENCH_IMAGE"
docker build -f "$ROOT/deploy/workbench/Dockerfile" --build-arg AGENTS="$AGENTS" -t "$WORKBENCH_IMAGE" "$ROOT/deploy/workbench"

echo "Done. Set the database in $CONFIG_DIR/forgebox.yaml, then: systemctl enable --now forgebox"
