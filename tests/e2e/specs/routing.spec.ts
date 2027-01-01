// Elbow arrows end to end: two people on one board (the release's finish line), and the style
// panel's Straight / Elbow choice with a mouse, a keyboard and a touch screen.
import { PNG } from 'pngjs';
import { test, expect, openBoard, waitForBoard, prepContext, drawRect, drag, selectTool, exportBoard, expectExport, live, skipOrFail,
  type Page, type ExportedElement } from './fixtures';

type Pt = { x: number; y: number };
type Arrow = ExportedElement & { routing: 'Straight' | 'Elbow'; points: Pt[] };

const arrowsOf = (els: ExportedElement[]) => live(els).filter((e) => e.kind === 'Arrow') as Arrow[];

/** The arrow's corner points on the board (an elbow arrow is never rotated). */
const corners = (a: Arrow): Pt[] => a.points.map((p) => ({ x: a.transform!.x + p.x, y: a.transform!.y + p.y }));

const upright = (pts: Pt[]) =>
  pts.slice(1).every((p, i) => Math.abs(p.x - pts[i].x) < 0.01 || Math.abs(p.y - pts[i].y) < 0.01);

/** Two boxes, and an arrow drawn from the first to the second. */
async function drawLinked(page: Page) {
  await drawRect(page, 360, 200, 480, 280);
  await drawRect(page, 660, 420, 780, 500);
  await selectTool(page, 'arrow');
  await drag(page, 420, 240, 720, 460);
}

/** The 9×9 screen pixels around each of `at`. A fresh page's camera maps board to screen 1:1. */
async function patches(page: Page, at: Pt[]): Promise<Buffer[]> {
  const out: Buffer[] = [];
  for (const p of at) {
    const shot = await page.screenshot({ clip: { x: Math.round(p.x) - 4, y: Math.round(p.y) - 4, width: 9, height: 9 } });
    out.push(PNG.sync.read(shot).data);
  }
  return out;
}

/** Pixels that stand out from the patch's first one. */
const ink = (d: Buffer) => {
  let n = 0;
  for (let i = 0; i < d.length; i += 4) {
    if (Math.abs(d[i] - d[0]) + Math.abs(d[i + 1] - d[1]) + Math.abs(d[i + 2] - d[2]) > 40) n++;
  }
  return n;
};

/** Both pages draw the same pixels all along the path, and there is a path there. */
async function expectSamePath(a: Page, b: Page, pts: Pt[]) {
  // Two places on each segment, clear of the rounded bends and of the tips.
  const at = pts.slice(1).flatMap((q, i) => [0.35, 0.65].map((f) => ({ x: pts[i].x + (q.x - pts[i].x) * f, y: pts[i].y + (q.y - pts[i].y) * f })));
  await expect.poll(async () => {
    const [pa, pb] = [await patches(a, at), await patches(b, at)];
    return pa.every((p, i) => ink(p) > 0 && p.equals(pb[i]));
  }, { message: 'the same path in both pages' }).toBe(true);
}

/** Drop the selection and take the pointer (a remote cursor in the other page) off the drawing. */
async function deselect(page: Page) {
  await page.keyboard.press('Escape');
  await page.mouse.move(1100, 700);
}

test('two people see the same elbow arrow, after a move and after a reload', async ({ alice, bob, board, request }) => {
  await openBoard(alice, board);
  await openBoard(bob, board);
  await drawLinked(alice);
  await expectExport(request, board, (els) => arrowsOf(els).some((a) => a.routing === 'Elbow'), 'server has an elbow arrow');
  const drawn = corners(arrowsOf(await exportBoard(request, board))[0]);

  // Move the second box; the arrow follows. The arrow is deselected first and the box taken
  // by its lower half: the arrow's tip is on the box's left side.
  await selectTool(alice, 'select');
  await deselect(alice);
  await drag(alice, 750, 480, 690, 580);
  await deselect(alice);
  // The server sees the drag as it goes: wait for where it ends, the box and then the arrow.
  await expectExport(request, board, (els) => {
    const box = live(els).find((e) => e.kind === 'Rectangle' && e.transform!.x === 600 && e.transform!.y === 520);
    const tip = corners(arrowsOf(els)[0]).at(-1)!;
    const on = (v: number, from: number, to: number) => v >= from - 0.01 && v <= to + 0.01;
    const edge = (v: number, from: number, to: number) => Math.abs(v - from) < 0.01 || Math.abs(v - to) < 0.01;
    return !!box && on(tip.x, 600, 720) && on(tip.y, 520, 600) && (edge(tip.x, 600, 720) || edge(tip.y, 520, 600));
  }, 'the box has moved and the arrow is on it');
  expect(corners(arrowsOf(await exportBoard(request, board))[0])).not.toEqual(drawn);

  const path = corners(arrowsOf(await exportBoard(request, board))[0]);
  expect(path.length).toBeGreaterThan(2);
  expect(upright(path), `horizontal and vertical segments only: ${JSON.stringify(path)}`).toBe(true);
  await expectSamePath(alice, bob, path);

  await Promise.all([alice.reload(), bob.reload()]);
  await Promise.all([waitForBoard(alice), waitForBoard(bob)]);
  expect(corners(arrowsOf(await exportBoard(request, board))[0])).toEqual(path);
  await expectSamePath(alice, bob, path);
});

test.describe('arrow type', () => {
  const straightButton = (p: Page) => p.getByRole('button', { name: 'Straight arrow' });
  const elbowButton = (p: Page) => p.getByRole('button', { name: 'Elbow arrow' });

  async function expectRouting(page: Page, board: string, routing: Arrow['routing']) {
    await expectExport(page.request, board, (els) => {
      const a = arrowsOf(els)[0];
      if (a?.routing !== routing) return false;
      return routing === 'Straight' ? a.points.length === 2 && !upright(corners(a)) : upright(corners(a));
    }, `the arrow is ${routing}`);
    await expect(straightButton(page)).toHaveAttribute('aria-pressed', String(routing === 'Straight'));
    await expect(elbowButton(page)).toHaveAttribute('aria-pressed', String(routing === 'Elbow'));
  }

  test('switches with the mouse and with Tab, Enter and Space, and is kept', async ({ alice, board }) => {
    await openBoard(alice, board);
    await drawLinked(alice);
    // The arrow just drawn is selected.
    await expectRouting(alice, board, 'Elbow');

    await straightButton(alice).click();
    await expectRouting(alice, board, 'Straight');

    await alice.keyboard.press('Tab');
    await expect(elbowButton(alice)).toBeFocused();
    await alice.keyboard.press('Enter');
    await expectRouting(alice, board, 'Elbow');

    await alice.keyboard.press('Shift+Tab');
    await expect(straightButton(alice)).toBeFocused();
    await alice.keyboard.press('Space');
    await expectRouting(alice, board, 'Straight');
    await expect(alice.locator('body')).not.toHaveAttribute('data-panning', 'true');

    const before = arrowsOf(await exportBoard(alice.request, board))[0];
    await alice.reload();
    await waitForBoard(alice);
    const after = arrowsOf(await exportBoard(alice.request, board))[0];
    expect([after.routing, after.points, after.transform]).toEqual(['Straight', before.points, before.transform]);
  });

  test('Space still pans after a mouse click on a button', async ({ alice, board }) => {
    await openBoard(alice, board);
    await drawLinked(alice);
    await straightButton(alice).click();
    await expectRouting(alice, board, 'Straight');
    // Keyboard focus first, then a mouse click on the focused button: that counts as the mouse.
    await alice.keyboard.press('Tab');
    await elbowButton(alice).click();
    await expectRouting(alice, board, 'Elbow');

    await alice.keyboard.down('Space');
    await expect(alice.locator('body')).toHaveAttribute('data-panning', 'false');
    await alice.mouse.move(900, 600);
    await alice.mouse.down();
    await alice.mouse.move(950, 640, { steps: 4 });
    await expect(alice.locator('body')).toHaveAttribute('data-panning', 'true');
    await alice.mouse.up();
    await alice.keyboard.up('Space');
    await expectRouting(alice, board, 'Elbow');
  });

  for (const touch of [false, true]) {
    test(`segmented buttons are ${touch ? 'at least 40px on a touch screen' : '30px high for a mouse'}`, async ({ browser, board }, info) => {
      const ctx = await browser.newContext({ viewport: { width: 1280, height: 800 }, hasTouch: touch, isMobile: touch });
      await prepContext(ctx, 'Tess', info);
      const page = await ctx.newPage();
      await openBoard(page, board);
      await drawLinked(page);
      await selectTool(page, 'text');
      await page.mouse.click(900, 300);
      await page.keyboard.type('hi');
      await page.keyboard.press('Escape');
      await selectTool(page, 'select');
      await page.keyboard.press('ControlOrMeta+a');
      // Desktop and tablet keep the side panel; the narrow widths use the bottom sheet.
      for (const [width, height] of [[1280, 800], [700, 900], [375, 812]]) {
        await page.setViewportSize({ width, height });
        const buttons = page.locator('#style-panel .segmented .seg:visible');
        // Width, dash, arrow type, arrowhead ends, font, layers and actions.
        await expect(buttons).toHaveCount(3 + 3 + 2 + 2 + 4 + 4 + 2);
        for (const b of await buttons.all()) {
          const box = (await b.boundingBox())!;
          const name = `${await b.getAttribute('aria-label')} at ${width}px`;
          if (touch) {
            expect(box.width, name).toBeGreaterThanOrEqual(40);
            expect(box.height, name).toBeGreaterThanOrEqual(40);
          } else {
            expect(box.height, name).toBe(30);
          }
        }
      }
      await ctx.close();
    });
  }

  test('Enter follows a keyboard-focused link in the access gate', async ({ alice, bob, board, request }) => {
    const cfg = await (await request.get('/api/auth/config')).json();
    skipOrFail(!cfg.enabled_providers.includes('dev'), 'server was started without XTT_DEV_LOGIN=1');
    // Alice claims the board, so it is private.
    await alice.goto(`/login?next=/b/${board}`);
    await alice.locator('#login-dev-name').fill('Alice');
    await alice.locator('#login-dev button[type=submit]').click();
    await alice.waitForURL((u) => u.pathname === `/b/${board}`);
    await waitForBoard(alice);

    await bob.goto(`/b/${board}`);
    const link = bob.locator('#access-gate-signin');
    await expect(link).toBeVisible();
    for (let i = 0; i < 40 && !(await link.evaluate((e) => e === document.activeElement)); i++) {
      await bob.keyboard.press('Tab');
    }
    await expect(link).toBeFocused();
    await bob.keyboard.press('Enter');
    await bob.waitForURL((u) => u.pathname === '/login');
  });
});
