// Theme: the toggle persists across reloads (`localStorage["xtt:theme"]`), the inline bootstrap
// in BaseLayout.astro resolves it before first paint (no flash of the wrong theme, on every
// page), and the canvas follows it.
import { pageTest as test, expect, waitForBoard, devSignIn, deselect, drawRect, expectExport, live, readPng, pixel, luma, rgbDist, type Page } from './fixtures';

test.use({ colorScheme: 'light' });

/** Record `<html data-theme>` the moment `<body>` appears: after the inline bootstrap in
 *  `<head>`, before any module script (board-ui.ts defines `window.xtt`) has run. */
async function watchFirstPaintTheme(page: Page) {
  await page.addInitScript(() => {
    const w = window as unknown as { __themeAtBody?: { theme: string | null; modulesRan: boolean } };
    const obs = new MutationObserver(() => {
      if (!document.body || w.__themeAtBody) return;
      w.__themeAtBody = {
        theme: document.documentElement.getAttribute('data-theme'),
                modulesRan: 'xtt' in window,
      };
      obs.disconnect();
    });
    obs.observe(document, { childList: true, subtree: true });
  });
}

async function themeAtBody(page: Page) {
  const r = await page.evaluate(() => (window as unknown as { __themeAtBody?: { theme: string | null; modulesRan: boolean } }).__themeAtBody);
  expect(r, 'observer saw <body> inserted').toBeTruthy();
  expect(r!.modulesRan, 'recorded before any module ran').toBe(false);
  return r!;
}

/** Canvas background, sampled on screen in an empty spot. */
async function canvasBg(page: Page) {
  const img = readPng(await page.screenshot({ clip: { x: 1000, y: 560, width: 4, height: 4 } }));
  return pixel(img, 1, 1);
}

/** The colour farthest from the background around the rectangle's left edge (its stroke). */
async function strokeColor(page: Page) {
  const img = readPng(await page.screenshot({ clip: { x: 290, y: 320, width: 20, height: 40 } }));
  const bg = pixel(img, 0, 0);
  let best = bg, d = -1;
  for (let y = 0; y < img.height; y++) for (let x = 0; x < img.width; x++) {
    const p = pixel(img, x, y);
    if (rgbDist(p, bg) > d) { d = rgbDist(p, bg); best = p; }
  }
  return best;
}

test.describe('theme', () => {
  test('the toggle persists across reload and the canvas follows it', async ({ me, board }) => {
    await watchFirstPaintTheme(me);
    await me.goto(`/b/${board}`);
    await waitForBoard(me);
    expect((await themeAtBody(me)).theme).toBe('light');
    await drawRect(me, 300, 280, 500, 400);
    await expectExport(me.request, board, (els) => live(els).length === 1, 'rectangle stored');
    await deselect(me);
    await me.mouse.move(1200, 100);
    await expect.poll(async () => luma(await canvasBg(me)), { message: 'light canvas' }).toBeGreaterThan(240);
    await expect.poll(async () => luma(await strokeColor(me)), { message: 'dark ink on light' }).toBeLessThan(90);

    await me.locator('button[data-action="toggle-theme"]').click();
    await expect(me.locator('html')).toHaveAttribute('data-theme', 'dark');
    expect(await me.evaluate(() => localStorage.getItem('xtt:theme'))).toBe('dark');
    expect(await me.evaluate(() => getComputedStyle(document.documentElement).colorScheme)).toBe('dark');
    await expect.poll(async () => luma(await canvasBg(me)), { message: 'dark canvas' }).toBeLessThan(40);
    await expect.poll(async () => luma(await strokeColor(me)), { message: 'light ink on dark' }).toBeGreaterThan(160);

    // Reload: dark from the first paint, and the renderer starts dark.
    await me.reload();
    await waitForBoard(me);
    expect((await themeAtBody(me)).theme).toBe('dark');
    await expect.poll(async () => luma(await canvasBg(me)), { message: 'dark canvas after reload' }).toBeLessThan(40);
    await expect.poll(async () => luma(await strokeColor(me))).toBeGreaterThan(160);

    // And back.
    await me.locator('button[data-action="toggle-theme"]').click();
    await expect(me.locator('html')).toHaveAttribute('data-theme', 'light');
    await me.reload();
    await waitForBoard(me);
    expect((await themeAtBody(me)).theme).toBe('light');
    await expect.poll(async () => luma(await canvasBg(me))).toBeGreaterThan(240);
  });

  for (const [pref, system, want] of [
    ['dark', 'light', 'dark'],
    ['light', 'dark', 'light'],
    [null, 'dark', 'dark'],
    [null, 'light', 'light'],
  ] as const) {
    test(`no flash: stored ${pref ?? 'nothing'}, system ${system} → ${want} on every page`, async ({ me, board }) => {
      // Signed in, so /boards and /account render rather than redirect to /login.
      await devSignIn(me, `Theme ${test.info().project.name}`);
      await me.emulateMedia({ colorScheme: system });
      if (pref) await me.addInitScript((p) => { try { localStorage.setItem('xtt:theme', p); } catch {} }, pref);
      await watchFirstPaintTheme(me);
      for (const path of [`/b/${board}`, '/login', '/boards', '/account', '/i/not-a-real-token']) {
        await me.goto(path, { waitUntil: 'domcontentloaded' });
        const first = await themeAtBody(me);
        expect(first.theme, `${path}: data-theme at first paint`).toBe(want);
        // The stylesheet (render-blocking) maps data-theme to color-scheme.
        await expect.poll(() => me.evaluate(() => getComputedStyle(document.documentElement).colorScheme), { message: `${path}: color-scheme` }).toBe(want);
      }
      // The board page keeps it once the client is up.
      await me.goto(`/b/${board}`);
      await waitForBoard(me);
      await expect(me.locator('html')).toHaveAttribute('data-theme', want);
      const bg = luma(await canvasBg(me));
      if (want === 'dark') expect(bg).toBeLessThan(40); else expect(bg).toBeGreaterThan(240);
    });
  }
});
