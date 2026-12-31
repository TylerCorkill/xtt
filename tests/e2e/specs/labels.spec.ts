// Arrow labels (XTT-63): typed with the mouse or the keyboard, kept by the server.
import { test, expect, openBoard, waitForBoard, expectExport } from './fixtures';
import { arrowOf, drawArrow, middle } from './path-helpers';

test('label an arrow with the mouse, change it by keyboard, and keep it over a reload', async ({ alice, board }) => {
  await openBoard(alice, board);
  await drawArrow(alice);
  const editor = alice.locator('textarea#text-editor');
  const labelled = (text: string) =>
    expectExport(alice.request, board, (els) => arrowOf(els)?.text === text, `the arrow says ${text}`);

  const on = await middle(alice, board, 0);
  await alice.mouse.dblclick(on.x, on.y);
  await expect(editor).toBeVisible();
  await expect(editor).toHaveAttribute('data-kind', 'label');
  await alice.keyboard.type('places');
  await alice.mouse.click(900, 600); // click away, above the WebGL2 notice
  await expect(editor).toBeHidden();
  await labelled('places');

  // The arrow alone selected, then the keyboard only.
  await alice.mouse.click(on.x, on.y);
  await expect(alice.locator('#style-panel [data-group="font"]')).toBeVisible();
  await alice.keyboard.press('Enter');
  await expect(editor).toBeVisible();
  await expect(editor).toHaveValue('places');
  await alice.keyboard.type('contains');
  await alice.keyboard.press('Escape');
  await expect(editor).toBeHidden();
  await labelled('contains');

  await alice.reload();
  await waitForBoard(alice);
  await labelled('contains');
});
