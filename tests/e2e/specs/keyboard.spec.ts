// Shaping an arrow's path from the keyboard (XTT-11).
import { test, expect, openBoard, waitForBoard, drawRect, selectTool, exportBoard, expectExport, type Page } from './fixtures';
import { arrowOf, corners, drawArrow, type Pt } from './path-helpers';

const status = (p: Page) => p.locator('#sr-status');
const canvasFocused = (p: Page) => p.evaluate(() => document.activeElement?.id === 'board');

async function expectPath(page: Page, board: string, want: Pt[]) {
  const round = (ps: Pt[]) => ps.map((p) => [Math.round(p.x * 100) / 100, Math.round(p.y * 100) / 100]);
  await expect.poll(async () => round(corners(arrowOf(await exportBoard(page.request, board)))), { message: 'exported points' })
    .toEqual(round(want));
}

test('choose, move and reset a segment with the keyboard alone', async ({ alice, board }) => {
  await openBoard(alice, board);
  await drawArrow(alice);
  await expectExport(alice.request, board, (els) => !!arrowOf(els), 'server has the arrow');
  const [a, c, b] = corners(arrowOf(await exportBoard(alice.request, board)));
  await alice.reload();
  await waitForBoard(alice);

  // From here on, keys only.
  await alice.keyboard.press('Tab');
  expect(await canvasFocused(alice)).toBe(true);
  await alice.keyboard.press('ControlOrMeta+a');
  await expect(status(alice)).toHaveText('Arrow selected');
  const level = Math.abs(a.y - c.y) < 0.01;
  await alice.keyboard.press('Tab');
  await expect(status(alice)).toHaveText(/^Arrow start, /);
  await alice.keyboard.press('Tab');
  await expect(status(alice)).toHaveText(`Segment 1 of 2, ${level ? 'horizontal' : 'vertical'}`);

  // Move it by 10. A short piece stays at its end, so it is now the third segment.
  await alice.keyboard.press(level ? 'Shift+ArrowDown' : 'Shift+ArrowRight');
  const at = (level ? a.y : a.x) + 10;
  await expect(status(alice)).toHaveText(`Segment 3 of 4 moved to ${level ? 'y' : 'x'} ${Math.round(at * 100) / 100}`);
  const piece = level ? { x: a.x + Math.sign(c.x - a.x) * 16, y: a.y } : { x: a.x, y: a.y + Math.sign(c.y - a.y) * 16 };
  const moved = level
    ? [a, piece, { x: piece.x, y: at }, { x: c.x, y: at }, b]
    : [a, piece, { x: at, y: piece.y }, { x: at, y: c.y }, b];
  await expectPath(alice, board, moved);

  await alice.keyboard.press('Backspace');
  await expect(status(alice)).toHaveText('Segment 3 reset, 2 segments');
  await expectPath(alice, board, [a, c, b]);
  expect(await canvasFocused(alice)).toBe(true);

  // Past the arrow's end, focus moves on into the page.
  await alice.keyboard.press('Tab');
  await expect(status(alice)).toHaveText(/^Arrow end, /);
  await alice.keyboard.press('Tab');
  expect(await canvasFocused(alice)).toBe(false);
});

test('Tab moves focus as usual with a rectangle selected, and from a toolbar button', async ({ alice, board }) => {
  await openBoard(alice, board);
  await drawRect(alice, 800, 500, 900, 600);
  await alice.locator('#board').focus();
  await alice.keyboard.press('Tab');
  expect(await canvasFocused(alice)).toBe(false);

  await drawArrow(alice);
  const select = alice.locator('#toolbar button[data-tool="select"]');
  await select.focus();
  await alice.keyboard.press('Tab');
  await expect(select).not.toBeFocused();
  expect(await canvasFocused(alice)).toBe(false);
  await expect(status(alice)).not.toContainText('Segment');
});

test('attach and pin an arrow end with the keyboard alone', async ({ alice, board }) => {
  await openBoard(alice, board);
  await drawRect(alice, 750, 450, 900, 550);
  await drawArrow(alice);
  await expectExport(alice.request, board, (els) => els.length === 2 && !!arrowOf(els), 'server has both');
  await alice.reload();
  await waitForBoard(alice);
  const say = async (key: string, want: string | RegExp) => {
    await alice.keyboard.press(key);
    await expect(status(alice)).toHaveText(want);
  };
  // The pointer only selects the arrow (a press on its first segment).
  const [a, c] = corners(arrowOf(await exportBoard(alice.request, board)));
  await selectTool(alice, 'select');
  await alice.mouse.click((a.x + c.x) / 2, (a.y + c.y) / 2);
  await alice.locator('#board').focus();

  await say('Tab', 'Arrow start, free');
  await say('Tab', /^Segment 1 of 2, /);
  await say('Tab', /^Segment 2 of 2, /);
  await say('Tab', 'Arrow end, free');
  await say('Enter', 'Arrow end, attached to Rectangle, 1 of 1');
  await say('Enter', 'Arrow end, attached to Rectangle');
  await say('ArrowDown', /^End pinned\. \w+ side, \d+%$/);

  const ends = async () => {
    const arrow = arrowOf(await exportBoard(alice.request, board));
    return { bindings: arrow.bindings, anchors: arrow.anchors };
  };
  await expect.poll(async () => !!(await ends()).anchors.end).toBe(true);
  const before = await ends();
  await alice.reload();
  await waitForBoard(alice);
  expect(await ends()).toEqual(before);
});

test('the help dialog lists the arrow keys', async ({ alice, board }) => {
  await openBoard(alice, board);
  await selectTool(alice, 'select');
  await alice.locator('button[data-action="help"]').click();
  const rows = alice.locator('#help-dialog dt');
  for (const name of [
    'Next / previous arrow end or segment', 'Move segment', 'Reset segment', 'Move arrow end', 'Unpin, then detach',
    'Delete arrow', 'Attach arrow end', 'Stop picking / let go / deselect',
  ]) {
    await expect(rows.filter({ hasText: name })).toBeVisible();
  }
});
