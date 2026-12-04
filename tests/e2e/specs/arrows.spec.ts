// Arrow binding: an arrow drawn between two shapes binds to both; moving a bound shape re-routes
// it, locally and on a peer; dragging the arrow on its own unbinds it.
import {
  test, expect, openBoard, drawRect, selectTool, drag, waitBoxes, waitExport, live, ofKind, absPoints, distToBox,
  type ExportedElement,
} from './fixtures';

type Bindings = { start: string | null; end: string | null };
const bindings = (e: ExportedElement) => e.bindings as Bindings;
const byId = (els: ExportedElement[], id: unknown) => live(els).find((e) => e.id === id)!;
const ends = (e: ExportedElement) => {
  const p = absPoints(e);
  return [p[0], p[p.length - 1]];
};
/** The arrow's ends sit on (within a few px of) the shapes they're bound to. */
const routed = (els: ExportedElement[], arrow: unknown, a: unknown, b: unknown) => {
  const [s, e] = ends(byId(els, arrow));
  return distToBox(byId(els, a), s) <= 6 && distToBox(byId(els, b), e) <= 6;
};

test.describe('arrow binding', () => {
  test('moving a bound shape re-routes the arrow, locally and on the peer', async ({ alice, bob, board, request }) => {
    await openBoard(alice, board);
    await openBoard(bob, board);
    await drawRect(alice, 300, 300, 400, 400); // A
    await drawRect(alice, 600, 300, 700, 400); // B
    let els = await waitBoxes(request, board, [[300, 300, 100, 100], [600, 300, 100, 100]]);
    const A = live(els).find((e) => e.transform!.x < 500)!.id;
    const B = live(els).find((e) => e.transform!.x > 500)!.id;

    // Arrow from inside A to inside B: bound at both ends.
    await selectTool(alice, 'arrow');
    await drag(alice, 350, 350, 650, 350);
    els = await waitExport(request, board, (els) => {
      const a = ofKind(els, 'Arrow')[0];
      return !!a && bindings(a).start === A && bindings(a).end === B;
    }, 'arrow bound to A and B');
    const arrow = ofKind(els, 'Arrow')[0].id;

    // Alice moves B down 100px: the arrow's end follows it.
    // (A press on an unselected shape selects it and drags it; no separate click, which
    // would make the press a double-click: a label edit.)
    await drag(alice, 650, 320, 650, 420);
    els = await waitExport(request, board, (els) =>
      Math.abs(byId(els, B).transform!.y - 400) <= 1.5 && routed(els, arrow, A, B) && ends(byId(els, arrow))[1].y > 380,
    'arrow re-routed to the moved B');
    expect(bindings(byId(els, arrow))).toEqual({ start: A, end: B });

    // Bob's replica has the re-routed arrow: clicking its new midpoint (50px off the old line)
    // selects it, so his panel shows the arrowheads group.
    const [s, e] = ends(byId(els, arrow));
    // (The server may have it a moment before Bob does: retry the click.)
    await expect(async () => {
      await bob.keyboard.press('Escape');
      await bob.mouse.click((s.x + e.x) / 2, (s.y + e.y) / 2);
      await expect(bob.locator('#style-panel [data-group="arrowheads"]')).toBeVisible({ timeout: 500 });
    }).toPass({ timeout: 10_000 });
    await expect(bob.locator('#sr-status')).toHaveText('Arrow selected');

    // Bob moves A up: his client re-routes the arrow's start (so he has the bindings too).
    await bob.keyboard.press('Escape');
    await drag(bob, 330, 320, 330, 220);
    els = await waitExport(request, board, (els) =>
      Math.abs(byId(els, A).transform!.y - 200) <= 1.5 && routed(els, arrow, A, B) && ends(byId(els, arrow))[0].y < 320,
    'arrow re-routed to the moved A by Bob');
  });

  test('dragging the arrow alone unbinds it; one-ended bindings', async ({ alice, board, request }) => {
    await openBoard(alice, board);
    await drawRect(alice, 300, 300, 400, 400); // A
    await drawRect(alice, 600, 300, 700, 400); // B
    let els = await waitBoxes(request, board, [[300, 300, 100, 100], [600, 300, 100, 100]]);
    const A = live(els).find((e) => e.transform!.x < 500)!.id;
    const B = live(els).find((e) => e.transform!.x > 500)!.id;

    // From empty canvas into B: only the end binds.
    await selectTool(alice, 'arrow');
    await drag(alice, 650, 600, 650, 350);
    els = await waitExport(request, board, (els) => {
      const a = ofKind(els, 'Arrow')[0];
      return !!a && bindings(a).start === null && bindings(a).end === B;
    }, 'one-ended arrow bound to B');
    const single = ofKind(els, 'Arrow')[0].id;

    await selectTool(alice, 'arrow');
    await drag(alice, 350, 350, 650, 350);
    els = await waitExport(request, board, (els) =>
      ofKind(els, 'Arrow').some((a) => bindings(a).start === A && bindings(a).end === B), 'arrow bound to A and B');
    const arrow = ofKind(els, 'Arrow').find((a) => a.id !== single)!.id;

    // Drag the (selected) arrow by its middle, away from both shapes: both bindings go.
    const [s, e] = ends(byId(els, arrow));
    const mid = { x: (s.x + e.x) / 2, y: (s.y + e.y) / 2 };
    await drag(alice, mid.x, mid.y, mid.x, mid.y + 150);
    // (Bindings drop at the drag's first move; wait for where it ends.)
    els = await waitExport(request, board, (els) => {
      const a = byId(els, arrow);
      return bindings(a).start === null && bindings(a).end === null && Math.abs(ends(a)[0].y - (s.y + 150)) <= 1;
    }, 'arrow moved and unbound');
    const free = byId(els, arrow);

    // Moving B now leaves the free arrow alone but still re-routes the one-ended arrow.
    await alice.keyboard.press('Escape');
    await drag(alice, 680, 320, 680, 220);
    els = await waitExport(request, board, (els) => Math.abs(byId(els, B).transform!.y - 200) <= 1.5, 'B moved');
    expect(byId(els, arrow).transform).toEqual(free.transform);
    expect(byId(els, arrow).points).toEqual(free.points);
    await expect.poll(async () => {
      const els = await waitExport(request, board, () => true, 'export');
      return distToBox(byId(els, B), ends(byId(els, single))[1]);
    }, { message: 'one-ended arrow follows B' }).toBeLessThanOrEqual(6);
  });
});
