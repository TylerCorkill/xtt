// What the phase 2 finish-line specs share: signing in, placing from the shapes panel, and
// the pictures of a board (PNG export, thumbnail, each person's own copy).
import { PNG } from 'pngjs';
import * as fs from 'node:fs';
import { expect, selectTool, exportBoard, live, type Page, type ExportedElement } from './fixtures';
import type { APIRequestContext, TestInfo } from '@playwright/test';

export async function signIn(page: Page, name: string, next: string) {
  await page.goto(`/login?next=${encodeURIComponent(next)}`);
  await expect(page.locator('#login-providers')).toBeVisible();
  await page.locator('#login-dev-name').fill(name);
  await page.locator('#login-dev button[type=submit]').click();
  await page.waitForURL((u) => u.pathname === next);
}

/** A dev user of this run's own. */
export const userName = (who: string, info: TestInfo) => `${who} ${info.project.name} ${Date.now().toString(36)}`;

/** Ready, online, and with the WebGL2 notice out of the way. */
export async function ready(page: Page) {
  await expect(page.locator('body')).toHaveAttribute('data-boot', 'ready', { timeout: 30_000 });
  await expect(page.locator('#conn-status')).toHaveAttribute('data-state', 'online');
  await expect(page.locator('#btn-insert')).toBeEnabled();
  await page.evaluate(() => document.querySelector('#notice-fallback')?.setAttribute('hidden', ''));
}

export const panel = (page: Page) => page.getByRole('dialog', { name: 'Insert a shape' });
export const tile = (page: Page, name: string) =>
  panel(page).getByRole('grid', { name: 'Flowchart' }).getByRole('button', { name, exact: true });

/** Place `name` with its centre at (x, y): "/" there, then click its tile. */
export async function placeAt(page: Page, name: string, x: number, y: number) {
  await page.mouse.move(x, y);
  await page.keyboard.press('/');
  await tile(page, name).click();
  await expect(panel(page)).toBeHidden();
}

/** Type a label for the one selected element, with the keyboard. */
export async function labelSelected(page: Page, text: string) {
  await page.keyboard.press('Enter');
  const editor = page.locator('textarea#text-editor');
  await expect(editor).toBeVisible();
  await page.keyboard.type(text);
  await page.keyboard.press('Escape');
  await expect(editor).toBeHidden();
}

export type Box = { x: number; y: number; w: number; h: number; rotation: number };
export type El = ExportedElement & {
  shape?: string;
  transform: Box;
  points: { x: number; y: number }[];
  routing?: string;
  bindings?: { start: unknown; end: unknown };
  arrowheads?: { start: string; end: string };
  anchors?: unknown;
};

export const elements = async (request: APIRequestContext, board: string) =>
  live(await exportBoard(request, board)) as El[];
export const centre = (e: El) => ({ x: e.transform.x + e.transform.w / 2, y: e.transform.y + e.transform.h / 2 });
export const pathOf = (e: El) => e.points.map((p) => ({ x: e.transform.x + p.x, y: e.transform.y + p.y }));

/** Frames for the app to take what was just sent to it. */
export const settle = (page: Page) =>
  page.evaluate(() => new Promise((done) => requestAnimationFrame(() => requestAnimationFrame(done))));

/** This person's own copy of the board: select all, copy, deselect. */
export async function ownCopy(page: Page): Promise<El[]> {
  await selectTool(page, 'select');
  await page.keyboard.press('ControlOrMeta+a');
  await settle(page);
  const text = await page.evaluate(() => {
    const clipboardData = new DataTransfer();
    document.dispatchEvent(new ClipboardEvent('copy', { clipboardData, bubbles: true, cancelable: true }));
    return clipboardData.getData('text/plain');
  });
  await page.keyboard.press('Escape');
  return text ? (JSON.parse(text).elements as El[]) : [];
}

const FIELDS = [
  'id', 'kind', 'shape', 'text', 'transform', 'points', 'bindings', 'arrowheads', 'routing', 'waypoints', 'anchors',
] as const;

/** Each element's stored fields, numbers at the precision they are stored in, in id order. */
function stored(els: El[]) {
  const round = (v: unknown): unknown =>
    typeof v === 'number' ? Math.fround(v)
    : Array.isArray(v) ? v.map(round)
    : v && typeof v === 'object' ? Object.fromEntries(Object.entries(v).map(([k, x]) => [k, round(x)]))
    : v;
  return els.map((e) => Object.fromEntries(FIELDS.map((f) => [f, round((e as Record<string, unknown>)[f] ?? '')])))
    .sort((a, b) => (JSON.stringify(a.id) < JSON.stringify(b.id) ? -1 : 1));
}

/** The server's board once it has everything this person's own copy has. An edit reaches the
 * server a frame or more after the gesture, and a drag is sent as it goes, so an element being
 * there doesn't say its last state is. Leaves the select tool on and nothing selected. */
export async function saved(page: Page, request: APIRequestContext, board: string): Promise<El[]> {
  let server: El[] = [];
  await expect(async () => {
    const own = await ownCopy(page);
    server = await elements(request, board);
    expect(stored(server)).toEqual(stored(own));
  }).toPass({ timeout: 10_000 });
  return server;
}

/** The downloaded "Export as PNG" of the whole board (nothing must be selected). */
export async function exportPng(page: Page, info: TestInfo, name: string): Promise<PNG> {
  const download = page.waitForEvent('download');
  await page.locator('.bottomright [data-action="export-png"]').click();
  const file = info.outputPath(`${name}.png`);
  await (await download).saveAs(file);
  await info.attach(`${name}.png`, { path: file, contentType: 'image/png' });
  return PNG.sync.read(fs.readFileSync(file));
}

export async function thumbnail(request: APIRequestContext, board: string, info: TestInfo, name: string) {
  const r = await request.get(`/api/boards/${board}/thumbnail`);
  expect(r.status(), 'thumbnail status').toBe(200);
  const svg = await r.text();
  const file = info.outputPath(`${name}.svg`);
  fs.writeFileSync(file, svg);
  await info.attach(`${name}.svg`, { path: file, contentType: 'image/svg+xml' });
  return svg;
}

/** Pixels of a light-theme export that aren't its background, in a box of world coordinates.
 * The export is 2x and centred on the content. */
export function pngInk(png: PNG, content: Box, box: { x: number; y: number; w: number; h: number }) {
  const cx = content.x + content.w / 2, cy = content.y + content.h / 2;
  const toX = (x: number) => Math.round(png.width / 2 + (x - cx) * 2);
  const toY = (y: number) => Math.round(png.height / 2 + (y - cy) * 2);
  let n = 0;
  for (let y = Math.max(0, toY(box.y)); y < Math.min(png.height, toY(box.y + box.h)); y++) {
    for (let x = Math.max(0, toX(box.x)); x < Math.min(png.width, toX(box.x + box.w)); x++) {
      const i = (y * png.width + x) * 4;
      const d = Math.abs(png.data[i] - png.data[0]) + Math.abs(png.data[i + 1] - png.data[1]) + Math.abs(png.data[i + 2] - png.data[2]);
      if (png.data[i + 3] > 0 && d > 40) n++;
    }
  }
  return n;
}

/** The box around every element, turned ones included (arrow labels beside their lines not). */
export function contentBox(els: El[]): Box {
  const pts = els.flatMap((e) => {
    const { x, y, w, h, rotation } = e.transform;
    const [c, s] = [Math.cos(rotation), Math.sin(rotation)];
    return [[-w, -h], [w, -h], [w, h], [-w, h]].map(([dx, dy]) => ({
      x: x + w / 2 + (dx * c - dy * s) / 2, y: y + h / 2 + (dx * s + dy * c) / 2,
    }));
  });
  const xs = pts.map((p) => p.x), ys = pts.map((p) => p.y);
  const [x, y] = [Math.min(...xs), Math.min(...ys)];
  return { x, y, w: Math.max(...xs) - x, h: Math.max(...ys) - y, rotation: 0 };
}

/** The first point of every `<path>` of a thumbnail, in board coordinates. */
export const pathStarts = (svg: string) =>
  [...svg.matchAll(/<path d="M(-?[\d.]+) (-?[\d.]+)/g)].map((m) => ({ x: Number(m[1]), y: Number(m[2]) }));

/** The text of a thumbnail, one string per `<text>`, its lines joined by spaces. */
export const svgTexts = (svg: string) =>
  [...svg.matchAll(/<text [^>]*>(.*?)<\/text>/g)].map((m) =>
    [...m[1].matchAll(/<tspan [^>]*>(.*?)<\/tspan>/g)].map((t) => t[1]).join(' '));

/** Drag the panel's search result `id` onto the board, its centre at (x, y). The panel opens
 * beside a pointer well away from there, so it doesn't cover the drop. */
export async function dragShape(page: Page, query: string, id: string, x: number, y: number) {
  // A style panel about to go after a deselect would otherwise be under the parked pointer, and
  // the shapes panel would open over the board's middle instead of beside it.
  await settle(page);
  await page.mouse.move(x < 420 ? 1260 : 20, 100);
  await page.keyboard.press('/');
  await page.locator('#shapes-search').fill(query);
  const tile = page.locator(`#shapes-results [data-shape="${id}"]`);
  await tile.scrollIntoViewIfNeeded();
  const box = (await tile.boundingBox())!;
  await page.mouse.move(box.x + 24, box.y + box.height / 2);
  await page.mouse.down();
  await page.mouse.move(x, y, { steps: 10 });
  await page.mouse.up();
  await expect(panel(page)).toBeHidden();
}

/** A text of its own, its top left near (x, y). */
export async function typeAt(page: Page, x: number, y: number, text: string) {
  await selectTool(page, 'text');
  await page.mouse.click(x, y);
  const editor = page.locator('textarea#text-editor');
  await expect(editor).toBeVisible();
  await page.keyboard.type(text);
  await page.keyboard.press('Escape');
  await expect(editor).toBeHidden();
  await page.keyboard.press('Escape');
}

/** Light and dark screenshots, the PNG exports of both and the thumbnail, as attachments. */
export async function pictures(page: Page, request: APIRequestContext, board: string, info: TestInfo, name: string) {
  await selectTool(page, 'select');
  await page.keyboard.press('Escape');
  const out: { light?: PNG; svg?: string } = {};
  for (const scheme of ['light', 'dark'] as const) {
    await page.emulateMedia({ colorScheme: scheme });
    await expect(page.locator('html')).toHaveAttribute('data-theme', scheme);
    await settle(page);
    await page.screenshot({ path: info.outputPath(`${name}-${scheme}.png`) });
    const png = await exportPng(page, info, `${name}-export-${scheme}`);
    if (scheme === 'light') out.light = png;
  }
  await page.emulateMedia({ colorScheme: 'light' });
  out.svg = await thumbnail(request, board, info, `${name}-thumbnail`);
  return out as { light: PNG; svg: string };
}
