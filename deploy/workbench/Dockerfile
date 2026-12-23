FROM golang:1.26.12-bookworm AS go

FROM maven:3.9.16-eclipse-temurin-21 AS java

FROM node:22-bookworm-slim

ARG AGENTS="copilot claude"

RUN apt-get update \
 && apt-get install -y --no-install-recommends \
      bash build-essential ca-certificates curl git iptables libssl-dev pkg-config procps \
      python-is-python3 python3 python3-pip python3-venv \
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

COPY --from=go /usr/local/go /usr/local/go
COPY --from=java /opt/java/openjdk /opt/java/openjdk
COPY --from=java /usr/share/maven /usr/share/maven
ENV JAVA_HOME=/opt/java/openjdk
RUN ln -s /usr/local/go/bin/go /usr/local/go/bin/gofmt \
      /opt/java/openjdk/bin/java /opt/java/openjdk/bin/javac /opt/java/openjdk/bin/jar \
      /usr/share/maven/bin/mvn /usr/local/bin/ \
 && go version && java -version && mvn -v

USER forge
ENV PATH=/home/forge/.cargo/bin:$PATH
RUN curl --proto '=https' --tlsv1.2 -sSf https://sh.rustup.rs | sh -s -- -y --profile minimal

USER root
WORKDIR /workspace
CMD ["sleep", "infinity"]
