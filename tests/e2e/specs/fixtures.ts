import { test as base, expect, type Page, type BrowserContext, type APIRequestContext, type TestInfo } from '@playwright/test';
import { PNG } from 'pngjs';

export type ExportedElement = {
  id: unknown;
  kind: string;
  deleted: boolean;
  text?: string;
  transform?: { x: number; y: number; w: number; h: number; rotation: number };
  [k: string]: unknown;
};

/** Set in CI: a renderer that can't start (or a webgpu project without an adapter) fails instead of skipping. */
export const requireGpu = !!process.env.XTT_E2E_REQUIRE_GPU;

/** Unique board id per test. */
export function boardId(info: TestInfo): string {
  const slug = info.title.replace(/[^a-z0-9]+/gi, '-').toLowerCase().slice(0, 24);
  return `e2e-${info.project.name}-${slug}-${Date.now().toString(36)}${Math.random().toString(36).slice(2, 6)}`;
}

export async function prepContext(ctx: BrowserContext, name: string, info: TestInfo) {
  await ctx.addInitScript((n) => {
    try { localStorage.setItem('xtt:name', n); } catch {}
  }, name);
  if (info.project.name === 'webgl2') {
    // Belt and braces: make sure the client sees no WebGPU at all.
    await ctx.addInitScript(() => {
      try { Object.defineProperty(Navigator.prototype, 'gpu', { get: () => undefined, configurable: true }); } catch {}
    });
  }
}

/** Open /b/<id> and wait until the client reports boot ready (skips if no GPU backend in this env). */
export async function openBoard(page: Page, id: string) {
  const errors: string[] = [];
  page.on('pageerror', (e) => errors.push(String(e)));
  page.on('console', (m) => { if (m.type() === 'error') errors.push(m.text()); });
  await page.goto(`/b/${id}`);
  await waitForBoard(page, errors);
  (page as any).__errors = errors;
}

/** Wait until the board page already loaded in `page` is ready and online (skips if no GPU backend). */
export async function waitForBoard(page: Page, errors: string[] = []) {
  await page.waitForFunction(() => {
    const s = document.body?.dataset.boot;
    return s === 'ready' || s === 'failed';
  }, null, { timeout: 30_000 });
  const boot = await page.evaluate(() => document.body.dataset.boot);
  if (boot === 'failed') {
    const detail = await page.locator('#fatal-detail').textContent().catch(() => '');
    const why = `renderer could not start in this environment: ${detail} ${errors.join(' | ')}`;
    // CI sets XTT_E2E_REQUIRE_GPU so a broken GPU setup fails the run instead of skipping it.
    if (requireGpu) throw new Error(why);
    base.skip(true, why);
  }
  await expect(page.locator('#conn-status')).toHaveAttribute('data-state', 'online', { timeout: 15_000 });
}

export async function selectTool(page: Page, tool: string) {
  await page.locator(`#toolbar button[data-tool="${tool}"]`).click();
  await expect(page.locator(`#toolbar button[data-tool="${tool}"]`)).toHaveAttribute('aria-pressed', 'true');
}

export async function drag(page: Page, x1: number, y1: number, x2: number, y2: number, steps = 8) {
  await page.mouse.move(x1, y1);
  await page.mouse.down();
  await page.mouse.move(x2, y2, { steps });
  await page.mouse.up();
}

export async function drawRect(page: Page, x1: number, y1: number, x2: number, y2: number) {
  await selectTool(page, 'rectangle');
  await drag(page, x1, y1, x2, y2);
}

export async function exportBoard(request: APIRequestContext, id: string): Promise<ExportedElement[]> {
  const r = await request.get(`/api/boards/${id}/export`, { headers: { accept: 'application/json' } });
  expect(r.status(), 'export status').toBe(200);
  const body = await r.json();
  return (Array.isArray(body) ? body : body.elements) as ExportedElement[];
}

export const live = (els: ExportedElement[]) => els.filter((e) => !e.deleted);

/** Wait until the server export satisfies `pred`. */
export async function expectExport(request: APIRequestContext, id: string, pred: (els: ExportedElement[]) => boolean, msg: string) {
  await expect.poll(async () => pred(await exportBoard(request, id)), { message: msg, timeout: 10_000 }).toBe(true);
}

/** Count canvas pixels in a CSS-px rect that differ from the board background. */
export async function inkPixels(page: Page, x: number, y: number, w: number, h: number): Promise<number> {
  const buf = await page.screenshot({ clip: { x, y, width: w, height: h } });
  const png = PNG.sync.read(buf);
  // Background is the most common pixel in the clip's border row.
  const at = (i: number) => [png.data[i], png.data[i + 1], png.data[i + 2]];
  const bg = at(0);
  let n = 0;
  for (let i = 0; i < png.data.length; i += 4) {
    const p = at(i);
    if (Math.abs(p[0] - bg[0]) + Math.abs(p[1] - bg[1]) + Math.abs(p[2] - bg[2]) > 40) n++;
  }
  return n;
}

type Fixtures = {
  /** Two independent users (separate contexts = separate sessionStorage client ids). */
  alice: Page;
  bob: Page;
  aliceCtx: BrowserContext;
  bobCtx: BrowserContext;
  board: string;
};

export const test = base.extend<Fixtures>({
  board: async ({}, use, info) => { await use(boardId(info)); },
  aliceCtx: async ({ browser }, use, info) => {
    const ctx = await browser.newContext({ viewport: { width: 1280, height: 800 } });
    await prepContext(ctx, 'Alice', info);
    await use(ctx);
    await ctx.close();
  },
  bobCtx: async ({ browser, playwright, launchOptions, channel, headless }, use, info) => {
    // XTT_E2E_BROWSER_PER_USER: Bob gets his own browser (and GPU process) instead of a
    // second context in Alice's.
    const own = process.env.XTT_E2E_BROWSER_PER_USER ? await playwright.chromium.launch({ ...launchOptions, channel, headless }) : null;
    const ctx = await (own ?? browser).newContext({ viewport: { width: 1280, height: 800 } });
    await prepContext(ctx, 'Bob', info);
    await use(ctx);
    await ctx.close();
    await own?.close();
  },
  alice: async ({ aliceCtx }, use) => { await use(await aliceCtx.newPage()); },
  bob: async ({ bobCtx }, use) => { await use(await bobCtx.newPage()); },
});

export { expect };

export const TOOLS: Array<[tool: string, key: string]> = [
  ['select', 'v'], ['hand', 'h'], ['rectangle', 'r'], ['ellipse', 'o'], ['diamond', 'd'],
  ['line', 'l'], ['arrow', 'a'], ['pen', 'p'], ['text', 't'], ['sticky', 's'], ['eraser', 'e'],
];
