// Static build of the xtt pages into ../web, which the Rust server serves (XTT_WEB_DIR).
// No SSR: the axum server is the only server. See CLAUDE.md.
//
// - `build.format: 'file'` emits login.html, account.html, … at the top level, the names
//   the server's `/login`, `/account`, `/boards`, `/i/{token}` routes serve
//   (crates/server/src/http.rs).
// - Every CSS/JS/wasm/SVG file goes to /_astro/<name>.<content hash>.<ext>, which the
//   server marks `Cache-Control: immutable` (`http::is_hashed_asset`). The wasm client is
//   bundled too: src/pkg (wasm-pack's output) is imported by the board page, and Vite
//   rewrites wasm-bindgen's `new URL('xtt_client_bg.wasm', import.meta.url)` to the hashed
//   file.
// - XTT_COVERAGE=1 (`make web-coverage`) adds source maps (`x.<hash>.js.map` next to each
//   chunk) and leaves the JS unminified, so the Playwright V8 coverage maps back to
//   src/scripts/*.ts line by line. The shipped build (`make web`, `make web-release`,
//   `make dist`) is unchanged.
import { defineConfig } from 'astro/config';

const coverage = process.env.XTT_COVERAGE === '1';

export default defineConfig({
  outDir: '../web',
  build: { format: 'file' },
  // Unset `site`/`base`: pages and assets are served from the root.
  devToolbar: { enabled: false },
  vite: {
    build: {
      // The board page needs WebGPU or WebGL2 anyway. Keep CSS untouched: style.css uses
      // oklch() and color-mix(), which must not be lowered to sRGB hex.
      target: 'es2022',
      cssTarget: ['chrome111', 'edge111', 'firefox113', 'safari16.4'],
      // The dev wasm build is large; it is an asset, not a chunk to split.
      chunkSizeWarningLimit: 4096,
      // Coverage builds: maps, and no minifying, which would fold lines together.
      ...(coverage ? { sourcemap: true, minify: false } : {}),
    },
  },
});
