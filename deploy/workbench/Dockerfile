FROM node:22-bookworm-slim

RUN apt-get update \
 && apt-get install -y --no-install-recommends \
      bash build-essential ca-certificates curl git iptables libssl-dev pkg-config procps \
 && rm -rf /var/lib/apt/lists/* \
 && npm install -g pnpm @github/copilot \
 && useradd --create-home --uid 1001 --shell /bin/bash forge \
 && mkdir /workspace \
 && chown forge:forge /workspace

USER forge
ENV PATH=/home/forge/.cargo/bin:$PATH
RUN curl --proto '=https' --tlsv1.2 -sSf https://sh.rustup.rs | sh -s -- -y --profile minimal

USER root
WORKDIR /workspace
CMD ["sleep", "infinity"]
