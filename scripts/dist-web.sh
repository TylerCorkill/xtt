#!/usr/bin/env bash
# Builds a deployable copy of web/ (after `make web-release` has filled web/pkg):
#   1. Content-hashes the client: web/pkg/* moves to <out>/pkg/<hash>/ and index.html's
#      `/pkg/xtt_client.js` import is rewritten to match. wasm-bindgen's JS loads the wasm
#      relative to its own URL, so the wasm lands under the same hashed directory.
#      The server sends `Cache-Control: immutable` for /pkg/<hash>/… (crates/server/src/http.rs).
#   2. Fingerprints the page assets: each top-level .css/.js/.svg (style.css, auth.js,
#      favicon.svg, ...) is copied to /pkg/<its own hash>/<name> and the HTML pages'
#      `="/<name>"` references are rewritten, so they are immutable too. Only the HTML pages
#      themselves are revalidated (no-cache), and they name every other URL by content.
#   3. Precompresses every text/wasm asset to .br and .gz siblings, which the server's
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

# Fingerprint the page assets (style.css, auth.js, favicon.svg, ...): each top-level
# .css/.js/.svg is copied to pkg/<its own hash>/<name>, so changing one file busts only that
# file, and every `="/<name>"` reference in the HTML pages is rewritten to match. The
# unhashed copies stay as well, so a page that is mid-load during a deploy still resolves.
assets=$(cd "$src" && find . -maxdepth 1 -type f \( -name '*.css' -o -name '*.js' -o -name '*.svg' \) \
  | sed 's|^\./||' | LC_ALL=C sort)
pages=$(cd "$out" && find . -maxdepth 1 -type f -name '*.html' | sed 's|^\./||' | LC_ALL=C sort)
for a in $assets; do
  h=$(sha256 < "$src/$a" | cut -c1-"$hash_len")
  mkdir -p "$out/pkg/$h"
  cp "$src/$a" "$out/pkg/$h/$a"
  for p in $pages; do
    sed "s|=\"/$a\"|=\"/pkg/$h/$a\"|g" "$out/$p" > "$out/$p.tmp"
    mv "$out/$p.tmp" "$out/$p"
  done
done
# Guard: a page asset referenced by a root path that was not fingerprinted (e.g. one added
# in a subdirectory) would silently fall back to revalidate-every-load.
if stale=$(cd "$out" && grep -nE '(src|href)="/[^"/]+\.(css|js|svg)"' $pages); then
  echo "dist-web: unhashed asset references left:" >&2
  echo "$stale" >&2
  exit 1
fi

find "$out" -type f \( -name '*.html' -o -name '*.css' -o -name '*.js' -o -name '*.wasm' \
  -o -name '*.svg' -o -name '*.json' -o -name '*.ttf' \) -print \
  | while read -r f; do
      gzip -9 -n -k -f "$f"
      brotli -q 11 -k -f "$f"
    done

echo "dist-web: $out (pkg hash $hash)"
