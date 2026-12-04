// Monocart options for the e2e half of the TS coverage (`make ts-coverage`). Shared by the
// collecting fixture (specs/coverage.ts) and the global setup/teardown (coverage-global.ts).
//
// The pages are a source-mapped build (`make web-coverage`, XTT_COVERAGE=1 in
// frontend/astro.config.mjs). V8 reports byte ranges of the served /_astro/*.js chunks; the
// maps next to them unpack those into frontend/src/scripts/*.ts, and everything else in the
// chunks (the wasm-bindgen glue, Astro's inline helpers) is dropped.
import * as fs from 'node:fs';
import * as path from 'node:path';
import type { CoverageReportOptions } from 'monocart-coverage-reports';

export const ROOT = path.resolve(__dirname, '../..');
/** Raw V8 data (MCR's `raw` report), merged with vitest's by frontend/coverage-merge.mjs. */
export const OUT_DIR = path.join(ROOT, 'target/ts-coverage/e2e');
/** XTT_WASM_COVERAGE=1: one LLVM profile per page (scripts/wasm-coverage.sh reads them). */
export const PROFRAW_DIR = path.join(ROOT, 'target/wasm-coverage/profraw');

/** `…/src/scripts/auth.ts` (however the map spells it) → `frontend/src/scripts/auth.ts`. */
export function scriptPath(p: string): string {
  const i = p.replace(/\\/g, '/').indexOf('src/scripts/');
  return i < 0 ? p : 'frontend/' + p.slice(i);
}

export const coverageOptions: CoverageReportOptions = {
  name: 'xtt TS coverage (e2e)',
  outputDir: OUT_DIR,
  baseDir: ROOT,
  reports: ['raw', 'console-summary', 'lcovonly'],
  entryFilter: (e) => /\/_astro\/[^/]+\.js$/.test(e.url),
  sourceFilter: (p) => /(^|\/)src\/scripts\/[^/]+\.ts$/.test(p) && !p.endsWith('.d.ts'),
  sourcePath: (p) => scriptPath(p),
  // Read `http://host/_astro/x.js.map` from this checkout's web/ (what the e2e server
  // serves), so the report doesn't need the server once the tests are done.
  sourceMapResolver: async (url, fallback) => {
    const m = /\/(_astro\/[^/?#]+\.map)(?:[?#].*)?$/.exec(url);
    if (m) {
      const f = path.join(ROOT, 'web', m[1]);
      if (fs.existsSync(f)) return JSON.parse(fs.readFileSync(f, 'utf8'));
    }
    return fallback(url);
  },
};
