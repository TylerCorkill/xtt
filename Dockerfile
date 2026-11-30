# syntax=docker/dockerfile:1

# ---- build: release wasm client + server binary ----
FROM rust:1.100.1-bookworm AS build
WORKDIR /src

# wasm-pack fetches matching wasm-bindgen / wasm-opt itself during the build.
RUN rustup target add wasm32-unknown-unknown \
 && cargo install wasm-pack --version 0.15.1 --locked

COPY . .

RUN --mount=type=cache,target=/usr/local/cargo/registry \
    --mount=type=cache,target=/src/target \
    wasm-pack build crates/client --release --target web --out-dir ../../web/pkg --no-typescript \
 && cargo build --release --locked -p xtt-server \
 && cp target/release/xtt-server /usr/local/bin/xtt-server

# ---- runtime ----
FROM debian:bookworm-slim
RUN apt-get update \
 && apt-get install -y --no-install-recommends ca-certificates \
 && rm -rf /var/lib/apt/lists/*

WORKDIR /app
COPY --from=build /usr/local/bin/xtt-server /usr/local/bin/xtt-server
COPY --from=build /src/web /app/web

ENV XTT_ADDR=0.0.0.0:8080 \
    XTT_DB=/data/xtt.db \
    XTT_WEB_DIR=/app/web \
    RUST_LOG=info

VOLUME /data
EXPOSE 8080
CMD ["xtt-server"]
