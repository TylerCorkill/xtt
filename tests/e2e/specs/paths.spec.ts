// Hand-placed paths end to end (XTT-12, the 1.3 finish line): a dragged segment against
// dropped shapes, a reload, undo, a second person and a finger. A fresh page's camera maps the
// board to the screen 1:1.
import { PNG } from 'pngjs';
import { test, expect, openBoard, waitForBoard, prepContext, drawRect, drag, selectTool, exportBoard, expectExport, live,
  type Page, type ExportedElement } from './fixtures';
import { arrowOf, corners, waypointsOf, type Pt } from './path-helpers';

/** The elbow arrow between the two boxes: down out of the first, right into the second. */
const AUTOMATIC: Pt[] = [{ x: 420, y: 280 }, { x: 420, y: 460 }, { x: 660, y: 460 }];
/** Its level segment dragged up to y = 380, which leaves a short piece at the end. */
const LEVEL_MOVED: Pt[] = [{ x: 420, y: 280 }, { x: 420, y: 380 }, { x: 644, y: 380 }, { x: 644, y: 460 }, { x: 660, y: 460 }];
/** Its upright segment dragged to x = 520, which leaves a short piece at the start. */
const UPRIGHT_MOVED: Pt[] = [{ x: 420, y: 280 }, { x: 420, y: 296 }, { x: 520, y: 296 }, { x: 520, y: 460 }, { x: 660, y: 460 }];
/** On the dragged level segment, clear of the shape that gets dropped on it. */
const ON_DRAGGED = [{ x: 450, y: 380 }, { x: 620, y: 380 }];
/** On the dragged upright segment. */
const ON_UPRIGHT = [{ x: 520, y: 340 }, { x: 520, y: 420 }];

const backend = (page: Page, project: string) => expect(page.locator('body')).toHaveAttribute('data-backend', project);

/** Everything a path is made of, exactly as exported. */
const whole = (els: ExportedElement[]) => {
  const a = arrowOf(els);
  return { transform: a.transform, points: a.points, waypoints: waypointsOf(a) };
};
const serverPath = async (page: Page, board: string) => whole(await exportBoard(page.request, board));

const isPath = (els: ExportedElement[], want: Pt[]) => {
  const got = corners(arrowOf(els));
  return got.length === want.length && got.every((p, i) => Math.abs(p.x - want[i].x) < 0.05 && Math.abs(p.y - want[i].y) < 0.05);
};
const expectPath = (page: Page, board: string, want: Pt[], message: string) =>
  expectExport(page.request, board, (els) => !!arrowOf(els) && isPath(els, want), message);

/** Two boxes, an elbow arrow between them (left selected) and, apart, a shape to drop. */
async function setUp(page: Page, board: string) {
  await drawRect(page, 360, 200, 480, 280);
  await drawRect(page, 660, 420, 780, 500);
  await drawRect(page, 850, 600, 940, 660);
  await selectTool(page, 'arrow');
  await drag(page, 420, 240, 720, 460);
  await expectPath(page, board, AUTOMATIC, 'server has the elbow arrow');
  expect((arrowOf(await exportBoard(page.request, board)) as { routing: string }).routing).toBe('Elbow');
}

/** Select the arrow with a click on its upright segment. */
async function selectArrow(page: Page) {
  await page.mouse.click(420, 340);
  await expect(page.locator('#style-panel [data-group="routing"]')).toBeVisible();
}

/** Drag the selected arrow's level segment from y = 460 up to 380. */
const dragLevel = (page: Page) => drag(page, 540, 460, 540, 380);

/** Deselect and take the pointer (a remote cursor in another page) off the drawing. */
async function deselect(page: Page) {
  await page.keyboard.press('Escape');
  await page.mouse.move(1100, 700);
}

/** Drag the loose shape across the arrow's level segment, at height `y`, and release. */
async function dropShape(page: Page, board: string, y: number) {
  await deselect(page);
  await selectTool(page, 'select');
  await drag(page, 895, 630, 545, y);
  await expectExport(page.request, board, (els) => live(els).some((e) => e.kind === 'Rectangle' && e.transform!.x === 500 && e.transform!.y === y - 30),
    'the shape is across the path');
  await deselect(page);
}

/** The pixels of a 9×9 patch around `p`. */
async function patch(page: Page, p: Pt) {
  return PNG.sync.read(await page.screenshot({ clip: { x: p.x - 4, y: p.y - 4, width: 9, height: 9 } })).data;
}

/** Whether something is drawn in the patch around `p`: pixels unlike its first one. */
async function inked(page: Page, p: Pt) {
  const d = await patch(page, p);
  for (let i = 0; i < d.length; i += 4) {
    if (Math.abs(d[i] - d[0]) + Math.abs(d[i + 1] - d[1]) + Math.abs(d[i + 2] - d[2]) > 40) return true;
  }
  return false;
}

async function expectDrawnAt(pages: Page[], at: Pt[]) {
  for (const page of pages) {
    for (const p of at) await expect.poll(() => inked(page, p), { message: `a path at ${p.x},${p.y}` }).toBe(true);
  }
}

test('a dragged segment stays put when a shape is dropped on it', async ({ alice, bob, board }, info) => {
  await openBoard(alice, board);
  await openBoard(bob, board);
  await backend(alice, info.project.name);
  await backend(bob, info.project.name);
  await setUp(alice, board);

  // The same drop moves an automatic arrow out of the way.
  await dropShape(alice, board, 460);
  await expectExport(alice.request, board, (els) => !isPath(els, AUTOMATIC), 'the automatic arrow is routed round the shape');
  await alice.keyboard.press('ControlOrMeta+z');
  await expectPath(alice, board, AUTOMATIC, 'the drop is undone');

  await selectArrow(alice);
  await dragLevel(alice);
  await expectPath(alice, board, LEVEL_MOVED, 'the segment moved');
  const before = await serverPath(alice, board);
  expect(before.waypoints).toHaveLength(3);

  await dropShape(alice, board, 380);
  expect(await serverPath(alice, board)).toEqual(before);
  await expectDrawnAt([alice, bob], ON_DRAGGED);
});

test('a dragged segment survives a page reload', async ({ alice, bob, board }, info) => {
  await openBoard(alice, board);
  await openBoard(bob, board);
  await setUp(alice, board);
  await dragLevel(alice);
  await expectPath(alice, board, LEVEL_MOVED, 'the segment moved');
  await deselect(alice);
  const before = await serverPath(alice, board);

  await Promise.all([alice.reload(), bob.reload()]);
  await Promise.all([waitForBoard(alice), waitForBoard(bob)]);
  await backend(alice, info.project.name);
  await backend(bob, info.project.name);
  expect(await serverPath(alice, board)).toEqual(before);
  await expectDrawnAt([alice, bob], ON_DRAGGED);

  await dropShape(alice, board, 380);
  expect(await serverPath(alice, board)).toEqual(before);
  await expectDrawnAt([alice, bob], ON_DRAGGED);
});

test('one undo restores the automatic path', async ({ alice, board }, info) => {
  await openBoard(alice, board);
  await backend(alice, info.project.name);
  await setUp(alice, board);
  const automatic = await serverPath(alice, board);
  expect(automatic.waypoints).toHaveLength(0);
  await dragLevel(alice);
  await expectPath(alice, board, LEVEL_MOVED, 'the segment moved');

  await alice.keyboard.press('ControlOrMeta+z');
  await expectPath(alice, board, AUTOMATIC, 'undone');
  expect(await serverPath(alice, board)).toEqual(automatic);
});

test('two people dragging one after the other both end with the later path, and the first undo leaves it', async ({ alice, bob, board }, info) => {
  await openBoard(alice, board);
  await openBoard(bob, board);
  await backend(alice, info.project.name);
  await backend(bob, info.project.name);
  // Bob draws everything, so that Alice's only undo step is her drag.
  await setUp(bob, board);
  await expectDrawnAt([alice], [{ x: 540, y: 460 }]);
  await selectArrow(alice);
  await dragLevel(alice);
  await expectPath(alice, board, LEVEL_MOVED, "Alice's drag");
  await expectDrawnAt([bob], ON_DRAGGED);

  // Bob drags the upright segment of what Alice left.
  await drag(bob, 420, 340, 520, 340);
  await expectExport(bob.request, board, (els) => corners(arrowOf(els)).some((p) => p.x === 520), "Bob's drag");
  const later = await serverPath(bob, board);
  const laterPath = corners(arrowOf(await exportBoard(bob.request, board)));
  expect(laterPath.some((p) => p.y === 380), "Alice's segment is still where she put it").toBe(true);
  await expectDrawnAt([alice], [ON_UPRIGHT[0]]);

  await alice.keyboard.press('ControlOrMeta+z');
  await expect(alice.locator('#btn-undo')).toBeDisabled();
  // Time for anything the undo wrote to reach the server and Bob.
  await alice.waitForTimeout(500);
  expect(await serverPath(alice, board)).toEqual(later);
  await deselect(alice);
  await deselect(bob);
  // What is left of the level segment starts where Bob's upright one ends.
  await expectDrawnAt([alice, bob], [ON_UPRIGHT[0], ON_DRAGGED[1]]);
});

test('two people dragging at once both end with the same one of the two paths', async ({ alice, bob, board }, info) => {
  await openBoard(alice, board);
  await openBoard(bob, board);
  await backend(alice, info.project.name);
  await backend(bob, info.project.name);
  await setUp(bob, board);
  await expectDrawnAt([alice], [{ x: 540, y: 460 }]);
  await selectArrow(alice);

  // Both press before either moves: the level segment for Alice, the upright one for Bob.
  await alice.mouse.move(540, 460);
  await alice.mouse.down();
  await bob.mouse.move(420, 370);
  await bob.mouse.down();
  await alice.mouse.move(540, 380, { steps: 8 });
  await bob.mouse.move(520, 370, { steps: 8 });
  await alice.mouse.up();
  await bob.mouse.up();

  const either = (els: ExportedElement[]) => (isPath(els, LEVEL_MOVED) ? LEVEL_MOVED : isPath(els, UPRIGHT_MOVED) ? UPRIGHT_MOVED : null);
  await expectExport(alice.request, board, (els) => either(els) !== null, "one person's whole path");
  await deselect(alice);
  await deselect(bob);
  await alice.waitForTimeout(500);
  const els = await exportBoard(alice.request, board);
  const won = either(els)!;
  expect(won, "one person's whole path, not a mix").not.toBeNull();
  expect(whole(els).waypoints).toHaveLength(won.length - 2);
  // Both screens show the winner's segment and not the loser's.
  const [here, gone] = won === LEVEL_MOVED ? [ON_DRAGGED, ON_UPRIGHT] : [ON_UPRIGHT, ON_DRAGGED];
  await expectDrawnAt([alice, bob], here);
  for (const page of [alice, bob]) {
    for (const p of gone) await expect.poll(() => inked(page, p), { message: `nothing at ${p.x},${p.y}` }).toBe(false);
  }
});

test('a touch drag from 15 px off a segment moves it and does not pan', async ({ browser, board }, info) => {
  const ctx = await browser.newContext({ viewport: { width: 1280, height: 800 }, hasTouch: true });
  await prepContext(ctx, 'Tess', info);
  const page = await ctx.newPage();
  await openBoard(page, board);
  await backend(page, info.project.name);
  await setUp(page, board);
  await deselect(page);
  await selectTool(page, 'select');

  const cdp = await ctx.newCDPSession(page);
  const touch = (type: 'touchStart' | 'touchMove' | 'touchEnd', p?: Pt) =>
    cdp.send('Input.dispatchTouchEvent', { type, touchPoints: p ? [p] : [] });
  await touch('touchStart', { x: 420, y: 340 });
  await touch('touchEnd');
  await expect(page.locator('#style-panel [data-group="routing"]')).toBeVisible();
  // The left edge of the first box, which a pan would take away.
  const edge = { x: 360, y: 260 };
  const before = await patch(page, edge);

  // 15 px under the level segment.
  await touch('touchStart', { x: 540, y: 475 });
  for (let i = 1; i <= 8; i++) await touch('touchMove', { x: 540, y: 475 - 10 * i });
  await touch('touchEnd');
  await expectPath(page, board, LEVEL_MOVED, 'the segment moved');
  expect((await serverPath(page, board)).waypoints).toHaveLength(3);
  expect((await patch(page, edge)).equals(before), 'the board did not pan').toBe(true);
  await ctx.close();
});
