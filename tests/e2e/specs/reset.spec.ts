// Reset path (XTT-10): from the style panel and the right-click menu, and between two people.
import { test, expect, openBoard, expectExport, type Page } from './fixtures';
import { arrowOf, drawArrow, dragSegment, middle, waypointsOf } from './path-helpers';

const resetButton = (p: Page) => p.locator('#style-panel button[data-action="reset-path"]');
const resetItem = (p: Page) => p.locator('#context-menu [data-action="reset-path"]');

/** An elbow arrow with a dragged middle segment, left selected. */
async function bentArrow(page: Page, board: string) {
  await drawArrow(page);
  await dragSegment(page, board, 1, -80);
}

const noBends = (board: string, page: Page) =>
  expectExport(page.request, board, (els) => waypointsOf(arrowOf(els)).length === 0, 'the server has no bends');

test('reset from the panel and from the right-click menu', async ({ alice, board }) => {
  await openBoard(alice, board);
  await drawArrow(alice);
  await expect(resetButton(alice)).toBeHidden();
  const at = await middle(alice, board, 0);
  await alice.mouse.click(at.x, at.y, { button: 'right' });
  await expect(alice.locator('#context-menu')).toBeVisible();
  await expect(resetItem(alice)).toBeHidden();
  await alice.keyboard.press('Escape');
  // Escape let go of the arrow too: select it again.
  await alice.mouse.click(at.x, at.y);

  await dragSegment(alice, board, 1, -80);
  await resetButton(alice).click();
  await noBends(board, alice);
  await expect(alice.locator('#board')).toBeFocused();
  await expect(alice.locator('#sr-status')).toHaveText('Path reset');
  await expect(resetButton(alice)).toBeHidden();

  await dragSegment(alice, board, 1, -80);
  const on = await middle(alice, board, 0);
  await alice.mouse.click(on.x, on.y, { button: 'right' });
  await expect(resetItem(alice)).toBeVisible();
  // The arrow keys reach every visible item.
  const visible = alice.locator('#context-menu [role="menuitem"]:visible:not([disabled])');
  const names = await visible.allInnerTexts();
  const reached: string[] = [];
  for (let i = 0; i < names.length; i++) {
    reached.push(await alice.evaluate(() => (document.activeElement as HTMLElement).innerText));
    await alice.keyboard.press('ArrowDown');
  }
  expect(reached).toEqual(names);
  await resetItem(alice).click();
  await noBends(board, alice);
  await expect(alice.locator('#board')).toBeFocused();
  await expect(alice.locator('#sr-status')).toHaveText('Path reset');
});

test("someone else's reset hides the button", async ({ alice, bob, board }) => {
  await openBoard(alice, board);
  await openBoard(bob, board);
  await bentArrow(alice, board);
  await expect(resetButton(alice)).toBeVisible();
  const on = await middle(alice, board, 0);
  await bob.mouse.click(on.x, on.y);
  await resetButton(bob).click();
  await expect(resetButton(alice)).toBeHidden();
});
