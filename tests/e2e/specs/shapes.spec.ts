// The shapes panel (XTT-29, 39, 40, 41, 43, 48): "/" and Insert shape, search, Recent,
// drag onto the board, phones and touch, keyboard and screen reader.
import { test, expect, boardId, prepContext, exportBoard, live, selectTool } from './fixtures';
import type { APIRequestContext, Locator, Page } from '@playwright/test';

async function board(page: Page, path?: string) {
  const id = boardId(test.info());
  await prepContext(page.context(), 'Ada', test.info());
  await page.goto(path ?? `/b/${id}`);
  await ready(page);
  return id;
}
async function ready(page: Page) {
  await expect(page.locator('body')).toHaveAttribute('data-boot', 'ready');
  await expect(page.locator('#conn-status')).toHaveAttribute('data-state', 'online');
  await expect(page.locator('#btn-insert')).toBeEnabled();
  await page.evaluate(() => document.querySelector('#notice-fallback')?.setAttribute('hidden', ''));
}

const button = (page: Page) => page.locator('#btn-insert');
const panel = (page: Page) => page.getByRole('dialog', { name: 'Insert a shape' });
const search = (page: Page) => page.getByRole('combobox', { name: 'Search shapes' });
const grid = (page: Page, name: string) => panel(page).getByRole('grid', { name });
const flow = (page: Page) => grid(page, 'Flowchart');
const tile = (page: Page, name: string) => flow(page).getByRole('button', { name, exact: true });
const head = (page: Page) => panel(page).getByRole('button', { name: /^Flowchart/ });
const hint = (page: Page) => page.locator('#shapes-hint');
const status = (page: Page) => page.locator('#sr-status');
const tool = (page: Page) => page.locator('body');

type Shape = { shape: string; transform: { x: number; y: number; w: number; h: number } };
async function shapes(request: APIRequestContext, id: string): Promise<Shape[]> {
  return live(await exportBoard(request, id)).filter((e) => e.kind === 'Shape' || e.kind === 'shape') as unknown as Shape[];
}
const centre = (s: Shape) => ({ x: s.transform.x + s.transform.w / 2, y: s.transform.y + s.transform.h / 2 });

/** The one shape on the board, once it is there. */
async function only(request: APIRequestContext, id: string, count = 1) {
  await expect.poll(async () => (await shapes(request, id)).length).toBe(count);
  return shapes(request, id);
}
async function at(request: APIRequestContext, id: string, x: number, y: number, within = 1) {
  const [s] = await only(request, id);
  expect(Math.abs(centre(s).x - x), 'x').toBeLessThanOrEqual(within);
  expect(Math.abs(centre(s).y - y), 'y').toBeLessThanOrEqual(within);
}

async function slash(page: Page, x = 420, y = 260) {
  await page.mouse.move(x, y);
  await page.keyboard.press('/');
  await expect(panel(page)).toBeVisible();
}

async function inside(page: Page, el: Locator) {
  const b = (await el.boundingBox())!;
  const v = page.viewportSize()!;
  expect(b.x).toBeGreaterThanOrEqual(0);
  expect(b.y).toBeGreaterThanOrEqual(0);
  expect(b.x + b.width).toBeLessThanOrEqual(v.width);
  expect(b.y + b.height).toBeLessThanOrEqual(v.height);
  return b;
}

test('"/" places at the pointer, selected, as one undo step', async ({ page, request }) => {
  const id = await board(page);
  await selectTool(page, 'pen');
  await slash(page, 420, 260);
  await expect(search(page)).toBeFocused();
  await expect(head(page)).toHaveAttribute('aria-expanded', 'true');
  await expect(head(page)).toContainText(String(await flow(page).getByRole('button').count()));
  await expect(hint(page)).toHaveText('Click a shape to place it, or drag it onto the board. Esc closes.');
  await tile(page, 'Database').hover();
  await expect(hint(page)).toHaveText('Database');
  await tile(page, 'Database').click();
  await expect(panel(page)).toBeHidden();
  await expect(tool(page)).toHaveAttribute('data-tool', 'select');
  await expect(status(page)).toHaveText('Database added');
  await expect(page.locator('#board')).toBeFocused();
  await at(request, id, 420, 260);
  expect((await shapes(request, id))[0].shape).toBe('flow.database');
  await page.keyboard.press('ControlOrMeta+z');
  await only(request, id, 0);
});

test('the button opens above itself, places mid-view and toggles', async ({ page, request }) => {
  const id = await board(page);
  await button(page).click();
  await expect(button(page)).toHaveAttribute('aria-expanded', 'true');
  const p = await inside(page, panel(page));
  const b = (await button(page).boundingBox())!;
  expect(Math.abs(p.x + p.width / 2 - (b.x + b.width / 2))).toBeLessThanOrEqual(1);
  expect(p.y + p.height).toBeLessThanOrEqual(b.y);
  expect(p.width).toBeCloseTo(340, 0);
  expect(p.height).toBeLessThanOrEqual(364);
  await button(page).click();
  await expect(panel(page)).toBeHidden();
  await expect(page.locator('#board')).toBeFocused();
  await button(page).click();
  await tile(page, 'Process').click();
  await at(request, id, 640, 400);
});

test('two placements at one spot step aside and are both announced', async ({ page, request }) => {
  const id = await board(page);
  await page.evaluate(() => {
    const w = window as unknown as { said: string[] };
    w.said = [];
    const el = document.querySelector('#sr-status')!;
    new MutationObserver(() => el.textContent && w.said.push(el.textContent.trim())).observe(el, { childList: true, characterData: true, subtree: true });
  });
  for (let i = 1; i <= 2; i++) {
    // The pointer is over the toolbar: the middle of the view.
    await page.locator('#toolbar').hover();
    await page.keyboard.press('/');
    await tile(page, 'Database').click();
    await only(request, id, i);
    await expect.poll(() => page.evaluate(() => (window as unknown as { said: string[] }).said.filter((s) => s === 'Database added').length)).toBe(i);
  }
  const [a, b] = await shapes(request, id);
  expect([centre(a), centre(b)].map((c) => [Math.round(c.x), Math.round(c.y)]).sort()).toEqual([[640, 400], [656, 416]]);
  expect(await page.evaluate(() => (window as unknown as { said: string[] }).said.filter((s) => s === 'Database selected'))).toEqual([]);
});

test('the panel stays inside the window', async ({ page }) => {
  await board(page);
  for (const size of [{ width: 1280, height: 800 }, { width: 1000, height: 400 }, { width: 375, height: 700 }]) {
    await page.setViewportSize(size);
    const { width: w, height: h } = size;
    for (const [x, y] of [[2, 2], [w - 2, 2], [2, h - 2], [w - 2, h - 2], [w / 2, 2], [w / 2, h - 2], [2, h / 2], [w - 2, h / 2]]) {
      await page.locator('#board').dispatchEvent('pointermove', { clientX: x, clientY: y, pointerType: 'mouse' });
      await page.keyboard.press('/');
      await inside(page, panel(page));
      await page.keyboard.press('Escape');
      await expect(panel(page)).toBeHidden();
    }
  }
  await page.setViewportSize({ width: 1280, height: 800 });
  await slash(page, 1200, 700);
  await page.setViewportSize({ width: 800, height: 500 });
  await expect(panel(page)).toBeVisible();
  await expect.poll(async () => { const b = (await panel(page).boundingBox())!; return b.x + b.width <= 800 && b.y + b.height <= 500; }).toBe(true);
});

test('"/" is left alone while typing and in dialogs', async ({ page }) => {
  await board(page);
  await selectTool(page, 'text');
  await page.mouse.click(300, 300);
  await page.keyboard.type('a/b');
  await expect(page.locator('#text-editor')).toHaveValue('a/b');
  await expect(panel(page)).toBeHidden();
  await page.keyboard.press('Escape');
  await expect(page.locator('#text-editor')).toBeHidden();
  await expect(page.locator('#board')).toBeFocused();
  await page.keyboard.press('?');
  await expect(page.locator('#help-dialog')).toBeVisible();
  await page.keyboard.press('/');
  await expect(panel(page)).toBeHidden();
});

test('no key or clipboard action reaches the board from the panel', async ({ page, request }) => {
  const id = await board(page);
  await selectTool(page, 'rectangle');
  await page.mouse.move(400, 200);
  await page.mouse.down();
  await page.mouse.move(500, 300, { steps: 4 });
  await page.mouse.up();
  await expect.poll(async () => live(await exportBoard(request, id)).map((e) => (e as unknown as Shape).transform.w)).toEqual([100]);
  const before = await exportBoard(request, id);
  // "/" then "r" without waiting goes to the search box.
  await page.mouse.move(500, 250);
  await page.keyboard.press('/');
  await page.keyboard.press('r');
  await page.keyboard.press('/');
  await expect(search(page)).toHaveValue('r/');
  await expect(tool(page)).toHaveAttribute('data-tool', 'select');
  await page.keyboard.press('Escape');
  await tile(page, 'Process').focus();
  for (const key of ['r', 'p', '?', 'Delete', 'Backspace', 'ArrowRight', 'ArrowDown', 'ControlOrMeta+z', 'ControlOrMeta+a', 'ControlOrMeta+d', 'ControlOrMeta+c', 'ControlOrMeta+x', 'ControlOrMeta+v']) {
    await page.keyboard.press(key);
  }
  await tile(page, 'Process').evaluate((el) => {
    for (const type of ['copy', 'cut', 'paste']) {
      const data = new DataTransfer();
      data.setData('text/plain', 'pasted');
      el.dispatchEvent(new ClipboardEvent(type, { bubbles: true, clipboardData: data }));
    }
  });
  await expect(panel(page)).toBeVisible();
  await expect(page.locator('#help-dialog')).toBeHidden();
  await expect(tool(page)).toHaveAttribute('data-tool', 'select');
  await expect(page.locator('#zoom-level')).toHaveText('100%');
  await expect(page.locator('#style-panel')).toBeVisible();
  expect(await exportBoard(request, id)).toEqual(before);
});

test('Escape, outside press, Tab and Shift+Tab close it', async ({ page }) => {
  await board(page);
  await slash(page);
  await page.keyboard.press('Escape');
  await expect(panel(page)).toBeHidden();
  await expect(page.locator('#board')).toBeFocused();

  await slash(page);
  await page.mouse.click(900, 600);
  await expect(panel(page)).toBeHidden();

  await slash(page);
  await page.keyboard.press('Shift+Tab');
  await expect(panel(page)).toBeHidden();
  await expect(page.locator('#board')).toBeFocused();

  // Every stop in order: search, Flowchart's heading, its grid; then out.
  await slash(page);
  await page.keyboard.press('Tab');
  await expect(head(page)).toBeFocused();
  await page.keyboard.press('Tab');
  await expect(tile(page, 'Process')).toBeFocused();
  await page.keyboard.press('ArrowRight');
  await page.keyboard.press('Shift+Tab');
  await expect(head(page)).toBeFocused();
  await page.keyboard.press('Tab');
  await expect(tile(page, 'Decision')).toBeFocused();
  await page.keyboard.press('Tab');
  await expect(panel(page)).toBeHidden();
  await expect(page.locator('#board')).toBeFocused();
});

test('search by name or other words, and Enter places it', async ({ page, request }) => {
  const id = await board(page);
  await page.mouse.move(500, 300);
  await page.keyboard.press('/');
  await page.keyboard.type('database');
  await expect(search(page)).toHaveAttribute('aria-expanded', 'true');
  const option = page.getByRole('option', { name: /^Database/ });
  await expect(option).toHaveAttribute('aria-selected', 'true');
  await expect(option).toContainText('Flowchart');
  await expect(search(page)).toHaveAttribute('aria-activedescendant', (await option.getAttribute('id'))!);
  await expect(page.locator('#shapes-count')).toHaveText('1 shape');
  await expect(status(page)).toHaveText('1 shape');
  await expect(hint(page)).toHaveText('Enter places it. Esc clears the search.');
  await expect(flow(page)).toBeHidden();
  // Composition's Enter places nothing.
  await search(page).dispatchEvent('keydown', { key: 'Enter', isComposing: true });
  await expect(panel(page)).toBeVisible();
  await page.keyboard.press('Enter');
  await expect(panel(page)).toBeHidden();
  await at(request, id, 500, 300);
  expect((await shapes(request, id))[0].shape).toBe('flow.database');
  await expect(status(page)).toHaveText('Database added');
  await page.keyboard.press('ControlOrMeta+z');
  await only(request, id, 0);

  await slash(page, 300, 250);
  await expect(search(page)).toHaveValue('');
  await page.keyboard.type('CyLiNdEr');
  await page.getByRole('option', { name: /^Database/ }).click();
  await at(request, id, 300, 250);
});

test('Up and Down move the highlight and keep it in view', async ({ page }) => {
  await board(page);
  await slash(page);
  await page.keyboard.type('flowchart');
  const options = page.getByRole('option');
  const n = await options.count();
  expect(n).toBeGreaterThanOrEqual(12);
  const selected = async (i: number) => expect(options.nth(i)).toHaveAttribute('aria-selected', 'true');
  await selected(0);
  await page.keyboard.press('ArrowUp');
  await selected(0);
  await page.keyboard.press('ArrowDown');
  await selected(1);
  await options.nth(3).hover();
  await selected(1);
  for (let i = 0; i < n + 2; i++) await page.keyboard.press('ArrowDown');
  await selected(n - 1);
  const box = (await page.locator('#shapes-scroll').boundingBox())!;
  const last = (await options.nth(n - 1).boundingBox())!;
  expect(last.y + last.height).toBeLessThanOrEqual(box.y + box.height + 1);
  await page.keyboard.type(' ');
  await selected(0);
});

test('no results, and clearing the search', async ({ page, request }) => {
  const id = await board(page);
  await slash(page);
  await page.keyboard.type('databases');
  await expect(panel(page)).toContainText('No shapes found');
  await expect(panel(page)).toContainText('Try another name, such as “database” or “decision”.');
  await expect(hint(page)).toHaveText('');
  await page.keyboard.press('Enter');
  await expect(panel(page)).toBeVisible();
  await page.locator('#shapes-none-clear').click();
  await expect(search(page)).toBeFocused();
  await expect(flow(page)).toBeVisible();

  await page.keyboard.type('zzz');
  await page.locator('#shapes-clear').click();
  await expect(search(page)).toBeFocused();
  await expect(search(page)).toHaveValue('');
  await expect(flow(page)).toBeVisible();

  // Spaces only shows the groups; Escape clears first, from the box and the X.
  await page.keyboard.type('  ');
  await expect(flow(page)).toBeVisible();
  await page.keyboard.press('Tab');
  await expect(page.locator('#shapes-clear')).toBeFocused();
  await page.keyboard.press('r');
  await expect(tool(page)).toHaveAttribute('data-tool', 'select');
  await page.keyboard.press('Escape');
  await expect(search(page)).toHaveValue('');
  await expect(panel(page)).toBeVisible();
  await page.keyboard.press('Escape');
  await expect(panel(page)).toBeHidden();
  await only(request, id, 0);
});

const recent = (page: Page) => grid(page, 'Recent');
const recentNames = (page: Page) => recent(page).getByRole('button').evaluateAll((bs) => bs.map((b) => b.getAttribute('aria-label')));

test('Recent lists the last shapes placed, newest first, across reloads', async ({ page }) => {
  await board(page);
  await slash(page);
  await expect(panel(page).getByRole('heading', { name: 'Recent' })).toHaveCount(0);
  await tile(page, 'Process').click();
  await slash(page);
  await tile(page, 'Delay').click();
  await page.reload();
  await ready(page);
  await slash(page);
  expect(await recentNames(page)).toEqual(['Delay', 'Process']);
  await recent(page).getByRole('button', { name: 'Process' }).click();
  await slash(page);
  expect(await recentNames(page)).toEqual(['Process', 'Delay']);

  // Hidden while searching, back when it holds only spaces.
  await page.keyboard.type('doc');
  await expect(recent(page)).toBeHidden();
  await page.keyboard.press('Escape');
  await expect(recent(page)).toBeVisible();
  await page.keyboard.type('  ');
  await expect(recent(page)).toBeVisible();
  await page.keyboard.press('Escape');
  await page.keyboard.press('Escape');

  // Closing without placing, and a toolbar shape, change nothing.
  await selectTool(page, 'rectangle');
  await page.mouse.click(200, 300);
  await slash(page);
  expect(await recentNames(page)).toEqual(['Process', 'Delay']);
});

test('Recent skips unknown ids', async ({ page }) => {
  await page.addInitScript(() => localStorage.setItem('xtt:recent-shapes', JSON.stringify(['flow.delay', 'uml.class', 7, 'flow.data'])));
  await board(page);
  await slash(page);
  expect(await recentNames(page)).toEqual(['Delay', 'Data']);
  await tile(page, 'Process').click();
  expect(await page.evaluate(() => localStorage.getItem('xtt:recent-shapes'))).toBe('["flow.process","flow.delay","flow.data"]');
});

test('with storage blocked there is no Recent row and placing works', async ({ page, request }) => {
  const id = await board(page);
  await page.evaluate(() => {
    for (const name of ['getItem', 'setItem'] as const) {
      Storage.prototype[name] = () => { throw new Error('blocked'); };
    }
  });
  await slash(page);
  await tile(page, 'Process').click();
  await only(request, id);
  await slash(page);
  await expect(recent(page)).toBeHidden();
});

/** Press on the named tile and move to (x, y), without releasing. */
async function lift(page: Page, name: string, x: number, y: number) {
  const b = (await tile(page, name).boundingBox())!;
  await page.mouse.move(b.x + b.width / 2, b.y + b.height / 2);
  await page.mouse.down();
  await page.mouse.move(x, y, { steps: 5 });
}
const ghost = (page: Page) => page.locator('#shapes-ghost');

test('dragging drops the shape where it is let go, at any zoom and after panning', async ({ page, request }) => {
  const id = await board(page);
  await selectTool(page, 'pen');
  await page.keyboard.press('q');
  await slash(page);
  await lift(page, 'Database', 800, 300);
  await expect(ghost(page)).toBeVisible();
  const size = async () => (await ghost(page).evaluate((g) => [g.getAttribute('width'), g.getAttribute('height')])).map(Number);
  const [w, h] = await size();
  await only(request, id, 0);
  await page.mouse.up();
  await expect(panel(page)).toBeHidden();
  await expect(tool(page)).toHaveAttribute('data-tool', 'select');
  await expect(status(page)).toHaveText('Database added');
  await at(request, id, 800, 300);
  const [s] = await shapes(request, id);
  expect([w, h]).toEqual([s.transform.w + 8, s.transform.h + 8]);
  await page.keyboard.press('ControlOrMeta+z');
  await only(request, id, 0);

  // Zoomed out (about the middle) and panned: the drop is in world coordinates.
  await page.keyboard.press('ControlOrMeta+-');
  await page.keyboard.press('ControlOrMeta+-');
  await page.keyboard.press('ControlOrMeta+-');
  await page.mouse.move(600, 400);
  await page.mouse.wheel(50, 70);
  await slash(page);
  await lift(page, 'Database', 800, 300);
  const zoom = Number(await page.locator('#zoom-level').getAttribute('data-zoom'));
  expect(zoom).toBeLessThan(0.7);
  expect((await size())[0]).toBeCloseTo((s.transform.w + 8) * zoom, 1);
  // A zoom mid-drag resizes the outline.
  await page.keyboard.down('Control');
  await page.mouse.wheel(0, -100);
  await page.keyboard.up('Control');
  await expect.poll(async () => (await size())[0]).toBeGreaterThan((s.transform.w + 8) * zoom + 1);
  await page.mouse.up();
  await only(request, id);
});

test('letting go off the board, Escape, blur and pointercancel cancel', async ({ page, request }) => {
  const id = await board(page);
  await slash(page, 420, 200);
  const p = (await panel(page).boundingBox())!;
  const source = (await tile(page, 'Process').boundingBox())!;
  const targets = [
    [p.x + p.width / 2, p.y + p.height - 10],
    [source.x + 3, source.y + 3],
    [640, 30],
    [60, 775],
    [-20, -20],
  ];
  for (const [x, y] of targets) {
    await lift(page, 'Process', 900, 400);
    await page.mouse.move(x, y, { steps: 3 });
    await expect(ghost(page), `${x}, ${y}`).toBeHidden();
    await expect(page.locator('body')).toHaveAttribute('data-shape-drag', 'invalid');
    await page.mouse.up();
    await expect(panel(page)).toBeVisible();
  }
  for (const cancel of ['Escape', 'blur', 'pointercancel']) {
    await lift(page, 'Process', 900, 400);
    if (cancel === 'Escape') await page.keyboard.press('Escape');
    else if (cancel === 'blur') await page.evaluate(() => window.dispatchEvent(new Event('blur')));
    else await tile(page, 'Process').dispatchEvent('pointercancel', { pointerId: 1 });
    await expect(ghost(page)).toHaveCount(0);
    await page.mouse.up();
    await expect(panel(page)).toBeVisible();
  }
  // Keys other than Escape do nothing mid-drag.
  await lift(page, 'Process', 900, 400);
  for (const key of ['r', 'Delete', 'ControlOrMeta+z', '/', 'Tab']) await page.keyboard.press(key);
  await expect(tool(page)).toHaveAttribute('data-tool', 'select');
  await expect(panel(page)).toBeVisible();
  await expect(ghost(page)).toBeVisible();
  await page.keyboard.press('Escape');
  await page.mouse.up();
  await only(request, id, 0);
  await page.keyboard.press('Escape');
  await expect(panel(page)).toBeHidden();
});

test('a press that hardly moves is a click; 5 px is a drag', async ({ page, request }) => {
  const id = await board(page);
  await slash(page, 420, 200);
  const b = (await tile(page, 'Process').boundingBox())!;
  const c = { x: b.x + b.width / 2, y: b.y + b.height / 2 };
  await page.mouse.move(c.x, c.y);
  await page.mouse.down();
  await page.mouse.move(c.x + 5, c.y);
  await page.mouse.up();
  await expect(panel(page)).toBeVisible();
  await only(request, id, 0);
  await page.mouse.move(c.x, c.y);
  await page.mouse.down();
  await page.mouse.move(c.x + 2, c.y);
  await page.mouse.up();
  await at(request, id, 420, 200);
});

test('a pen drags too', async ({ page, request }) => {
  const id = await board(page);
  await slash(page);
  // A pen can't be driven by Playwright's mouse: synthetic events, without real capture.
  await tile(page, 'Delay').evaluate((el) => {
    el.setPointerCapture = () => {};
    const r = el.getBoundingClientRect();
    const fire = (type: string, x: number, y: number) =>
      el.dispatchEvent(new PointerEvent(type, { bubbles: true, pointerId: 7, pointerType: 'pen', button: 0, clientX: x, clientY: y }));
    fire('pointerdown', r.x + 5, r.y + 5);
    fire('pointermove', 900, 300);
    fire('pointerup', 900, 300);
  });
  await at(request, id, 900, 300);
});

test('peers see the cursor move during a drag, and the shape on the drop', async ({ page, browser, request }, info) => {
  const id = await board(page);
  const ctx = await browser.newContext({ viewport: { width: 1280, height: 800 } });
  await prepContext(ctx, 'Bob', info);
  await ctx.addInitScript(() => localStorage.setItem('xtt:stats', '1'));
  const bob = await ctx.newPage();
  await bob.goto(`/b/${id}`);
  await ready(bob);
  await slash(page, 200, 200);
  await lift(page, 'Process', 900, 450);
  const frame = () => bob.evaluate(() => (window as unknown as { __xtt_render_stats?: string }).__xtt_render_stats);
  const before = await frame();
  await page.mouse.move(950, 470, { steps: 5 });
  await expect.poll(frame).not.toBe(before);
  await only(request, id, 0);
  await page.mouse.up();
  await only(request, id);
  await ctx.close();
});

test('arrows move through the panel, and Enter or Space places', async ({ page, request }) => {
  await page.addInitScript(() => localStorage.setItem('xtt:recent-shapes', '["flow.delay","flow.data"]'));
  const id = await board(page);
  await slash(page);
  const r = (name: string) => recent(page).getByRole('button', { name, exact: true });
  await page.keyboard.press('ArrowDown');
  await expect(r('Delay')).toBeFocused();
  await expect(hint(page)).toHaveText('Delay');
  await page.keyboard.press('ArrowUp');
  await expect(search(page)).toBeFocused();
  await page.keyboard.press('ArrowDown');
  await page.keyboard.press('ArrowRight');
  await expect(r('Data')).toBeFocused();
  // Down through the heading, keeping the column.
  await page.keyboard.press('ArrowDown');
  await expect(head(page)).toBeFocused();
  await page.keyboard.press('Home');
  await expect(head(page)).toBeFocused();
  await page.keyboard.press('ArrowDown');
  await expect(tile(page, 'Decision')).toBeFocused();
  await page.keyboard.press('End');
  await expect(tile(page, 'Document')).toBeFocused();
  // Right continues onto the next row; Left back.
  await page.keyboard.press('ArrowRight');
  await expect(tile(page, 'Multi-document')).toBeFocused();
  await page.keyboard.press('ArrowLeft');
  await expect(tile(page, 'Document')).toBeFocused();
  await page.keyboard.press('Home');
  await expect(tile(page, 'Process')).toBeFocused();
  await page.keyboard.press('ArrowLeft');
  await expect(tile(page, 'Process')).toBeFocused();
  // Down to the last row, taking its last shape where it is shorter, and no further.
  await page.keyboard.press('End');
  for (let i = 0; i < 10; i++) await page.keyboard.press('ArrowDown');
  const all = flow(page).getByRole('button');
  const last = flow(page).locator('[role=row]').last().getByRole('button').last();
  await expect(last).toBeFocused();
  await page.keyboard.press('ArrowRight');
  await expect(all.last()).toBeFocused();
  const view = (await page.locator('#shapes-scroll').boundingBox())!;
  const box = (await last.boundingBox())!;
  expect(box.y + box.height).toBeLessThanOrEqual(view.y + view.height + 1);
  for (let i = 0; i < 12; i++) await page.keyboard.press('ArrowUp');
  await expect(search(page)).toBeFocused();

  // The pack closes and opens with Enter and Space; closed, Down stays on its heading.
  await page.keyboard.press('Tab');
  await page.keyboard.press('Tab');
  await expect(head(page)).toBeFocused();
  for (const key of ['Enter', 'Space']) {
    await page.keyboard.press(key);
    await expect(head(page)).toHaveAttribute('aria-expanded', 'false');
    await page.keyboard.press('ArrowDown');
    await expect(head(page)).toBeFocused();
    await page.keyboard.press(key);
    await expect(head(page)).toHaveAttribute('aria-expanded', 'true');
  }
  await page.keyboard.press('ArrowDown');
  await page.keyboard.press('Space');
  await expect(panel(page)).toBeHidden();
  await expect(page.locator('#board')).toBeFocused();
  await only(request, id);

  await slash(page);
  await page.keyboard.press('ArrowDown');
  await page.keyboard.press('Enter');
  await expect(panel(page)).toBeHidden();
  await only(request, id, 2);
});

/** The rectangles of the controls that are on screen. */
const overlaps = (page: Page, selectors: string[]) => page.evaluate((list) => {
  const boxes = list.flatMap((s) => [...document.querySelectorAll(s)].map((e) => [s, e.getBoundingClientRect()] as const))
    .filter(([, r]) => r.width > 0 && r.height > 0);
  const out: string[] = [];
  boxes.forEach(([a, p], i) => boxes.slice(i + 1).forEach(([b, q]) => {
    if (p.left < q.right - 0.5 && q.left < p.right - 0.5 && p.top < q.bottom - 0.5 && q.top < p.bottom - 0.5) out.push(`${a} x ${b}`);
  }));
  return out;
}, selectors);
const CONTROLS = ['#btn-insert', '.bottomleft > *', '.bottomright > *', '#style-panel', '#toolbar', '.toast'];

test('the button overlaps no other control', async ({ page }) => {
  await board(page);
  await selectTool(page, 'rectangle');
  for (const width of [1280, 1024, 721, 375, 320]) {
    await page.setViewportSize({ width, height: 800 });
    await page.evaluate(() => window.xtt.toast('Hello', 'info', 1000));
    await expect.poll(() => overlaps(page, CONTROLS), { message: `${width}` }).toEqual([]);
    await inside(page, button(page));
    await expect(page.locator('.toast')).toHaveCount(0);
  }
});

test.describe('on a phone', () => {
  test.use({ viewport: { width: 375, height: 812 }, hasTouch: true, isMobile: true });

  test('a sheet: open, place above it, close', async ({ page, request }) => {
    const id = await board(page);
    await button(page).tap();
    await expect(panel(page)).toBeVisible();
    await expect(panel(page)).toBeFocused();
    await expect(button(page)).toBeHidden();
    await expect(panel(page).getByRole('heading', { name: 'Insert a shape' })).toBeVisible();
    await expect(hint(page)).toHaveText('Tap a shape to place it on the board');
    await panel(page).getByRole('button', { name: 'Close' }).tap();
    await expect(panel(page)).toBeHidden();

    const centres: number[][] = [];
    for (let i = 1; i <= 2; i++) {
      await button(page).tap();
      const sheet = (await panel(page).boundingBox())!;
      expect(sheet.height).toBeCloseTo(400, 0);
      await tile(page, 'Database').tap();
      await expect(panel(page)).toBeHidden();
      await expect(tool(page)).toHaveAttribute('data-tool', 'select');
      const all = await only(request, id, i);
      centres.length = 0;
      centres.push(...all.map((s) => [Math.round(centre(s).x), Math.round(centre(s).y)]));
      expect(centres.every(([, y]) => y < sheet.y && y > 50)).toBe(true);
    }
    centres.sort((a, b) => a[0] - b[0]);
    expect([centres[1][0] - centres[0][0], centres[1][1] - centres[0][1]]).toEqual([16, 16]);
  });

  for (const width of [375, 320]) {
    test(`fits and is touch sized at ${width} px`, async ({ page }) => {
      await page.setViewportSize({ width, height: 812 });
      await board(page);
      await expect.poll(() => overlaps(page, CONTROLS)).toEqual([]);
      await button(page).tap();
      await inside(page, panel(page));
      expect(await panel(page).evaluate((p) => [...p.querySelectorAll('*')].filter((e) => e.scrollWidth > p.clientWidth + 1).length)).toBe(0);
      await search(page).fill('zz');
      for (const el of [panel(page).getByRole('button', { name: 'Close' }), page.locator('#shapes-clear'), page.locator('#shapes-none-clear')]) {
        const b = (await el.boundingBox())!;
        expect(Math.min(b.width, b.height)).toBeGreaterThanOrEqual(40);
      }
      expect(await search(page).evaluate((e) => getComputedStyle(e).fontSize)).toBe('16px');
      await page.locator('#shapes-none-clear').tap();
      for (const el of [head(page), ...(await flow(page).getByRole('button').all())]) {
        const b = (await el.boundingBox())!;
        expect(Math.min(b.width, b.height)).toBeGreaterThanOrEqual(40);
      }
    });
  }

  test('"/" focuses the search box, which stays in a short window', async ({ page }) => {
    await board(page);
    await page.keyboard.press('/');
    await expect(search(page)).toBeFocused();
    await search(page).fill('data');
    await page.setViewportSize({ width: 375, height: 400 });
    await inside(page, search(page));
    await inside(page, page.getByRole('option').first());
    await page.keyboard.press('Escape');
    await expect(search(page)).toHaveValue('');
    await page.keyboard.press('Escape');
    await expect(panel(page)).toBeHidden();
    await expect(page.locator('#board')).toBeFocused();
  });

  test('one sheet at a time, outside taps, toasts and resizing', async ({ page }) => {
    await board(page);
    await page.locator('#toolbar button[data-tool="rectangle"]').tap();
    const style = page.locator('#style-panel-toggle');
    await style.tap();
    await expect(style).toHaveAttribute('aria-expanded', 'true');
    await expect.poll(() => overlaps(page, ['#btn-insert', '#style-panel'])).toEqual([]);
    await button(page).tap();
    await expect(panel(page)).toBeVisible();
    await expect(style).toHaveAttribute('aria-expanded', 'false');
    await page.evaluate(() => window.xtt.toast('Hello'));
    await expect.poll(() => overlaps(page, ['#shapes-panel', '.toast'])).toEqual([]);
    await page.touchscreen.tap(100, 150);
    await expect(panel(page)).toBeHidden();
    await expect.poll(() => overlaps(page, ['#btn-insert', '.toast'])).toEqual([]);

    await button(page).tap();
    await search(page).fill('doc');
    await page.setViewportSize({ width: 1024, height: 812 });
    await expect(panel(page)).toBeVisible();
    await expect(search(page)).toHaveValue('doc');
    await inside(page, panel(page));
    await page.setViewportSize({ width: 375, height: 812 });
    await expect(panel(page)).toBeVisible();
    await expect(search(page)).toHaveValue('doc');
  });

  test('a swipe scrolls the list and places nothing', async ({ page, request, browserName }) => {
    test.skip(browserName !== 'chromium', 'CDP touch');
    const id = await board(page);
    await button(page).tap();
    const b = (await tile(page, 'Database').boundingBox())!;
    const x = b.x + b.width / 2;
    const cdp = await page.context().newCDPSession(page);
    const touch = (type: 'touchStart' | 'touchMove' | 'touchEnd', y?: number) =>
      cdp.send('Input.dispatchTouchEvent', { type, touchPoints: y === undefined ? [] : [{ x, y }] });
    // The list must be taller than the sheet for this to scroll.
    await page.setViewportSize({ width: 375, height: 300 });
    const top = (await page.locator('#shapes-scroll').boundingBox())!;
    await touch('touchStart', top.y + top.height - 10);
    for (let i = 1; i <= 8; i++) await touch('touchMove', top.y + top.height - 10 - i * 12);
    await touch('touchEnd');
    await expect.poll(() => page.locator('#shapes-scroll').evaluate((e) => e.scrollTop)).toBeGreaterThan(20);
    await expect(panel(page)).toBeVisible();
    await only(request, id, 0);
  });
});

test.describe('touch on a wide screen', () => {
  test.use({ hasTouch: true, isMobile: true, viewport: { width: 1024, height: 768 } });

  test('the desktop panel with touch targets and the tap hint', async ({ page }) => {
    await board(page);
    await button(page).tap();
    await expect(panel(page)).toBeFocused();
    await expect(panel(page).getByRole('heading', { name: 'Insert a shape' })).toBeHidden();
    await expect(hint(page)).toHaveText('Tap a shape to place it on the board');
    for (const el of [head(page), ...(await flow(page).getByRole('button').all())]) {
      const b = (await el.boundingBox())!;
      expect(Math.min(b.width, b.height)).toBeGreaterThanOrEqual(40);
    }
    const fits = (height: number) => expect.poll(async () => { const b = (await panel(page).boundingBox())!; return b.y >= 0 && b.y + b.height <= height; }).toBe(true);
    await page.setViewportSize({ width: 844, height: 390 });
    await fits(390);
    // Shorter still, so twelve shapes don't fit either.
    await page.setViewportSize({ width: 844, height: 280 });
    await fits(280);
    expect(await page.locator('#shapes-scroll').evaluate((e) => e.scrollHeight > e.clientHeight)).toBe(true);
  });
});
