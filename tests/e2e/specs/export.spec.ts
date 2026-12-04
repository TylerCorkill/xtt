// PNG export (Mod+Shift+E, `App::export_png`): the file covers every visible element plus
// padding at 2x, isn't blank, has the theme's opaque background, and matches what's on
// screen. Pixel checks use tolerances that hold on both WebGPU and WebGL2.
import {
  test, expect, openBoard, drawRect, selectTool, expectExport, exportBoard, live,
  exportPng, deselect, readPng, pixel, rgbDist, luma, countInk, inkBox, downscale, type Page,
} from './fixtures';

/** `App::export_png` renders at this scale with `content_bounds(…, 24.0)` padding. */
const SCALE = 2;
const PAD = 24;
/** `element_aabb` grows a shape by half its stroke (width 2) + 1 px. */
const AABB = 2;

type Box = { x0: number; y0: number; x1: number; y1: number };

/** World-space union of the live elements' transforms. */
async function worldBounds(page: Page, board: string): Promise<Box> {
  const els = live(await exportBoard(page.request, board));
  const b = { x0: Infinity, y0: Infinity, x1: -Infinity, y1: -Infinity };
  for (const e of els) {
    const t = e.transform!;
    b.x0 = Math.min(b.x0, t.x); b.y0 = Math.min(b.y0, t.y);
    b.x1 = Math.max(b.x1, t.x + t.w); b.y1 = Math.max(b.y1, t.y + t.h);
  }
  return b;
}

/** Draw two rectangles, wait until both are stored, deselect and move the pointer off them. */
async function drawTwo(page: Page, board: string) {
  await drawRect(page, 300, 260, 500, 380);
  await drawRect(page, 620, 420, 760, 520);
  await expectExport(page.request, board, (els) => live(els).length === 2, 'two rectangles stored');
  await deselect(page);
  await page.mouse.move(1200, 120);
}

/** Canvas background straight from the screen (an empty corner of the canvas). */
async function screenBg(page: Page): Promise<number[]> {
  const img = readPng(await page.screenshot({ clip: { x: 900, y: 600, width: 4, height: 4 } }));
  return pixel(img, 1, 1).slice(0, 3);
}

test.describe('PNG export', () => {
  test('covers every element plus padding, opaque and not blank', async ({ alice, board }) => {
    await openBoard(alice, board);
    await drawTwo(alice, board);
    const w = await worldBounds(alice, board);
    const png = readPng(await exportPng(alice));
    await expect(alice.locator('#toasts')).toContainText('Exported PNG');

    // Size: the union of the elements' boxes, padded, at 2x.
    const ew = (w.x1 - w.x0 + 2 * (AABB + PAD)) * SCALE;
    const eh = (w.y1 - w.y0 + 2 * (AABB + PAD)) * SCALE;
    expect(Math.abs(png.width - ew), `width ${png.width} ≈ ${ew}`).toBeLessThanOrEqual(4);
    expect(Math.abs(png.height - eh), `height ${png.height} ≈ ${eh}`).toBeLessThanOrEqual(4);

    // Background: opaque, the light canvas colour (near white), the same as on screen.
    const bg = pixel(png, 2, 2);
    expect(bg[3], 'opaque background').toBe(255);
    expect(luma(bg), 'light background').toBeGreaterThan(240);
    expect(rgbDist(bg, await screenBg(alice)), 'export background = canvas background').toBeLessThanOrEqual(12);
    for (const [x, y] of [[0, 0], [png.width - 1, 0], [0, png.height - 1], [png.width - 1, png.height - 1]]) {
      expect(rgbDist(pixel(png, x, y), bg), `corner ${x},${y} is background`).toBeLessThanOrEqual(6);
    }

    // Not blank, and the ink sits inside the padding on every side.
    expect(countInk(png, bg), 'ink pixels').toBeGreaterThan(1000);
    const ink = inkBox(png, bg)!;
    const pad = PAD * SCALE;
    expect(ink.x0).toBeGreaterThanOrEqual(pad - 2);
    expect(ink.y0).toBeGreaterThanOrEqual(pad - 2);
    expect(png.width - 1 - ink.x1).toBeGreaterThanOrEqual(pad - 2);
    expect(png.height - 1 - ink.y1).toBeGreaterThanOrEqual(pad - 2);
    // …and reaches the far corners: both rectangles are in it.
    expect(ink.x0).toBeLessThanOrEqual(pad + AABB * SCALE + 4);
    expect(png.width - 1 - ink.x1).toBeLessThanOrEqual(pad + AABB * SCALE + 4);
    expect(png.height - 1 - ink.y1).toBeLessThanOrEqual(pad + AABB * SCALE + 4);
    // The gap between the two rectangles (right of the first, above the second) is empty.
    const firstRight = Math.round((AABB + PAD + 200 + 30) * SCALE);
    expect(rgbDist(pixel(png, firstRight, Math.round((AABB + PAD + 20) * SCALE)), bg), 'gap is background').toBeLessThanOrEqual(6);
  });

  test('matches the on-screen render', async ({ alice, board }) => {
    await openBoard(alice, board);
    await drawTwo(alice, board);
    const w = await worldBounds(alice, board);
    // Zoom is 100% and the camera hasn't moved: world → screen is a translation. The first
    // rectangle was dragged from screen (300, 260).
    await expect(alice.locator('#zoom-level')).toHaveText('100%');
    const els = live(await exportBoard(alice.request, board));
    const first = els.reduce((a, b) => (a.transform!.x < b.transform!.x ? a : b));
    const dx = 300 - first.transform!.x, dy = 260 - first.transform!.y;
    const m = AABB + PAD;
    const clip = { x: w.x0 - m + dx, y: w.y0 - m + dy, width: w.x1 - w.x0 + 2 * m, height: w.y1 - w.y0 + 2 * m };
    const screen = readPng(await alice.screenshot({ clip }));
    const png = downscale(readPng(await exportPng(alice)), SCALE);

    const cw = Math.min(screen.width, png.width), ch = Math.min(screen.height, png.height);
    expect(Math.abs(screen.width - png.width)).toBeLessThanOrEqual(2);
    expect(Math.abs(screen.height - png.height)).toBeLessThanOrEqual(2);
    // Compare pixel by pixel, allowing a 1 px shift (sub-pixel camera offset, 2x vs 1x AA).
    let bad = 0, total = 0;
    for (let y = 1; y < ch - 1; y++) {
      for (let x = 1; x < cw - 1; x++) {
        const s = pixel(screen, x, y);
        let best = Infinity;
        for (let oy = -1; oy <= 1; oy++) for (let ox = -1; ox <= 1; ox++) best = Math.min(best, rgbDist(s, pixel(png, x + ox, y + oy)));
        total++;
        if (best > 60) bad++;
      }
    }
    expect(bad / total, `${bad} of ${total} pixels differ`).toBeLessThan(0.01);
  });

  test('a selection exports only the selected elements', async ({ alice, board }) => {
    await openBoard(alice, board);
    await drawTwo(alice, board);
    await alice.mouse.click(300, 320); // the first rectangle's left edge
    const all = live(await exportBoard(alice.request, board));
    const first = all.reduce((a, b) => (a.transform!.x < b.transform!.x ? a : b)).transform!;
    await alice.mouse.move(1200, 120);
    const png = readPng(await exportPng(alice));
    expect(Math.abs(png.width - (first.w + 2 * (AABB + PAD)) * SCALE)).toBeLessThanOrEqual(4);
    expect(Math.abs(png.height - (first.h + 2 * (AABB + PAD)) * SCALE)).toBeLessThanOrEqual(4);
  });

  test('dark theme exports on the dark canvas', async ({ alice, board }) => {
    await openBoard(alice, board);
    await alice.locator('button[data-action="toggle-theme"]').click();
    await expect(alice.locator('html')).toHaveAttribute('data-theme', 'dark');
    await drawTwo(alice, board);
    const png = readPng(await exportPng(alice));
    const bg = pixel(png, 2, 2);
    expect(bg[3]).toBe(255);
    expect(luma(bg), 'dark background').toBeLessThan(40);
    expect(rgbDist(bg, await screenBg(alice)), 'export background = canvas background').toBeLessThanOrEqual(12);
    expect(countInk(png, bg)).toBeGreaterThan(1000);
    await alice.locator('button[data-action="toggle-theme"]').click(); // leave light for the next test
  });

  test('an empty board has nothing to export', async ({ alice, board }) => {
    await openBoard(alice, board);
    let downloaded = false;
    alice.on('download', () => { downloaded = true; });
    await alice.locator('#board').focus();
    await alice.keyboard.press('ControlOrMeta+Shift+E');
    await expect(alice.locator('#toasts')).toContainText('Nothing to export');
    expect(downloaded).toBe(false);
  });

  test('text and sticky notes make it into the export', async ({ alice, board }) => {
    await openBoard(alice, board);
    await selectTool(alice, 'sticky');
    await alice.mouse.click(400, 300);
    await alice.keyboard.type('Export me');
    await alice.keyboard.press('Escape');
    // Committing selects the note: wait for it, then clear the selection.
    await expectExport(alice.request, board, (els) => live(els).some((e) => e.text === 'Export me'), 'sticky stored');
    await deselect(alice);
    await alice.mouse.move(1200, 120);
    const png = readPng(await exportPng(alice));
    const bg = pixel(png, 2, 2);
    // A sticky is a big coloured square with dark text on it: lots of non-background pixels,
    // and some of them dark (the text).
    expect(countInk(png, bg)).toBeGreaterThan(png.width * png.height * 0.3);
    let dark = 0;
    for (let i = 0; i < png.data.length; i += 4) if (luma([png.data[i], png.data[i + 1], png.data[i + 2]]) < 90) dark++;
    expect(dark, 'text pixels').toBeGreaterThan(50);
  });

  // The export has no background option yet: it always paints the theme's opaque canvas colour
  // (light ≈ white, dark ≈ near black). DESIGN/TEST_PLAN ask for transparent and white.
  test.fixme('a transparent-background export has alpha 0 outside the elements', async () => {});
});
