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

// ─────────────── editing / style / arrows / text helpers (#74) ───────────────

export type Pt = { x: number; y: number };

/** Live elements of one kind, in export order. */
export const ofKind = (els: ExportedElement[], kind: string) => live(els).filter((e) => e.kind === kind);

/** Poll the export until `pred` holds and return that export. */
export async function waitExport(
  request: APIRequestContext,
  id: string,
  pred: (els: ExportedElement[]) => boolean,
  msg: string,
): Promise<ExportedElement[]> {
  let last: ExportedElement[] = [];
  await expect.poll(async () => pred((last = await exportBoard(request, id))), { message: msg, timeout: 10_000 }).toBe(true);
  return last;
}

/**
 * Wait until the export has exactly `boxes.length` live elements and each box `[x, y, w, h]`
 * (world = screen px on a fresh board) matches one of them within 1.5px. Shapes are streamed
 * while they're drawn, so an element can be on the server before its final size is.
 */
export async function waitBoxes(request: APIRequestContext, id: string, boxes: Array<[number, number, number, number]>, msg = 'drawn') {
  const near = (a: number, b: number) => Math.abs(a - b) <= 1.5;
  return waitExport(request, id, (els) => {
    const l = live(els);
    return l.length === boxes.length && boxes.every(([x, y, w, h]) => l.some((e) => {
      const t = e.transform!;
      return near(t.x, x) && near(t.y, y) && near(t.w, w) && near(t.h, h);
    }));
  }, msg);
}

/** Live elements bottom to top (z key, ties by id: `xtt_doc::paint_cmp`). */
export function paintOrder(els: ExportedElement[]): ExportedElement[] {
  const key = (e: ExportedElement) => [String(e.z ?? ''), String(e.id)];
  return [...live(els)].sort((a, b) => {
    const [za, ia] = key(a);
    const [zb, ib] = key(b);
    return za < zb ? -1 : za > zb ? 1 : ia < ib ? -1 : ia > ib ? 1 : 0;
  });
}

/** `#rrggbbaa` (a style-panel `data-value`) → the exported `Color` array. */
export function rgba(hex: string): number[] {
  const h = hex.replace('#', '');
  return [0, 2, 4, 6].map((i) => parseInt(h.slice(i, i + 2), 16));
}

/** Absolute (world) points of an unrotated path element (line, arrow, pen). */
export function absPoints(e: ExportedElement): Pt[] {
  const t = e.transform!;
  return (e.points as Pt[]).map((p) => ({ x: t.x + p.x, y: t.y + p.y }));
}

/** Distance from `p` to the element's unrotated box (0 inside). */
export function distToBox(e: ExportedElement, p: Pt): number {
  const t = e.transform!;
  const dx = Math.max(t.x - p.x, 0, p.x - (t.x + t.w));
  const dy = Math.max(t.y - p.y, 0, p.y - (t.y + t.h));
  return Math.hypot(dx, dy);
}

/** Click with Shift held (select tool: toggles the element in the selection). */
export async function shiftClick(page: Page, x: number, y: number) {
  await page.keyboard.down('Shift');
  await page.mouse.click(x, y);
  await page.keyboard.up('Shift');
}

/** Right-click at (x, y) and pick `#context-menu [data-action=<action>]`. */
export async function contextAction(page: Page, x: number, y: number, action: string) {
  await page.mouse.click(x, y, { button: 'right' });
  const item = page.locator(`#context-menu [data-action="${action}"]`);
  await expect(item).toBeVisible();
  await expect(item).toBeEnabled();
  await item.click();
  await expect(page.locator('#context-menu')).toBeHidden();
}

/** Click a visible style-panel control `button[data-style=<style>][data-value=<value>]`. */
export async function pickStyle(page: Page, style: string, value: string) {
  const b = page.locator(`#style-panel button[data-style="${style}"][data-value="${value}"]:visible`);
  await b.click();
  await expect(b).toHaveAttribute('aria-pressed', 'true');
}

/** Set `#style-opacity` (a range input, which `fill` refuses) and fire its `input` event. */
export async function setOpacity(page: Page, value: number) {
  await page.locator('#style-opacity').evaluate((el, v) => {
    (el as HTMLInputElement).value = String(v);
    el.dispatchEvent(new Event('input', { bubbles: true }));
  }, value);
}

/** The style panel's pressed values (visible swatches only) and opacity, from the DOM contract. */
export async function panelState(page: Page) {
  return page.locator('#style-panel').evaluate((panel) => {
    const pressed = (s: string) =>
      [...panel.querySelectorAll(`button[data-style="${s}"][aria-pressed="true"]`)]
        .filter((b) => !(b as HTMLElement).hidden)
        .map((b) => b.getAttribute('data-value'));
    return {
      stroke: pressed('stroke'),
      fill: pressed('fill'),
      width: pressed('width'),
      dash: pressed('dash'),
      font: pressed('font'),
      opacity: (panel.querySelector('#style-opacity') as HTMLInputElement).value,
    };
  });
}
