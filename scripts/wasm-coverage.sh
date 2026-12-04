#!/usr/bin/env bash
# Line coverage of the wasm client as the e2e suite drives it: mainly the wasm-only glue
# that native `cargo test` never compiles (app.rs, ui/dom.rs, render/web.rs). Nightly-only
# and not gated: `make wasm-coverage`, or the nightly workflow.
#
#   scripts/wasm-coverage.sh [build|e2e|report|all] [playwright args…]   (default: all)
#
#   build   the client with `-Cinstrument-coverage` (nightly; the `coverage` feature links
#           minicov's profiler runtime and exposes `window.__xttCoverage()`), as a dev build
#           into frontend/src/pkg, then the pages into web/
#   e2e     Playwright (chromium projects) with XTT_WASM_COVERAGE=1: every page's profile is
#           saved to target/wasm-coverage/profraw/ before it closes or navigates
#   report  llvm-profdata merge → target/wasm-coverage/xtt.profdata; llvm-cov reads the
#           coverage mapping from the crate's LLVM IR compiled to a native object (wasm-ld's
#           output has no usable __llvm_prf_names), and writes report.txt, lcov.info, html/
#
# Needs: rustup toolchain install nightly --component llvm-tools-preview --target wasm32-unknown-unknown
# (XTT_COVERAGE_TOOLCHAIN overrides `nightly`), wasm-pack, a clang that targets wasm32 (for
# minicov's C runtime; Apple's and distro clangs do), npm deps in frontend/ and tests/e2e.
#
# It leaves an instrumented debug client in frontend/src/pkg and web/: run `make web` (or
# `make web-release`) afterwards for a normal one.
set -euo pipefail
cd "$(dirname "$0")/.."

TOOLCHAIN=${XTT_COVERAGE_TOOLCHAIN:-nightly}
OUT=target/wasm-coverage
CARGO_DIR=$PWD/$OUT/cargo  # absolute: wasm-pack runs cargo in crates/client
step=${1:-all}
[ $# -gt 0 ] && shift

sysroot=$(rustc +"$TOOLCHAIN" --print sysroot)
host=$(rustc +"$TOOLCHAIN" -vV | sed -n 's/^host: //p')
bin=$sysroot/lib/rustlib/$host/bin
for t in llvm-ar llvm-profdata llvm-cov llc; do
  if [ ! -x "$bin/$t" ]; then
    echo "wasm-coverage: $bin/$t missing; run: rustup component add llvm-tools-preview --toolchain $TOOLCHAIN" >&2
    exit 1
  fi
done

build() {
  # CARGO_INCREMENTAL=0 so --emit=llvm-ir writes one xtt_client.ll next to the rlib. The
  # profiler runtime's archive needs an ar that indexes wasm objects (not Apple's/GNU ar).
  CARGO_INCREMENTAL=0 \
  CARGO_TARGET_DIR=$CARGO_DIR \
  AR_wasm32_unknown_unknown=$bin/llvm-ar \
  RUSTUP_TOOLCHAIN=$TOOLCHAIN \
  RUSTFLAGS="-Cinstrument-coverage -Zno-profiler-runtime --emit=llvm-ir" \
    wasm-pack build crates/client --dev --target web --out-dir ../../frontend/src/pkg -- --features coverage
  [ -f frontend/node_modules/.package-lock.json ] || (cd frontend && npm ci)
  (cd frontend && npm run build)
}

e2e() {
  cargo build -p xtt-server
  [ -d tests/e2e/node_modules ] || (cd tests/e2e && npm ci)
  (cd tests/e2e && XTT_WASM_COVERAGE=1 npx playwright test --project=webgpu --project=webgl2 "$@")
}

report() {
  shopt -s nullglob
  local raws=("$OUT"/profraw/*.profraw)
  if [ ${#raws[@]} -eq 0 ]; then
    echo "wasm-coverage: no profiles in $OUT/profraw (run the e2e step against a coverage build)" >&2
    exit 1
  fi
  local ll
  ll=$(ls -t "$CARGO_DIR"/wasm32-unknown-unknown/debug/build/xtt-client/*/out/xtt_client*.ll 2>/dev/null | head -1 || true)
  if [ -z "$ll" ]; then
    echo "wasm-coverage: no xtt_client.ll under $CARGO_DIR (run the build step)" >&2
    exit 1
  fi
  "$bin/llvm-profdata" merge -sparse "${raws[@]}" -o "$OUT/xtt.profdata"
  # The IR carries the same coverage mapping and counters as the wasm the pages ran.
  "$bin/llc" -O0 -filetype=obj -mtriple=x86_64-unknown-linux-gnu "$ll" -o "$OUT/xtt_client.o"
  local args=("$OUT/xtt_client.o" -instr-profile="$OUT/xtt.profdata"
    -ignore-filename-regex='\.cargo/registry|\.rustup/|/rustc/[0-9a-f]+/')
  "$bin/llvm-cov" report "${args[@]}" > "$OUT/report.txt"
  "$bin/llvm-cov" export -format=lcov "${args[@]}" > "$OUT/lcov.info"
  rm -rf "$OUT/html"
  "$bin/llvm-cov" show -format=html -output-dir="$OUT/html" "${args[@]}"
  echo "wasm coverage (${#raws[@]} page profiles), wasm-only glue:"
  head -1 "$OUT/report.txt"
  grep -E '(^|/)client/src/(app\.rs|ui/dom\.rs|render/web\.rs) |^TOTAL' "$OUT/report.txt"
  echo "→ $OUT/report.txt, $OUT/lcov.info, $OUT/html/index.html"
}

case $step in
  build) build ;;
  e2e) e2e "$@" ;;
  report) report ;;
  all)
    build
    status=0
    e2e "$@" || status=$?
    report
    exit $status
    ;;
  *) echo "usage: $0 [build|e2e|report|all] [playwright args…]" >&2; exit 2 ;;
esac
