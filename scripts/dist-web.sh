#!/usr/bin/env bash
# Builds a deployable copy of web/ (after `make web-release` has filled web/pkg):
#   1. Content-hashes the client: web/pkg/* moves to <out>/pkg/<hash>/ and index.html's
#      `/pkg/xtt_client.js` import is rewritten to match. wasm-bindgen's JS loads the wasm
#      relative to its own URL, so the wasm lands under the same hashed directory.
#      The server sends `Cache-Control: immutable` for /pkg/<hash>/… (crates/server/src/http.rs).
#   2. Precompresses every text/wasm asset to .br and .gz siblings, which the server's
#      ServeDir/ServeFile pick by Accept-Encoding.
#
# Usage: scripts/dist-web.sh [src=web] [out=target/web-dist]
# Needs: gzip, brotli, and sha256sum or shasum.
set -euo pipefail

src=${1:-web}
out=${2:-target/web-dist}
hash_len=16 # must match ASSET_HASH_LEN in crates/server/src/http.rs

[[ -f $src/pkg/xtt_client.js && -f $src/pkg/xtt_client_bg.wasm ]] \
  || { echo "dist-web: $src/pkg is not built (run make web-release)" >&2; exit 1; }
command -v brotli >/dev/null || { echo "dist-web: brotli not found" >&2; exit 1; }

sha256() { if command -v sha256sum >/dev/null; then sha256sum; else shasum -a 256; fi; }

rm -rf "$out"
mkdir -p "$out"
# Everything but pkg/ is copied as is; pkg/ gets only what the browser loads.
(cd "$src" && find . -path ./pkg -prune -o -type f ! -name '*.br' ! -name '*.gz' -print) \
  | while read -r f; do mkdir -p "$out/$(dirname "$f")"; cp -p "$src/$f" "$out/$f"; done

hash=$(cd "$src/pkg" && find . -type f \( -name '*.js' -o -name '*.wasm' \) | LC_ALL=C sort \
  | xargs cat | sha256 | cut -c1-"$hash_len")
mkdir -p "$out/pkg/$hash"
(cd "$src/pkg" && find . -type f \( -name '*.js' -o -name '*.wasm' \) -print) \
  | while read -r f; do mkdir -p "$out/pkg/$hash/$(dirname "$f")"; cp "$src/pkg/$f" "$out/pkg/$hash/$f"; done

index="$out/index.html"
grep -q "'/pkg/xtt_client.js'" "$index" \
  || { echo "dist-web: '/pkg/xtt_client.js' import not found in $index" >&2; exit 1; }
sed "s|'/pkg/xtt_client.js'|'/pkg/$hash/xtt_client.js'|g" "$index" > "$index.tmp"
mv "$index.tmp" "$index"

find "$out" -type f \( -name '*.html' -o -name '*.css' -o -name '*.js' -o -name '*.wasm' \
  -o -name '*.svg' -o -name '*.json' -o -name '*.ttf' \) -print \
  | while read -r f; do
      gzip -9 -n -k -f "$f"
      brotli -q 11 -k -f "$f"
    done

echo "dist-web: $out (pkg hash $hash)"
