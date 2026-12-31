// The finish line of the process and wireframe pack (XTT-36): an order process and a login
// screen, built with the shapes panel and arrows, then checked through the board export after
// a reload, in the PNG export and in the board's thumbnail. And the help dialog's Shapes group.
import { test, expect, drag, prepContext, selectTool, type Page } from './fixtures';
import {
  signIn, userName, ready, elements, dragShape, labelSelected, settle, pictures, pathOf, contentBox, pngInk,
  centre, type El,
} from './finish-helpers';
import type { TestInfo } from '@playwright/test';

test.describe.configure({ timeout: 120_000 });

async function open(page: Page, board: string, info: TestInfo) {
  await prepContext(page.context(), 'Ada', info);
  await signIn(page, userName('Owner', info), `/b/${board}`);
  await ready(page);
}

/** The elements once there are `n`. */
async function count(page: Page, board: string, n: number) {
  await expect.poll(async () => (await elements(page.request, board)).length).toBe(n);
  return elements(page.request, board);
}

/** Drop a shape with its centre at (x, y), and leave it selected. */
async function place(page: Page, board: string, n: number, query: string, id: string, x: number, y: number) {
  await dragShape(page, query, id, x, y);
  const all = await count(page, board, n);
  expect(all.some((e) => e.shape === id)).toBe(true);
}

/** Drag the selected shape's bottom right handle, its top left staying put, to make it `w` x `h`. */
async function resizeLast(page: Page, board: string, id: string, w: number, h: number) {
  const before = (await elements(page.request, board)).filter((e) => e.shape === id).at(-1)!;
  const { x, y } = before.transform;
  await drag(page, x + before.transform.w, y + before.transform.h, x + w, y + h);
  await expect
    .poll(async () => (await elements(page.request, board)).some((e) => e.shape === id && Math.abs(e.transform.w - w) < 8 && Math.abs(e.transform.h - h) < 8))
    .toBe(true);
}

/** Replace the selected element's text, which may have several lines. */
async function retypeSelected(page: Page, text: string) {
  await page.keyboard.press('Enter');
  const editor = page.locator('textarea#text-editor');
  await expect(editor).toBeVisible();
  await editor.fill(text);
  await page.keyboard.press('Escape');
  await expect(editor).toBeHidden();
}

const tally = (els: El[]) =>
  els.map((e) => `${e.shape || e.kind}|${e.text ?? ''}`).sort();

/** Ink in every shape's box in the PNG; every label and every drawing in the thumbnail. */
async function checkPictures(page: Page, board: string, info: TestInfo, name: string, labels: string[]) {
  const all = await elements(page.request, board);
  const { light, svg } = await pictures(page, page.request, board, info, name);
  const content = contentBox(all);
  for (const el of all.filter((e) => e.kind === 'Shape')) {
    expect(pngInk(light, content, el.transform), `${el.shape} "${el.text}" in the PNG`).toBeGreaterThan(20);
  }
  // A field's lines are `<text>`s of their own, without a `<tspan>`.
  const texts = [...svg.matchAll(/<text [^>]*>(.*?)<\/text>/g)].map((m) => m[1].replace(/<[^>]*>/g, ' ').replace(/\s+/g, ' ').trim()).join(' | ');
  for (const label of labels) expect(texts, 'thumbnail labels').toContain(label);
  expect(svg.match(/<path /g)!.length).toBeGreaterThanOrEqual(all.length);
}

/** The export is the same after a reload. */
async function reloaded(page: Page, board: string) {
  const state = async () =>
    (await elements(page.request, board)).map((e) => JSON.stringify([e.id, e.kind, e.shape, e.text, e.transform, e.points, e.bindings])).sort();
  const before = await state();
  await page.reload();
  await ready(page);
  await settle(page);
  expect(await state()).toEqual(before);
}

/** Whether a segment of `path` runs through the inside of `el`'s box. */
function crosses(path: { x: number; y: number }[], el: El) {
  const { x, y, w, h } = el.transform;
  for (let s = 1; s < path.length; s++) {
    for (let t = 0; t <= 1; t += 0.01) {
      const p = { x: path[s - 1].x + (path[s].x - path[s - 1].x) * t, y: path[s - 1].y + (path[s].y - path[s - 1].y) * t };
      if (p.x > x + 1 && p.x < x + w - 1 && p.y > y + 1 && p.y < y + h - 1) return true;
    }
  }
  return false;
}

test('the order process', async ({ page, board }, info) => {
  await open(page, board, info);
  await place(page, board, 1, 'Pool', 'bp.pool', 540, 360);
  await resizeLast(page, board, 'bp.pool', 920, 280);
  await retypeSelected(page, 'Orders');
  await page.keyboard.press('Escape');
  for (const [i, [name, y]] of ([['Sales', 300], ['Warehouse', 440]] as const).entries()) {
    await place(page, board, 2 + i, 'Lane', 'bp.lane', 562, y);
    await resizeLast(page, board, 'bp.lane', 876, 140);
    await retypeSelected(page, name);
    await page.keyboard.press('Escape');
  }

  const nodes = [
    ['Order in', 'Start event', 'bp.start', 430, 310], ['Check stock', 'Task', 'bp.task', 570, 310],
    ['', 'Exclusive gateway', 'bp.exclusive', 750, 310], ['Refund', 'Task', 'bp.task', 930, 310],
    ['Refunded', 'End event', 'bp.end', 1110, 310], ['Pick items', 'Task', 'bp.task', 930, 440],
    ['Done', 'End event', 'bp.end', 1110, 440],
  ] as const;
  for (const [i, [label, query, id, x, y]] of nodes.entries()) {
    await place(page, board, 4 + i, query, id, x, y);
    if (label) await labelSelected(page, label);
    await page.keyboard.press('Escape');
  }

  // Start, check stock, gateway; then each branch.
  const links = [[0, 1], [1, 2], [2, 3], [3, 4], [2, 5], [5, 6]] as const;
  for (const [i, [from, to]] of links.entries()) {
    await selectTool(page, 'arrow');
    await drag(page, nodes[from][3], nodes[from][4], nodes[to][3], nodes[to][4]);
    await count(page, board, 11 + i);
    await page.keyboard.press('Escape');
  }
  await settle(page);

  const all = await elements(page.request, board);
  const expected = [
    'bp.pool|Orders', 'bp.lane|Sales', 'bp.lane|Warehouse', 'bp.exclusive|',
    ...nodes.filter((n) => n[0]).map((n) => `${n[2]}|${n[0]}`), ...links.map(() => 'Arrow|'),
  ].sort();
  expect(tally(all)).toEqual(expected);
  const ordinary = all.filter((e) => e.kind === 'Shape' && !['bp.pool', 'bp.lane'].includes(e.shape!));
  const node = (i: number) => ordinary.find((e) => Math.hypot(centre(e).x - nodes[i][3], centre(e).y - nodes[i][4]) < 12)!;
  for (const [i, arrow] of all.filter((e) => e.kind === 'Arrow').entries()) {
    const ends = [JSON.stringify((arrow.bindings as any).start), JSON.stringify((arrow.bindings as any).end)];
    const link = links.find(([a, b]) => ends[0] === JSON.stringify(node(a).id) && ends[1] === JSON.stringify(node(b).id));
    expect(link, `arrow ${i} joins two of the process's steps`).toBeTruthy();
    // Straight, or with one bend: it runs through the lanes and the pool.
    expect(pathOf(arrow).length, `arrow ${i}`).toBeLessThanOrEqual(3);
    for (const el of ordinary) {
      if (ends.includes(JSON.stringify(el.id))) continue;
      expect(crosses(pathOf(arrow), el), `arrow ${i} crosses ${el.shape} ${el.text}`).toBe(false);
    }
  }
  await reloaded(page, board);
  await checkPictures(page, board, info, 'order', ['Orders', 'Sales', 'Warehouse', 'Order in', 'Check stock', 'Refund', 'Refunded', 'Pick items', 'Done']);
});

test('the login screen', async ({ page, board }, info) => {
  await open(page, board, info);
  await place(page, board, 1, 'Window', 'bp.window', 556, 210);
  await resizeLast(page, board, 'bp.window', 320, 420);
  await retypeSelected(page, 'Sign in');
  await page.keyboard.press('Escape');
  const parts = [
    ['Text input', 'bp.input', 640, 250, 'Email\nyou@example.com'],
    ['Text input', 'bp.input', 640, 340, 'Password\n••••••••'],
    ['Checkbox', 'bp.checkbox', 640, 420, ''],
    ['Button', 'bp.button', 640, 500, 'Continue'],
  ] as const;
  for (const [i, [query, id, x, y, text]] of parts.entries()) {
    await place(page, board, 2 + i, query, id, x, y);
    if (text) await retypeSelected(page, text);
    await page.keyboard.press('Escape');
  }
  await settle(page);
  expect(tally(await elements(page.request, board))).toEqual(
    [
      'bp.window|Sign in', 'bp.input|Email\nyou@example.com', 'bp.input|Password\n••••••••',
      'bp.checkbox|Remember me', 'bp.button|Continue',
    ].sort(),
  );
  await reloaded(page, board);
  await checkPictures(page, board, info, 'login', ['Sign in', 'Email', 'you@example.com', 'Password', 'Remember me', 'Continue']);
});

test('the help dialog lists the keys for shapes', async ({ page, board }, info) => {
  await prepContext(page.context(), 'Ada', info);
  await page.goto(`/b/${board}`);
  await ready(page);
  await page.keyboard.press('?');
  const help = page.locator('#help-dialog');
  await expect(help).toBeVisible();
  const group = help.locator('h3:text-is("Shapes") + dl');
  for (const key of ['Insert a shape', 'Move between shapes and packs', 'Place shape / open or close pack', 'Clear search / close']) {
    await expect(group.locator('dt', { hasText: key })).toHaveCount(1);
  }
  await expect(group.locator('dt:has-text("Insert a shape") + dd kbd')).toHaveText('/');
});
