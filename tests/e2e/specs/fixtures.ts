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
    base.skip(true, `renderer could not start in this environment: ${detail} ${errors.join(' | ')}`);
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
  bobCtx: async ({ browser }, use, info) => {
    const ctx = await browser.newContext({ viewport: { width: 1280, height: 800 } });
    await prepContext(ctx, 'Bob', info);
    await use(ctx);
    await ctx.close();
  },
  alice: async ({ aliceCtx }, use) => { await use(await aliceCtx.newPage()); },
  bob: async ({ bobCtx }, use) => { await use(await bobCtx.newPage()); },
});

export { expect };

export const TOOLS: Array<[tool: string, key: string]> = [
  ['select', 'v'], ['hand', 'h'], ['rectangle', 'r'], ['ellipse', 'o'], ['diamond', 'd'],
  ['line', 'l'], ['arrow', 'a'], ['pen', 'p'], ['text', 't'], ['sticky', 's'], ['eraser', 'e'],
];

// ---- #76: export / theme / viewport / a11y helpers ----------------------------------------

export type { Page, Browser, BrowserContext, TestInfo } from '@playwright/test';

export type Rgba = [number, number, number, number];
export type Img = { width: number; height: number; data: Buffer | Uint8Array };

/** Decode a PNG (a screenshot or an export). */
export const readPng = (buf: Buffer): Img => PNG.sync.read(buf);

export function pixel(img: Img, x: number, y: number): Rgba {
  const i = (img.width * Math.round(y) + Math.round(x)) * 4;
  return [img.data[i], img.data[i + 1], img.data[i + 2], img.data[i + 3]];
}

/** Sum of the absolute RGB differences. */
export const rgbDist = (a: ArrayLike<number>, b: ArrayLike<number>) =>
  Math.abs(a[0] - b[0]) + Math.abs(a[1] - b[1]) + Math.abs(a[2] - b[2]);

/** Relative luminance-ish (0..255) of an RGB triple. */
export const luma = (p: ArrayLike<number>) => 0.2126 * p[0] + 0.7152 * p[1] + 0.0722 * p[2];

/** Pixels farther than `tol` from `bg` (RGB sum) in `img`. */
export function countInk(img: Img, bg: ArrayLike<number>, tol = 40): number {
  let n = 0;
  for (let i = 0; i < img.data.length; i += 4) if (rgbDist([img.data[i], img.data[i + 1], img.data[i + 2]], bg) > tol) n++;
  return n;
}

/** Bounding box of the pixels farther than `tol` from `bg`, or null if there are none. */
export function inkBox(img: Img, bg: ArrayLike<number>, tol = 40): { x0: number; y0: number; x1: number; y1: number } | null {
  let x0 = Infinity, y0 = Infinity, x1 = -1, y1 = -1;
  for (let y = 0; y < img.height; y++) {
    for (let x = 0; x < img.width; x++) {
      const i = (y * img.width + x) * 4;
      if (rgbDist([img.data[i], img.data[i + 1], img.data[i + 2]], bg) > tol) {
        x0 = Math.min(x0, x); y0 = Math.min(y0, y); x1 = Math.max(x1, x); y1 = Math.max(y1, y);
      }
    }
  }
  return x1 < 0 ? null : { x0, y0, x1, y1 };
}

/** Box-filter an image down by an integer factor (alpha-weighted against `bg` when not opaque). */
export function downscale(img: Img, f: number): Img {
  const w = Math.floor(img.width / f), h = Math.floor(img.height / f);
  const out = new Uint8Array(w * h * 4);
  for (let y = 0; y < h; y++) {
    for (let x = 0; x < w; x++) {
      const acc = [0, 0, 0, 0];
      for (let dy = 0; dy < f; dy++) {
        for (let dx = 0; dx < f; dx++) {
          const i = ((y * f + dy) * img.width + x * f + dx) * 4;
          for (let c = 0; c < 4; c++) acc[c] += img.data[i + c];
        }
      }
      const o = (y * w + x) * 4;
      for (let c = 0; c < 4; c++) out[o + c] = Math.round(acc[c] / (f * f));
    }
  }
  return { width: w, height: h, data: out };
}

/** Run the board page's PNG export (Mod+Shift+E) and return the downloaded PNG. */
export async function exportPng(page: Page): Promise<Buffer> {
  const [download] = await Promise.all([
    page.waitForEvent('download'),
    page.locator('#board').focus().then(() => page.keyboard.press('ControlOrMeta+Shift+E')),
  ]);
  expect(download.suggestedFilename()).toMatch(/\.png$/);
  const stream = await download.createReadStream();
  const chunks: Buffer[] = [];
  for await (const c of stream) chunks.push(c as Buffer);
  return Buffer.concat(chunks);
}

/** Clear the selection (Escape until the style panel, shown for a selection, goes away). */
export async function deselect(page: Page) {
  await expect(async () => {
    await page.keyboard.press('Escape');
    await expect(page.locator('#style-panel')).toBeHidden({ timeout: 500 });
  }).toPass();
}

/** Sign `page`'s context in with dev login (`POST /auth/dev`). Skips when it's off. */
export async function devSignIn(page: Page, name: string) {
  const cfg = await (await page.request.get('/api/auth/config')).json();
  base.skip(!cfg.enabled_providers.includes('dev'), 'server was started without XTT_DEV_LOGIN=1');
  const origin = new URL(page.url() === 'about:blank' ? (base.info().project.use.baseURL ?? '') : page.url()).origin;
  const r = await page.request.post('/auth/dev', { data: { name }, headers: { origin } });
  expect(r.ok(), `dev sign-in: ${r.status()}`).toBe(true);
}

/** Like `test`, with `me`: the built-in `page`, so `test.use({ viewport, deviceScaleFactor,
 *  colorScheme })` applies, prepared like the other users (name, no WebGPU under webgl2). */
export const pageTest = base.extend<{ me: Page; board: string }>({
  board: async ({}, use, info) => { await use(boardId(info)); },
  me: async ({ page, context }, use, info) => {
    await prepContext(context, 'Alice', info);
    await use(page);
  },
});
// ---- end #76 -----------------------------------------------------------------------------
