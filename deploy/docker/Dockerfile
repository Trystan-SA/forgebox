# ForgeBox — Production multi-stage Dockerfile
# ==============================================

# ---- Stage 1: Builder -------------------------------------------------------
FROM rust:1-bookworm AS builder

RUN apt-get update && apt-get install -y --no-install-recommends cmake \
    && rm -rf /var/lib/apt/lists/*

WORKDIR /src
COPY . .

# Main server binary
RUN cargo build --release -p forgebox

# ---- Stage 2: Runtime -------------------------------------------------------
FROM debian:bookworm-slim

RUN apt-get update && apt-get install -y --no-install-recommends \
        ca-certificates \
        iproute2 \
        iptables \
        curl \
        docker.io \
    && rm -rf /var/lib/apt/lists/*

COPY --from=builder /src/target/release/forgebox /usr/local/bin/forgebox
COPY forgebox.example.yaml /etc/forgebox/forgebox.yaml

RUN useradd --system --no-create-home forgebox

EXPOSE 8420 8421

HEALTHCHECK --interval=15s --timeout=5s --start-period=10s --retries=3 \
    CMD curl -f http://localhost:8420/healthz || exit 1

USER forgebox
ENTRYPOINT ["forgebox"]
CMD ["serve", "--config", "/etc/forgebox/forgebox.yaml"]
