// Style panel on a multi-selection: every control applies to the whole selection as one undo
// step, and the result reaches a peer (whose own style panel then shows it).
import {
  test, expect, openBoard, selectTool, drag, waitBoxes, waitExport, live, rgba, pickStyle, setOpacity, panelState,
  type ExportedElement,
} from './fixtures';

type Control = { name: string; apply: (p: import('@playwright/test').Page) => Promise<void>; get: (e: ExportedElement) => unknown; want: unknown };

const RED = '#dd3438ff';
const BLUE_FILL = '#cae2ffff';

const controls: Control[] = [
  { name: 'stroke color', apply: (p) => pickStyle(p, 'stroke', RED), get: (e) => e.stroke_color, want: rgba(RED) },
  { name: 'fill', apply: (p) => pickStyle(p, 'fill', BLUE_FILL), get: (e) => e.fill_color, want: rgba(BLUE_FILL) },
  { name: 'stroke width', apply: (p) => pickStyle(p, 'width', '4'), get: (e) => e.stroke_width, want: 4 },
  { name: 'stroke style', apply: (p) => pickStyle(p, 'dash', 'dashed'), get: (e) => e.stroke_style, want: 'Dashed' },
  { name: 'font size', apply: (p) => pickStyle(p, 'font', '28'), get: (e) => e.font_size, want: 28 },
  { name: 'opacity', apply: (p) => setOpacity(p, 50), get: (e) => e.opacity, want: 0.5 },
];

test('every style control applies to a multi-selection as one undo step and reaches a peer', async ({ alice, bob, board, request }) => {
  await openBoard(alice, board);
  await openBoard(bob, board);
  // x ≥ 260 keeps clear of the style panel.
  for (const [tool, x] of [['rectangle', 300], ['ellipse', 480], ['diamond', 660]] as const) {
    await selectTool(alice, tool);
    await drag(alice, x, 250, x + 120, 330);
  }
  await waitBoxes(request, board, [[300, 250, 120, 80], [480, 250, 120, 80], [660, 250, 120, 80]]);
  await alice.keyboard.press('ControlOrMeta+a');
  await expect(alice.locator('#sr-status')).toHaveText('3 elements selected');

  const same = (els: ExportedElement[], c: Control, v: unknown) =>
    live(els).length === 3 && live(els).every((e) => JSON.stringify(c.get(e)) === JSON.stringify(v));
  for (const c of controls) {
    const before = c.get(live(await waitExport(request, board, (els) => live(els).length === 3, 'board'))[0]);
    expect(JSON.stringify(before), `${c.name} starts different`).not.toBe(JSON.stringify(c.want));
    await c.apply(alice);
    await waitExport(request, board, (els) => same(els, c, c.want), `${c.name} applied to all three`);
    // One undo reverts all three; one redo re-applies all three.
    await alice.keyboard.press('ControlOrMeta+z');
    await waitExport(request, board, (els) => same(els, c, before), `${c.name}: one undo reverts all three`);
    await alice.keyboard.press('ControlOrMeta+Shift+z');
    await waitExport(request, board, (els) => same(els, c, c.want), `${c.name}: redo re-applies to all three`);
  }

  // Bob selects everything: his panel shows every value, unmixed.
  await bob.mouse.click(700, 600);
  await bob.keyboard.press('ControlOrMeta+a');
  await expect(bob.locator('#sr-status')).toHaveText('3 elements selected');
  const want = { stroke: [RED], fill: [BLUE_FILL], width: ['4'], dash: ['dashed'], font: ['28'], opacity: '50' };
  await expect.poll(() => panelState(bob), { message: "Bob's style panel shows Alice's styles" }).toEqual(want);
  // And for each one on its own.
  for (const x of [310, 540, 720]) {
    await bob.keyboard.press('Escape');
    await bob.mouse.click(x, 290);
    await expect(bob.locator('#style-panel [data-group="layers"]')).toBeVisible();
    await expect.poll(() => panelState(bob), { message: `Bob's panel for the shape at x=${x}` }).toEqual(want);
  }
});
