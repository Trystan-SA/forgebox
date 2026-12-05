# ForgeBox — Production multi-stage Dockerfile
# ==============================================

# ---- Stage 1: Builder -------------------------------------------------------
FROM rust:1-bookworm AS builder

RUN apt-get update && apt-get install -y --no-install-recommends musl-tools cmake \
    && rm -rf /var/lib/apt/lists/* \
    && rustup target add x86_64-unknown-linux-musl

WORKDIR /src
COPY . .

# Main server binary
RUN cargo build --release -p forgebox

# VM agent binary (static)
RUN cargo build --release -p fb-agent --target x86_64-unknown-linux-musl

# ---- Stage 2: Runtime -------------------------------------------------------
FROM debian:bookworm-slim

RUN apt-get update && apt-get install -y --no-install-recommends \
        ca-certificates \
        iproute2 \
        iptables \
        curl \
    && rm -rf /var/lib/apt/lists/*

# Install Firecracker
ARG FIRECRACKER_VERSION=1.7.0
RUN ARCH=$(uname -m) && \
    curl -fsSL "https://github.com/firecracker-microvm/firecracker/releases/download/v${FIRECRACKER_VERSION}/firecracker-v${FIRECRACKER_VERSION}-${ARCH}.tgz" \
    | tar -xz -C /tmp && \
    mv /tmp/release-v${FIRECRACKER_VERSION}-${ARCH}/firecracker-v${FIRECRACKER_VERSION}-${ARCH} /usr/local/bin/firecracker && \
    mv /tmp/release-v${FIRECRACKER_VERSION}-${ARCH}/jailer-v${FIRECRACKER_VERSION}-${ARCH} /usr/local/bin/jailer && \
    chmod +x /usr/local/bin/firecracker /usr/local/bin/jailer && \
    rm -rf /tmp/release-*

COPY --from=builder /src/target/release/forgebox /usr/local/bin/forgebox
COPY --from=builder /src/target/x86_64-unknown-linux-musl/release/fb-agent /usr/local/share/forgebox/fb-agent
COPY forgebox.example.yaml /etc/forgebox/forgebox.yaml

RUN useradd --system --no-create-home forgebox

EXPOSE 8420 8421

HEALTHCHECK --interval=15s --timeout=5s --start-period=10s --retries=3 \
    CMD curl -f http://localhost:8420/healthz || exit 1

USER forgebox
ENTRYPOINT ["forgebox"]
CMD ["serve", "--config", "/etc/forgebox/forgebox.yaml"]
