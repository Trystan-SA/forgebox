FROM node:22-bookworm-slim

ARG AGENTS="copilot claude"

RUN apt-get update \
 && apt-get install -y --no-install-recommends \
      bash build-essential ca-certificates curl git iptables libssl-dev pkg-config procps \
 && rm -rf /var/lib/apt/lists/* \
 && npm install -g pnpm \
 && for agent in $AGENTS; do \
      case "$agent" in \
        copilot) npm install -g @github/copilot ;; \
        claude) npm install -g @anthropic-ai/claude-code ;; \
        *) echo "unknown agent: $agent" >&2; exit 1 ;; \
      esac; \
    done \
 && useradd --create-home --uid 1001 --shell /bin/bash forge \
 && mkdir /workspace /home/forge/.claude \
 && chown forge:forge /workspace /home/forge/.claude

USER forge
ENV PATH=/home/forge/.cargo/bin:$PATH
RUN curl --proto '=https' --tlsv1.2 -sSf https://sh.rustup.rs | sh -s -- -y --profile minimal

USER root
WORKDIR /workspace
CMD ["sleep", "infinity"]
