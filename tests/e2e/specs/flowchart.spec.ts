// The phase 2 finish line (XTT-69): a labelled flowchart built from the shapes panel by mouse,
// touch and keyboard, and every picture of it.
import { test, expect, selectTool, drag, prepContext, type Page } from './fixtures';
import {
  signIn, userName, ready, panel, tile, placeAt, labelSelected, elements, centre, pathOf, exportPng,
  thumbnail, svgTexts, pathStarts, pngInk, contentBox, saved, type El,
} from './finish-helpers';

// Much the same layout as the Rust test (tools/tests/finish.rs), around the middle of the view.
const TERMINATOR = { x: 640, y: 130 };
const PROCESS = { x: 640, y: 260 };
const DECISION = { x: 640, y: 400 };
const YES = { x: 640, y: 570 };
const NO = { x: 890, y: 400 };
const DATABASE = { x: 380, y: 260 };
const MOVED = { x: 380, y: 450 };
const LABELS = ['Order placed', 'Check stock', 'In stock?', 'Charge card', 'Wait for delivery', 'Inventory'];

test.use({ hasTouch: true });

/** Join two shapes' middles with an arrow, left selected. By keys: the toolbar button's
 * variants menu would hang over the top shape. */
async function join(page: Page, from: typeof NO, to: typeof NO) {
  await page.keyboard.press('v');
  await page.keyboard.press('Escape');
  await page.keyboard.press('a');
  await drag(page, from.x, from.y, to.x, to.y);
  await expect(page.locator('#style-panel [data-group="routing"]')).toBeVisible();
}
async function head(page: Page, value: string) {
  await page.locator('#style-panel [data-head-end="start"]').click();
  await page.locator(`#head-menu-start [data-value="${value}"]`).click();
}

/** Beside the middle of the arrow's longest segment, clear of the line: where its label is. */
function labelSpot(a: El) {
  const path = pathOf(a);
  const [p, q] = path.slice(1).map((b, i) => [path[i], b]).sort(([a, b], [c, d]) =>
    Math.hypot(d.x - c.x, d.y - c.y) - Math.hypot(b.x - a.x, b.y - a.y))[0];
  const m = { x: (p.x + q.x) / 2, y: (p.y + q.y) / 2 };
  return Math.abs(p.y - q.y) < 0.01 ? { x: m.x - 12, y: m.y - 30, w: 24, h: 22 } : { x: m.x + 8, y: m.y - 11, w: 24, h: 22 };
}

test('a labelled flowchart from the panel is right on the board, in the PNG and in the thumbnail', async ({ page, board }, info) => {
  test.setTimeout(120_000);
  await prepContext(page.context(), 'Ada', info);
  await signIn(page, userName('Owner', info), `/b/${board}`);
  await ready(page);
  const all = () => elements(page.request, board);
  const count = (n: number) => expect.poll(async () => (await all()).length).toBe(n);

  // Keyboard only: it lands mid-view, and Shift+arrows take it to its place.
  await page.keyboard.press('/');
  await page.keyboard.type('database');
  await page.keyboard.press('Enter');
  await count(1);
  for (let i = 0; i < (DECISION.x - DATABASE.x) / 10; i++) await page.keyboard.press('Shift+ArrowLeft');
  for (let i = 0; i < (DECISION.y - DATABASE.y) / 10; i++) await page.keyboard.press('Shift+ArrowUp');
  await labelSelected(page, 'Inventory');
  // Touch: tapped from the panel, it lands mid-view.
  await page.locator('#btn-insert').tap();
  await tile(page, 'Decision').tap();
  await expect(panel(page)).toBeHidden();
  await count(2);
  await labelSelected(page, 'In stock?');
  // Mouse: placed where the pointer is.
  for (const [name, at, label] of [
    ['Terminator', TERMINATOR, 'Order placed'], ['Process', PROCESS, 'Check stock'],
    ['Process', YES, 'Charge card'], ['Process', NO, 'Wait for delivery'],
  ] as const) {
    await selectTool(page, 'select');
    await page.keyboard.press('Escape');
    await placeAt(page, name, at.x, at.y);
    await labelSelected(page, label);
  }
  await count(6);
  const placed = await saved(page, page.request, board);
  expect(placed.map((e) => e.text).sort()).toEqual([...LABELS].sort());

  // Attachment points over a library shape's outline.
  await page.keyboard.press('a');
  await page.mouse.move(DATABASE.x + 45, DATABASE.y);
  await page.screenshot({ path: info.outputPath('attach-points.png') });

  await join(page, TERMINATOR, PROCESS);
  await head(page, 'filled-diamond');
  await join(page, PROCESS, DECISION);
  await join(page, DECISION, YES);
  await labelSelected(page, 'yes');
  await join(page, DECISION, NO);
  await labelSelected(page, 'no');
  await join(page, NO, PROCESS);
  await join(page, DATABASE, PROCESS);
  await head(page, 'one-or-many');
  await selectTool(page, 'select');
  await page.keyboard.press('Escape');
  await count(12);

  const summary = (els: El[]) => els.map((e) => ({
    id: e.id, shape: e.shape, text: e.text, bindings: e.bindings, heads: e.arrowheads,
  }));
  const before = await saved(page, page.request, board);

  // Move the decision: the "yes" arrow's longest segment turns level.
  const at = (els: El[]) => els.find((e) => e.text === 'In stock?')!;
  await drag(page, DECISION.x, DECISION.y - 20, MOVED.x, MOVED.y - 20);
  await expect.poll(async () => Math.round(centre(at(await all())).x)).toBe(MOVED.x);
  await selectTool(page, 'select');
  await page.keyboard.press('Escape');

  for (const step of ['moved', 'reloaded']) {
    if (step === 'reloaded') {
      await page.reload();
      await ready(page);
    }
    const els = await all();
    expect(summary(els), step).toEqual(summary(before));
    const arrows = els.filter((e) => e.kind === 'Arrow');
    expect(arrows.filter((a) => a.bindings?.start && a.bindings?.end), `${step}: attached`).toHaveLength(6);
    expect(arrows.map((a) => a.text).filter(Boolean).sort()).toEqual(['no', 'yes']);
    expect(arrows.map((a) => a.arrowheads!.start).filter((h) => h !== 'None').sort()).toEqual(['FilledDiamond', 'OneOrMany']);
    expect(arrows.every((a) => a.arrowheads!.end === 'Arrow')).toBe(true);
  }

  const els = await all();
  const content = contentBox(els);
  await page.mouse.move(1270, 400);
  await page.screenshot({ path: info.outputPath('app.png') });
  const png = await exportPng(page, info, 'flowchart');
  expect(Math.abs(png.width - 2 * (content.w + 48)), `width ${png.width} for ${content.w}`).toBeLessThan(12);
  expect(Math.abs(png.height - 2 * (content.h + 48)), `height ${png.height} for ${content.h}`).toBeLessThan(12);
  for (const e of els.filter((e) => e.kind === 'Shape')) {
    expect(pngInk(png, content, e.transform), `PNG ink: ${e.text}`).toBeGreaterThan(200);
    const c = centre(e);
    expect(pngInk(png, content, { x: c.x - 30, y: c.y - 8, w: 60, h: 16 }), `PNG label: ${e.text}`).toBeGreaterThan(40);
  }
  for (const a of els.filter((e) => e.kind === 'Arrow' && e.text)) {
    expect(pngInk(png, content, labelSpot(a)), `PNG label: ${a.text}`).toBeGreaterThan(20);
  }

  const svg = await thumbnail(page.request, board, info, 'flowchart');
  expect(svgTexts(svg).sort()).toEqual([...LABELS, 'yes', 'no'].sort());
  expect(svg.match(/<path d="[^"]*Z" fill="#/g), 'shape outlines').toHaveLength(6);
  const starts = pathStarts(svg);
  for (const e of els.filter((e) => e.kind === 'Shape')) {
    const { x, y, w, h } = e.transform;
    expect(starts.some((p) => p.x >= x && p.x <= x + w && p.y >= y && p.y <= y + h), `outline: ${e.text}`).toBe(true);
  }
});
