# syntax=docker/dockerfile:1

# ---- build: release wasm client + server binary ----
# Docker Hub images lag point releases, so don't pin the exact patch here:
# rustup installs the toolchain (and wasm32 target) from rust-toolchain.toml.
FROM rust:1.100-bookworm AS build
WORKDIR /src

COPY rust-toolchain.toml .
# wasm-pack fetches matching wasm-bindgen / wasm-opt itself during the build.
RUN rustup toolchain install \
 && cargo install wasm-pack --version 0.15.1 --locked

COPY . .

RUN --mount=type=cache,target=/usr/local/cargo/registry \
    --mount=type=cache,target=/src/target \
    wasm-pack build crates/client --profile wasm-release --target web --out-dir ../../frontend/src/pkg \
 && cargo build --release --locked -p xtt-server \
 && cp target/release/xtt-server /usr/local/bin/xtt-server

# ---- web: the Astro pages, bundling the wasm client; hashed + precompressed ----
FROM node:26-bookworm-slim AS web
WORKDIR /src
RUN apt-get update \
 && apt-get install -y --no-install-recommends brotli \
 && rm -rf /var/lib/apt/lists/*
COPY frontend/package.json frontend/package-lock.json frontend/
RUN cd frontend && npm ci
COPY frontend frontend
COPY scripts/dist-web.sh scripts/
COPY --from=build /src/frontend/src/pkg frontend/src/pkg
# Umami website id (not a secret); unset builds pages with no tracker.
ARG PUBLIC_UMAMI_WEBSITE_ID
RUN cd frontend && npm run build \
 && cd .. && scripts/dist-web.sh web /src/dist

# ---- runtime ----
FROM debian:bookworm-slim
RUN apt-get update \
 && apt-get install -y --no-install-recommends ca-certificates \
 && rm -rf /var/lib/apt/lists/*

WORKDIR /app
COPY --from=build /usr/local/bin/xtt-server /usr/local/bin/xtt-server
COPY --from=web /src/dist /app/web

ENV XTT_ADDR=0.0.0.0:8080 \
    XTT_DB=/data/xtt.db \
    XTT_WEB_DIR=/app/web \
    RUST_LOG=info

VOLUME /data
EXPOSE 8080
# TEMP XTT-89 demo
RUN false
CMD ["xtt-server"]
