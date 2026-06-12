# syntax=docker/dockerfile:1
# Canonical reproducible build of the CLEAVE Rust backend (Linux).
# Build from the REPO ROOT (needs ../sdk/rust):
#   DOCKER_BUILDKIT=1 docker build -f backend/Dockerfile -t cleave-backend:runtime .
FROM rust:1.89-slim AS builder
WORKDIR /app
RUN apt-get update && apt-get install -y --no-install-recommends \
      pkg-config libssl-dev ca-certificates && rm -rf /var/lib/apt/lists/*
COPY sdk/rust ./sdk/rust
COPY backend/Cargo.toml backend/Cargo.lock ./backend/
COPY backend/crates ./backend/crates
WORKDIR /app/backend
RUN --mount=type=cache,target=/usr/local/cargo/registry \
    --mount=type=cache,target=/app/backend/target \
    cargo build --release && mkdir -p /out && cp target/release/cleave-* /out/
FROM debian:bookworm-slim AS runtime
RUN apt-get update && apt-get install -y --no-install-recommends \
      ca-certificates libssl3 curl && rm -rf /var/lib/apt/lists/*
COPY --from=builder /out/ /usr/local/bin/
ENV CLEAVE_LOG=info CLEAVE_LOG_JSON=1
CMD ["cleave-gateway"]
