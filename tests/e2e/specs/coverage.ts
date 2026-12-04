// Coverage of what the pages run, collected from every Chromium page a test opens:
// - XTT_TS_COVERAGE=1 (`make ts-coverage`): V8 JS coverage of the page scripts
//   (frontend/src/scripts/*.ts), into the Monocart cache.
// - XTT_WASM_COVERAGE=1 (`make wasm-coverage`, nightly): the wasm client's LLVM profile,
//   from `window.__xttCoverage()` (crates/client/src/coverage.rs), saved as
//   target/wasm-coverage/profraw/*.profraw.
// Without either, these fixtures do nothing.
//
// Opting in: a spec gets it by using a `test` built on this one. fixtures.ts's `test` (and
// anything made from it with `.extend`) already is, so `import { test } from './fixtures'`
// is enough. A spec that wants plain Playwright fixtures can import `test` from here
// instead of '@playwright/test'. Specs on '@playwright/test' directly aren't measured.
//
// How: a worker fixture wraps `browser.newContext`, which Playwright's own `context`/`page`
// fixtures, `browser.newPage` and a spec's `browser.newContext()` all go through. Every page
// of such a context starts JS coverage when it opens; its coverage is taken just before the
// page or its context closes (or at the end of the test, for anything still open) and added
// to the Monocart cache. coverage-global.ts clears the cache first and writes the report
// after the run. Chromium only (V8): the webkit project is skipped.
//
// A wasm profile is per page load: it's saved at the same points as the JS coverage, and
// before `page.goto`/`page.reload`. A board page left by a click or a redirect is lost.
import * as fs from 'node:fs';
import * as path from 'node:path';
import { test as base, type Browser, type BrowserContext, type Page } from '@playwright/test';
import { CoverageReport } from 'monocart-coverage-reports';
import { coverageOptions, PROFRAW_DIR } from '../coverage-options';

export const TS_COVERAGE = process.env.XTT_TS_COVERAGE === '1';
export const WASM_COVERAGE = process.env.XTT_WASM_COVERAGE === '1';
let profraws = 0;

type Entry = Awaited<ReturnType<Page['coverage']['stopJSCoverage']>>[number];

class Collector {
  private started = new Map<Page, Promise<void>>();
  private contexts = new Set<BrowserContext>();
  private pending: Entry[] = [];

  /** Wrap `browser.newContext` so every context (and page) it makes is measured. */
  install(browser: Browser): () => void {
    const orig = browser.newContext;
    browser.newContext = async (...args: Parameters<Browser['newContext']>) => {
      const ctx = await orig.apply(browser, args);
      this.track(ctx);
      return ctx;
    };
    return () => { browser.newContext = orig; };
  }

  private track(ctx: BrowserContext) {
    this.contexts.add(ctx);
    ctx.on('page', (p) => { this.start(p); });
    ctx.on('close', () => this.contexts.delete(ctx));
    // Resolve `newPage()` only once coverage is on, so the first navigation is measured.
    const newPage = ctx.newPage;
    ctx.newPage = async () => {
      const p = await newPage.call(ctx);
      await this.start(p);
      return p;
    };
    const close = ctx.close;
    ctx.close = async (...args: Parameters<BrowserContext['close']>) => {
      await Promise.all(ctx.pages().map((p) => this.stop(p)));
      return close.apply(ctx, args);
    };
  }

  private start(p: Page): Promise<void> {
    let s = this.started.get(p);
    if (!s) {
      // Keep coverage across navigations (sign-in redirects, reloads).
      s = TS_COVERAGE ? p.coverage.startJSCoverage({ resetOnNavigation: false }).catch(() => {}) : Promise.resolve();
      this.started.set(p, s);
      const close = p.close;
      p.close = async (...args: Parameters<Page['close']>) => {
        await this.stop(p);
        return close.apply(p, args);
      };
      if (WASM_COVERAGE) {
        // The wasm instance dies with the document: save its profile before a test navigates.
        for (const m of ['goto', 'reload'] as const) {
          const orig = p[m] as (...a: unknown[]) => Promise<unknown>;
          (p as unknown as Record<string, unknown>)[m] = async (...args: unknown[]) => {
            await saveProfile(p);
            return orig.apply(p, args);
          };
        }
      }
    }
    return s;
  }

  private async stop(p: Page) {
    const s = this.started.get(p);
    if (!s) return;
    this.started.delete(p);
    await s;
    if (p.isClosed()) return;
    if (WASM_COVERAGE) await saveProfile(p);
    if (!TS_COVERAGE) return;
    try {
      const entries = await p.coverage.stopJSCoverage();
      this.pending.push(...entries.filter((e) => /\/_astro\/[^/]+\.js$/.test(e.url)));
    } catch { /* the page went away meanwhile */ }
  }

  /** End of a test: take what's still open and add it all to the cache. */
  async flush() {
    for (const ctx of [...this.contexts]) await Promise.all(ctx.pages().map((p) => this.stop(p)));
    if (!this.pending.length) return;
    const data = this.pending;
    this.pending = [];
    await new CoverageReport(coverageOptions).add(data);
  }
}

/** The wasm client's profile so far, if the page runs a coverage build of it. */
async function saveProfile(p: Page) {
  const b64 = await p.evaluate(() => {
    const dump = (window as unknown as { __xttCoverage?: () => Uint8Array }).__xttCoverage;
    if (!dump) return null;
    const b = dump();
    let s = '';
    for (let i = 0; i < b.length; i += 0x8000) s += String.fromCharCode(...b.subarray(i, i + 0x8000));
    return btoa(s);
  }).catch(() => null);
  if (!b64) return;
  fs.mkdirSync(PROFRAW_DIR, { recursive: true });
  fs.writeFileSync(path.join(PROFRAW_DIR, `${process.pid}-${++profraws}.profraw`), Buffer.from(b64, 'base64'));
}

/* V8 drops a document's coverage when the tab swaps renderer processes, and Chromium swaps
 * on plain same-site navigations so the old page can enter the back/forward cache. Keep each
 * tab in one process while measuring. Chromium honours only the last --disable-features, so
 * merge into the project's own (webgl2 disables WebGPU there). */
const KEEP_PROCESS = ['BackForwardCache', 'ProactivelySwapBrowsingInstance', 'RenderDocument'];
export function coverageArgs(args: readonly string[] = []): string[] {
  const out = [...args];
  const i = out.findIndex((a) => a.startsWith('--disable-features='));
  if (i < 0) out.push('--disable-features=' + KEEP_PROCESS.join(','));
  else out[i] += ',' + KEEP_PROCESS.join(',');
  return out;
}

export const test = base.extend<{ _tsCoverage: void }, { _tsCoverageWorker: Collector | null }>({
  launchOptions: [async ({ launchOptions, browserName }, use) => {
    if (!(TS_COVERAGE || WASM_COVERAGE) || browserName !== 'chromium') { await use(launchOptions); return; }
    await use({ ...launchOptions, args: coverageArgs(launchOptions.args) });
  }, { scope: 'worker' }],
  _tsCoverageWorker: [async ({ browser, browserName }, use) => {
    if (!(TS_COVERAGE || WASM_COVERAGE) || browserName !== 'chromium') { await use(null); return; }
    const c = new Collector();
    const uninstall = c.install(browser);
    await use(c);
    uninstall();
  }, { scope: 'worker', auto: true }],
  // Set up before (so torn down after) the test's own context/page fixtures.
  _tsCoverage: [async ({ _tsCoverageWorker }, use) => {
    await use();
    await _tsCoverageWorker?.flush();
  }, { auto: true }],
});
