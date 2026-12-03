#!/usr/bin/env bash
# Builds a deployable copy of web/ (the Astro build of frontend/, after `make web-release`):
#   1. Copies it. Astro has already content-hashed every CSS/JS/wasm/SVG file into
#      /_astro/<name>.<hash>.<ext> and pointed the HTML at those names; the server sends
#      `Cache-Control: immutable` for them (`is_hashed_asset` in crates/server/src/http.rs)
#      and `no-cache` for the HTML pages, which name every other URL by content.
#   2. Checks that the wasm client was bundled into /_astro/, and that no page refers
#      to a root asset that isn't hashed (it would silently revalidate on every load).
#   3. Precompresses every text/wasm asset to .br and .gz siblings, which the server's
#      ServeDir/ServeFile pick by Accept-Encoding.
#
# Usage: scripts/dist-web.sh [src=web] [out=target/web-dist]
# Needs: gzip, brotli.
set -euo pipefail

src=${1:-web}
out=${2:-target/web-dist}

[[ -f $src/index.html ]] || { echo "dist-web: $src is not built (run make web-release)" >&2; exit 1; }
command -v brotli >/dev/null || { echo "dist-web: brotli not found" >&2; exit 1; }

rm -rf "$out"
mkdir -p "$out"
(cd "$src" && find . -type f ! -name '*.br' ! -name '*.gz' -print) \
  | while read -r f; do mkdir -p "$out/$(dirname "$f")"; cp -p "$src/$f" "$out/$f"; done

ls "$out"/_astro/xtt_client_bg.*.wasm >/dev/null 2>&1 \
  || { echo "dist-web: no /_astro/xtt_client_bg.<hash>.wasm (is the wasm client bundled?)" >&2; exit 1; }

pages=$(cd "$out" && find . -maxdepth 1 -type f -name '*.html' | sed 's|^\./||' | LC_ALL=C sort)
# Guard: every root-relative CSS/JS/SVG/wasm reference must be a hashed /_astro/ file.
if stale=$(cd "$out" && grep -noE '(src|href)="/[^"]+\.(css|js|mjs|svg|wasm)"' $pages \
  | grep -vE '"/_astro/[^"/]+\.[A-Za-z0-9_-]{8,}\.[a-z]+"'); then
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

echo "dist-web: $out"
