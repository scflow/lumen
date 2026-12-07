# Stage 1: Build Svelte 5 + Tailwind v4 + uPlot frontend
FROM node:22-alpine AS web
WORKDIR /src/web
COPY web/package.json web/package-lock.json* ./
RUN npm install --no-audit --no-fund
COPY web/ ./
RUN npm run build

# Stage 2: Compile static Rust workspace (lumen-hub with embedded web/dist)
FROM rust:1-bookworm AS builder
WORKDIR /src
COPY Cargo.toml Cargo.lock* ./
COPY crates/ ./crates/
COPY --from=web /src/web/dist ./web/dist
RUN cargo build --release --bin lumen-hub --bin lumen-agent

# Stage 3: Minimal glibc runtime (glibc ensures NVIDIA Container Toolkit libnvidia-ml.so injection works)
FROM debian:bookworm-slim AS runtime
RUN apt-get update \
 && apt-get install -y --no-install-recommends ca-certificates curl openssh-client \
 && rm -rf /var/lib/apt/lists/*

WORKDIR /app
COPY --from=builder /src/target/release/lumen-hub /usr/local/bin/lumen-hub
COPY --from=builder /src/target/release/lumen-agent /usr/local/bin/lumen-agent

ENV LUMEN_PORT=9800 \
    LUMEN_MCP_PORT=9810 \
    LUMEN_DATA_DIR=/data \
    LUMEN_SAMPLE_SECS=2 \
    LUMEN_RETENTION_DAYS=90 \
    HOST_ROOT=/rootfs

EXPOSE 9800 9810

HEALTHCHECK --interval=30s --timeout=3s --start-period=5s --retries=3 \
  CMD curl -fsS "http://127.0.0.1:${LUMEN_PORT:-9800}/healthz" || exit 1

ENTRYPOINT ["/usr/local/bin/lumen-hub"]
