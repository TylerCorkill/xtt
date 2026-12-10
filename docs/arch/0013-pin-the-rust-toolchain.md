---
type: adr
project: "[[xtt]]"
summary: "rust-toolchain.toml pins an exact Rust release with clippy, rustfmt and the wasm32 target, the workspace declares a matching rust-version, and the Docker build installs that toolchain via rustup."
status: accepted
date: 2026-11-29
supersedes:
superseded_by:
---
# Pin the Rust toolchain

## Context
The project builds for two targets and lints with `-D warnings`. A new stable Rust can add lints or change codegen, so unpinned builds could break or differ between laptops, CI and the Docker image.

## Decision
- [rust-toolchain.toml](../../rust-toolchain.toml) pins `1.100.1` with `clippy`, `rustfmt` and `wasm32-unknown-unknown` (`ac89f83`).
- The workspace declares `rust-version = "1.100"`, inherited by every crate.
- The Dockerfile builds from `rust:1.100-bookworm` and runs `rustup toolchain install` to get the exact version from `rust-toolchain.toml` (`9c2b71a`).
- Dependabot ignores the Rust base image, since it tracks `rust-toolchain.toml`.

## Alternatives considered
- **An exact `rust:1.100.1-bookworm` base image** (`ac89f83`/`47e4254`): Docker Hub didn't publish that tag, which broke the Fly build; replaced by the minor-version image plus rustup (`9c2b71a`).

## Consequences
- Same compiler everywhere; lint failures come only from code changes or deliberate bumps.
- Toolchain upgrades are manual edits to one file.
