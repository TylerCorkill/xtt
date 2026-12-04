// Small viewport (375×667, a phone) and DPR 2 (retina) variants of the main flows. They use
// `test.use` inside the spec, so they run under both the webgpu and webgl2 projects.
import {
  pageTest as test, expect, waitForBoard, selectTool, drag, expectExport, live,
  readPng, pixel, luma, inkBox, TOOLS, type Page, type Browser, type TestInfo,
  prepContext, deselect,
} from './fixtures';

async function open(page: Page, board: string) {
  await page.goto(`/b/${board}`);
  await waitForBoard(page);
}

/** Every visible control in `#ui` lies inside the viewport. */
async function expectControlsInViewport(page: Page) {
  const vp = page.viewportSize()!;
  const boxes = await page.locator('#ui button:visible, #ui a:visible').evaluateAll((els) =>
    els
      // The toolbar scrolls sideways on a phone; its buttons are checked one by one.
      .filter((e) => !e.closest('#toolbar') && !e.closest('[role=menu]') && !e.closest('dialog'))
      .map((e) => {
        const r = e.getBoundingClientRect();
        return { what: e.outerHTML.slice(0, 80), x: r.x, y: r.y, r: r.right, b: r.bottom };
      }));
  expect(boxes.length).toBeGreaterThan(5);
  for (const b of boxes) {
    expect(b.x, b.what).toBeGreaterThanOrEqual(0);
    expect(b.y, b.what).toBeGreaterThanOrEqual(0);
    expect(b.r, b.what).toBeLessThanOrEqual(vp.width + 0.5);
    expect(b.b, b.what).toBeLessThanOrEqual(vp.height + 0.5);
  }
}

test.describe('phone viewport 375×667', () => {
  test.use({ viewport: { width: 375, height: 667 }, deviceScaleFactor: 2, hasTouch: false });

  test('every tool is reachable in the toolbar and the chrome fits', async ({ me, board }) => {
    await open(me, board);
    const toolbar = me.locator('#toolbar');
    const tb = (await toolbar.boundingBox())!;
    expect(tb.x).toBeGreaterThanOrEqual(0);
    expect(tb.x + tb.width).toBeLessThanOrEqual(375.5);
    // The toolbar sits below the top-right cluster instead of under it.
    const tr = (await me.locator('.topright').boundingBox())!;
    expect(tb.y).toBeGreaterThanOrEqual(tr.y + tr.height - 1);
    await expectControlsInViewport(me);

    for (const [tool] of TOOLS) {
      const b = me.locator(`#toolbar button[data-tool="${tool}"]`);
      await b.click(); // scrolls the toolbar if needed and fails if something covers the button
      await expect(b, tool).toHaveAttribute('aria-pressed', 'true');
      const r = (await b.boundingBox())!;
      expect(r.x, `${tool} on screen`).toBeGreaterThanOrEqual(0);
      expect(r.x + r.width, `${tool} on screen`).toBeLessThanOrEqual(375.5);
    }
    await me.locator('#tool-lock').click();
    await expect(me.locator('#tool-lock')).toHaveAttribute('aria-pressed', 'true');
  });

  test('draw, restyle in the bottom sheet, undo and export from the context menu', async ({ me, board, request }) => {
    await open(me, board);
    await selectTool(me, 'rectangle');
    await drag(me, 80, 260, 260, 380);
    await expectExport(request, board, (els) => live(els).length === 1 && live(els)[0].kind === 'Rectangle', 'rectangle drawn');

    // The style panel is a bottom sheet across the width, above the bottom bar.
    const panel = me.locator('#style-panel');
    await expect(panel).toBeVisible();
    const pb = (await panel.boundingBox())!;
    expect(pb.x).toBeGreaterThanOrEqual(0);
    expect(pb.x + pb.width).toBeLessThanOrEqual(375.5);
    expect(pb.y + pb.height).toBeLessThanOrEqual(667);
    expect(pb.y).toBeGreaterThan(667 / 3);
    // It starts collapsed on a phone, so it doesn't cover the board; the toggle opens it.
    const toggle = me.locator('#style-panel-toggle');
    const body = me.locator('#style-panel-body');
    await expect(toggle).toHaveAttribute('aria-expanded', 'false');
    await expect(body).toBeHidden();
    await toggle.click();
    await expect(toggle).toHaveAttribute('aria-expanded', 'true');
    await expect(body).toBeVisible();
    const ob = (await panel.boundingBox())!;
    expect(ob.x + ob.width).toBeLessThanOrEqual(375.5);
    expect(ob.y).toBeGreaterThanOrEqual(0);
    expect(ob.y + ob.height).toBeLessThanOrEqual(667);
    const red = me.locator('#style-panel button[data-style="stroke"][aria-label="Stroke: red"]');
    await red.click();
    await expect(red).toHaveAttribute('aria-pressed', 'true');
    // #dd3438 (red-600), stored as RGBA bytes.
    await expectExport(request, board, (els) => JSON.stringify(live(els)[0]?.stroke_color) === '[221,52,56,255]', 'stroke is red');
    await toggle.click();
    await expect(toggle).toHaveAttribute('aria-expanded', 'false');
    await expect(body).toBeHidden();
    await expectControlsInViewport(me);

    // Export lives in the context menu on a phone (the bottom-bar button is hidden).
    await expect(me.locator('.bottomright button[data-action="export-png"]')).toBeHidden();
    await me.mouse.click(170, 320, { button: 'right' });
    const menu = me.locator('#context-menu');
    await expect(menu).toBeVisible();
    const mb = (await menu.boundingBox())!;
    expect(mb.x).toBeGreaterThanOrEqual(0);
    expect(mb.x + mb.width).toBeLessThanOrEqual(375.5);
    expect(mb.y + mb.height).toBeLessThanOrEqual(667.5);
    const [download] = await Promise.all([
      me.waitForEvent('download'),
      menu.locator('button[data-action="export-png"]').click(),
    ]);
    expect(download.suggestedFilename()).toMatch(/\.png$/);

    // Undo from the bottom bar takes both steps back.
    await me.keyboard.press('Escape');
    const undo = me.locator('#btn-undo');
    await undo.click();
    await undo.click();
    await expectExport(request, board, (els) => live(els).length === 0, 'undone');
  });

  test('text editing works and the editor stays on screen', async ({ me, board, request }) => {
    await open(me, board);
    await selectTool(me, 'text');
    await me.mouse.click(60, 300);
    const ed = me.locator('textarea#text-editor');
    await expect(ed).toBeVisible();
    await me.keyboard.type('Hello phone');
    const r = (await ed.boundingBox())!;
    expect(r.x).toBeGreaterThanOrEqual(0);
    expect(r.x + r.width).toBeLessThanOrEqual(375.5);
    await me.keyboard.press('Escape');
    await expectExport(request, board, (els) => live(els).some((e) => e.text === 'Hello phone'), 'text stored');
  });
});

/** Render "Sharp Hg 123" as a text element on `page` and screenshot it (device pixels). */
async function renderText(page: Page, board: string) {
  await open(page, board);
  await selectTool(page, 'text');
  await page.mouse.click(400, 300);
  await expect(page.locator('textarea#text-editor')).toBeVisible();
  await page.keyboard.type('Sharp Hg 123');
  await page.keyboard.press('Escape');
  // Committing selects the text: wait for it, then clear the selection.
  await expectExport(page.request, board, (els) => live(els).some((e) => e.text === 'Sharp Hg 123'), 'text stored');
  await deselect(page);
  await page.mouse.move(1200, 700);
  // Wait for the snapped text to settle (the renderer re-rasterizes after a frame or two).
  const shot = async () => page.screenshot({ clip: { x: 330, y: 250, width: 320, height: 90 } });
  let prev = await shot();
  await expect.poll(async () => {
    const cur = await shot();
    const same = cur.equals(prev);
    prev = cur;
    return same;
  }, { message: 'text render settled' }).toBe(true);
  return readPng(prev);
}

/** Mean of the `n` largest horizontal neighbour luma steps: how crisp the edges are, per pixel. */
function edgeContrast(img: ReturnType<typeof readPng>, n = 40): number {
  const steps: number[] = [];
  for (let y = 0; y < img.height; y++) for (let x = 1; x < img.width; x++) {
    steps.push(Math.abs(luma(pixel(img, x, y)) - luma(pixel(img, x - 1, y))));
  }
  steps.sort((a, b) => b - a);
  return steps.slice(0, n).reduce((a, b) => a + b, 0) / n;
}

async function dpr1Text(browser: Browser, info: TestInfo, board: string) {
  const ctx = await browser.newContext({ viewport: { width: 1280, height: 800 }, deviceScaleFactor: 1 });
  try {
    await prepContext(ctx, 'Bob', info);
    return await renderText(await ctx.newPage(), board);
  } finally {
    await ctx.close();
  }
}

test.describe('DPR 2', () => {
  test.use({ viewport: { width: 1280, height: 800 }, deviceScaleFactor: 2 });

  test('the canvas backing store is CSS size × 2', async ({ me, board }) => {
    await open(me, board);
    const s = await me.locator('#board').evaluate((c: HTMLCanvasElement) => ({
      w: c.width, h: c.height, cw: c.clientWidth, ch: c.clientHeight, dpr: devicePixelRatio,
    }));
    expect(s.dpr).toBe(2);
    expect(Math.abs(s.w - s.cw * 2)).toBeLessThanOrEqual(2);
    expect(Math.abs(s.h - s.ch * 2)).toBeLessThanOrEqual(2);
  });

  test('text is rasterized at device resolution (sharp, not upscaled)', async ({ me, board, browser }, info) => {
    const hi = await renderText(me, board);
    const lo = await dpr1Text(browser, info, `${board}-1x`);
    expect(hi.width).toBe(lo.width * 2);

    // The same text covers twice the device pixels each way…
    const bgHi = pixel(hi, 0, 0), bgLo = pixel(lo, 0, 0);
    const bh = inkBox(hi, bgHi, 60)!, bl = inkBox(lo, bgLo, 60)!;
    expect(bh, 'text drawn at DPR 2').toBeTruthy();
    expect(bl, 'text drawn at DPR 1').toBeTruthy();
    const ratio = (bh.x1 - bh.x0 + 1) / (bl.x1 - bl.x0 + 1);
    expect(ratio, 'text width ratio').toBeGreaterThan(1.8);
    expect(ratio, 'text width ratio').toBeLessThan(2.2);

    // …with edges as crisp per device pixel as at DPR 1. A 1x raster stretched to 2x would
    // spread each edge over two pixels and roughly halve this.
    const ch = edgeContrast(hi), cl = edgeContrast(lo);
    expect(ch, `edge contrast at DPR 2 (${ch.toFixed(0)}) vs DPR 1 (${cl.toFixed(0)})`).toBeGreaterThan(cl * 0.75);
    expect(ch).toBeGreaterThan(100);
  });
});
