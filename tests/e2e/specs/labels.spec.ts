// Arrow labels (XTT-63): typed with the mouse or the keyboard, kept by the server.
import { test, expect, openBoard, waitForBoard, expectExport, selectTool, drag, drawRect, type Page } from './fixtures';
import {
  signIn, userName, ready, elements, centre, pathOf, ownCopy, exportPng, thumbnail, svgTexts, type El,
} from './finish-helpers';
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

/* ---- Finish line (XTT-68): a composition keeps its label and heads when a shape moves ---- */

/** What the arrow carries that everyone must agree on. */
const carried = (a: El) => ({
  text: a.text, heads: a.arrowheads, bindings: a.bindings, routing: a.routing,
  points: pathOf(a).map((p) => [Math.round(p.x), Math.round(p.y)]),
});
/** Whether the longest segment of the arrow is level. */
function longestIsLevel(a: El) {
  const path = pathOf(a);
  const [p, q] = path.slice(1).map((b, i) => [path[i], b]).sort(([a, b], [c, d]) =>
    Math.hypot(d.x - c.x, d.y - c.y) - Math.hypot(b.x - a.x, b.y - a.y))[0];
  return Math.abs(p.y - q.y) < 0.01;
}

test('a labelled composition reads the same after its shapes move, for both people, in the PNG and the thumbnail', async ({ alice, bob, board }, info) => {
  test.setTimeout(150_000);
  await signIn(alice, userName('Owner', info), `/b/${board}`);
  await ready(alice);
  await alice.locator('button[data-action="share"]').click();
  await alice.locator('#share-invite-create').click();
  await expect(alice.locator('#share-invite-url')).toHaveValue(/\/i\/[A-Za-z0-9_-]+$/);
  const invite = new URL(await alice.locator('#share-invite-url').inputValue()).pathname;
  await alice.keyboard.press('Escape');
  await signIn(bob, userName('Member', info), invite);
  await bob.locator('#invite-join').click();
  await bob.waitForURL((u) => u.pathname === `/b/${board}`);
  await ready(bob);

  const [from, to] = [{ x: 350, y: 190 }, { x: 700, y: 230 }];
  await drawRect(alice, 300, 150, 400, 230);
  await drawRect(alice, 650, 190, 750, 270);
  await selectTool(alice, 'arrow');
  await drag(alice, from.x, from.y, to.x, to.y);

  const arrowIn = (els: El[]) => els.find((e) => e.kind === 'Arrow');
  /** The server's arrow passes `ready`, and both people's own copies match it. */
  async function agreed(step: string, check: (a: El) => void) {
    await expect(async () => {
      const els = await elements(alice.request, board);
      const a = arrowIn(els)!;
      expect(a, step).toBeTruthy();
      const rects = els.filter((e) => e.kind === 'Rectangle').map((e) => JSON.stringify(e.id));
      expect(rects).toHaveLength(2);
      for (const id of rects) expect(JSON.stringify(a.bindings), `${step}: attached to both`).toContain(id);
      expect(a.routing).toBe('Elbow');
      check(a);
      for (const [i, page] of [alice, bob].entries()) {
        const own = arrowIn(await ownCopy(page));
        expect(own && carried(own), `${step}: copy of person ${i + 1}`).toEqual(carried(a));
      }
    }).toPass({ timeout: 10_000 });
  }
  await agreed('drawn', (a) => expect(a.arrowheads).toEqual({ start: 'None', end: 'Arrow' }));

  await selectTool(alice, 'arrow');
  await alice.keyboard.press('v');
  const head = async (end: 'start' | 'end', value: string) => {
    await alice.locator(`#style-panel [data-head-end="${end}"]`).click();
    await alice.locator(`#head-menu-${end} [data-value="${value}"]`).click();
  };
  // Click the arrow (between the shapes) to select it.
  const onLine = () => elements(alice.request, board).then((els) => {
    const path = pathOf(arrowIn(els)!);
    return { x: (path[0].x + path[1].x) / 2, y: (path[0].y + path[1].y) / 2 };
  });
  let at = await onLine();
  await alice.mouse.click(at.x, at.y);
  await head('start', 'filled-diamond');
  await head('end', 'none');
  const heads = { start: 'FilledDiamond', end: 'None' };
  await agreed('heads', (a) => expect(a.arrowheads).toEqual(heads));

  at = await onLine();
  await alice.mouse.dblclick(at.x, at.y);
  const editor = alice.locator('textarea#text-editor');
  await expect(editor).toBeVisible();
  await alice.keyboard.type('1..*');
  await alice.keyboard.press('Escape');
  await expect(editor).toBeHidden();
  // The arrow is still selected, and its label can now be sized.
  await expect(alice.locator('#style-panel [data-group="font"]')).toBeVisible();
  const labelled = (a: El) => { expect(a.arrowheads).toEqual(heads); expect(a.text).toBe('1..*'); };
  await agreed('typed', (a) => { labelled(a); expect(longestIsLevel(a), 'longest segment is level').toBe(true); });

  /** The PNG and the thumbnail as they are now; the thumbnail's label and heads are checked. */
  async function pictures(step: string) {
    await selectTool(alice, 'select');
    await alice.keyboard.press('Escape');
    await alice.mouse.move(1270, 400);
    await alice.screenshot({ path: info.outputPath(`app-${step}.png`) });
    await exportPng(alice, info, `export-${step}`);
    const svg = await thumbnail(alice.request, board, info, `thumb-${step}`);
    expect(svgTexts(svg), 'thumbnail label').toEqual(['1..*']);
    const start = pathOf(arrowIn(await elements(alice.request, board))!)[0];
    // One filled closed head, starting at the arrow's start; nothing at its end.
    const filled = [...svg.matchAll(/<path d="(M[^"]*Z)"[^>]*class="t"/g)];
    expect(filled, 'filled heads').toHaveLength(1);
    const corners = [...filled[0][1].matchAll(/[ML](-?[\d.]+) (-?[\d.]+)/g)];
    expect(Math.min(...corners.map((c) => Math.hypot(Number(c[1]) - start.x, Number(c[2]) - start.y))), 'its tip is at the start').toBeLessThan(2);
    // The arrow's group holds its line and that head alone.
    const group = svg.match(/<g fill="none"[^>]*>(.*?)<\/g>/)![1];
    expect(group.match(/<(path|circle)/g), group).toHaveLength(2);
    await info.attach(`app-${step}.png`, { path: info.outputPath(`app-${step}.png`), contentType: 'image/png' });
    await alice.goto('/boards');
    const card = alice.locator(`#boards-grid [data-board-id="${board}"] .board-thumb`);
    await expect(card).toHaveAttribute('data-thumb', 'ready');
    await alice.locator(`#boards-grid [data-board-id="${board}"]`).screenshot({ path: info.outputPath(`card-${step}.png`) });
    await alice.goto(`/b/${board}`);
    await ready(alice);
  }
  await pictures('before');

  // Move the second shape down and left, so the longest segment turns upright.
  const second = (await elements(alice.request, board)).filter((e) => e.kind === 'Rectangle')
    .sort((a, b) => a.transform.x - b.transform.x)[1];
  await selectTool(alice, 'select');
  const c = centre(second);
  // An unfilled rectangle is dragged by its outline.
  await drag(alice, c.x, second.transform.y, c.x - 200, second.transform.y + 230);
  await agreed('moved', (a) => { labelled(a); expect(longestIsLevel(a), 'longest segment is upright').toBe(false); });
  await pictures('after');

  for (const page of [alice, bob]) {
    await page.reload();
    await ready(page);
  }
  await agreed('reloaded', (a) => { labelled(a); expect(longestIsLevel(a)).toBe(false); });
});
