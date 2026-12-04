// Board editing with the select tool: selection, move/resize/rotate, nudge, copy/paste,
// duplicate, z-order and locking. Board state is read from the export API; a fresh board's
// camera maps world = screen (zoom 100%, origin at the canvas' top-left).
import {
  test, expect, openBoard, drawRect, drag, waitExport, waitBoxes, live, paintOrder,
  shiftClick, contextAction, selectTool, pickStyle, panelState, type ExportedElement,
} from './fixtures';
import type { Page } from '@playwright/test';

const near = (a: number, b: number, tol = 1.5) => Math.abs(a - b) <= tol;
const tf = (e: ExportedElement) => e.transform!;
/** The live element whose box starts at screen/world x ≈ `x`. */
const at = (els: ExportedElement[], x: number) => live(els).find((e) => near(tf(e).x, x, 3))!;

test.describe('editing', () => {
  test('marquee selects what it contains; shift-click toggles', async ({ alice, board, request }) => {
    await openBoard(alice, board);
    // x ≥ 260 keeps clear of the style panel.
    await drawRect(alice, 300, 300, 400, 380);
    await drawRect(alice, 450, 300, 550, 380);
    await drawRect(alice, 600, 300, 700, 380);
    await waitBoxes(request, board, [[300, 300, 100, 80], [450, 300, 100, 80], [600, 300, 100, 80]]);
    await alice.keyboard.press('Escape');

    // Marquee from empty canvas around the first two (the third is only crossed: not selected).
    await drag(alice, 280, 270, 620, 410);
    await expect(alice.locator('#sr-status')).toHaveText('2 elements selected');
    await alice.keyboard.press('Shift+ArrowRight'); // nudge the selection 10px
    await waitExport(request, board, (els) => !!at(els, 310) && !!at(els, 460) && !!at(els, 600), 'only A and B moved');

    // Shift-click adds C, then removes A (A now starts at 310).
    await shiftClick(alice, 650, 340);
    await expect(alice.locator('#sr-status')).toHaveText('3 elements selected');
    await shiftClick(alice, 350, 340);
    await expect(alice.locator('#sr-status')).toHaveText('2 elements selected');
    await alice.keyboard.press('Shift+ArrowDown');
    const els = await waitExport(request, board, (els) => near(tf(at(els, 460)).y, 310), 'B moved down');
    expect(tf(at(els, 310)).y, 'A was toggled off').toBeCloseTo(300, 0);
    expect(tf(at(els, 600)).y, 'C was toggled on').toBeCloseTo(310, 0);
  });

  test('move, resize from all 8 handles, rotate', async ({ alice, board, request }) => {
    await openBoard(alice, board);
    await drawRect(alice, 400, 300, 600, 400);
    let els = await waitBoxes(request, board, [[400, 300, 200, 100]]);
    let t = tf(live(els)[0]);

    // Move: drag the (selected) body.
    await drag(alice, 500, 350, 540, 370);
    els = await waitExport(request, board, (els) => near(tf(live(els)[0]).x, t.x + 40) && near(tf(live(els)[0]).y, t.y + 20), 'moved by (40, 20)');
    t = tf(live(els)[0]);

    // Resize: drag each handle 20px outward; only the sides it touches move.
    const handles: Array<[string, number, number]> = [
      ['nw', -1, -1], ['n', 0, -1], ['ne', 1, -1], ['e', 1, 0], ['se', 1, 1], ['s', 0, 1], ['sw', -1, 1], ['w', -1, 0],
    ];
    const d = 20;
    for (const [name, hx, hy] of handles) {
      const hxPos = t.x + (t.w / 2) * (1 + hx);
      const hyPos = t.y + (t.h / 2) * (1 + hy);
      await drag(alice, hxPos, hyPos, hxPos + hx * d, hyPos + hy * d);
      const want = {
        x: hx < 0 ? t.x - d : t.x,
        y: hy < 0 ? t.y - d : t.y,
        w: t.w + Math.abs(hx) * d,
        h: t.h + Math.abs(hy) * d,
      };
      els = await waitExport(request, board, (els) => {
        const r = tf(live(els)[0]);
        return near(r.x, want.x) && near(r.y, want.y) && near(r.w, want.w) && near(r.h, want.h);
      }, `resized from the ${name} handle`);
      t = tf(live(els)[0]);
      expect(t.rotation).toBe(0);
    }

    // Rotate: the round handle 16px above the top edge, dragged to the right of the centre with
    // shift (15° snaps) → a quarter turn clockwise. The box itself is unchanged.
    const c = { x: t.x + t.w / 2, y: t.y + t.h / 2 };
    await alice.keyboard.down('Shift');
    await drag(alice, c.x, t.y - 16, c.x + 200, c.y + 1, 12);
    await alice.keyboard.up('Shift');
    els = await waitExport(request, board, (els) => Math.abs(Math.sin(tf(live(els)[0]).rotation) - 1) < 1e-3, 'rotated 90°');
    const r = tf(live(els)[0]);
    expect([r.x, r.y, r.w, r.h].map(Math.round)).toEqual([t.x, t.y, t.w, t.h].map(Math.round));
  });

  test('arrow keys nudge the selection 1px, shift+arrow 10px', async ({ alice, board, request }) => {
    await openBoard(alice, board);
    await drawRect(alice, 400, 300, 500, 400);
    const t = tf(live(await waitBoxes(request, board, [[400, 300, 100, 100]]))[0]);
    for (const k of ['ArrowRight', 'ArrowRight', 'ArrowRight', 'ArrowDown', 'Shift+ArrowLeft', 'Shift+ArrowUp', 'Shift+ArrowUp']) {
      await alice.keyboard.press(k);
    }
    // x: +3 − 10, y: +1 − 20.
    await waitExport(request, board, (els) => near(tf(live(els)[0]).x, t.x - 7, 0.01) && near(tf(live(els)[0]).y, t.y - 19, 0.01), 'nudged by (−7, −19)');
    // Nothing selected: arrows pan the camera instead and leave the board alone.
    await alice.keyboard.press('Escape');
    await alice.keyboard.press('ArrowRight');
    await drawRect(alice, 700, 300, 750, 350); // a later op, so the export is past any nudge
    const els = await waitExport(request, board, (els) => live(els).length === 2, 'second rect');
    expect(tf(live(els).find((e) => near(tf(e).w, 100))!).x).toBeCloseTo(t.x - 7, 3);
  });

  test('duplicate and copy/paste make new ids', async ({ alice, board, request }) => {
    await openBoard(alice, board);
    await drawRect(alice, 400, 300, 500, 380);
    const orig = live(await waitBoxes(request, board, [[400, 300, 100, 80]]))[0];

    // Mod+D: a copy offset by (10, 10), selected, so a second Mod+D copies the copy.
    await alice.keyboard.press('ControlOrMeta+d');
    await waitExport(request, board, (els) => live(els).length === 2, 'duplicated');
    await alice.locator('#style-panel [data-group="actions"] [data-action="duplicate"]').click();
    let els = await waitExport(request, board, (els) => live(els).length === 3, 'duplicated from the style panel');
    const xs = live(els).map((e) => tf(e).x).sort((a, b) => a - b);
    expect(xs.map((x) => Math.round(x - tf(orig).x))).toEqual([0, 10, 20]);

    // Copy one, paste at the pointer (the pasted box is centred on it).
    await alice.keyboard.press('Escape');
    await alice.mouse.click(450, 340);
    await expect(alice.locator('#sr-status')).toHaveText('Rectangle selected');
    await alice.keyboard.press('ControlOrMeta+c');
    await alice.mouse.move(800, 600);
    await alice.keyboard.press('ControlOrMeta+v');
    els = await waitExport(request, board, (els) => live(els).length === 4, 'pasted');
    const pasted = live(els).find((e) => near(tf(e).x + tf(e).w / 2, 800, 2) && near(tf(e).y + tf(e).h / 2, 600, 2));
    expect(pasted, 'pasted copy centred on the pointer').toBeTruthy();

    // Every copy: same kind, size and style, a fresh id.
    const ids = new Set(live(els).map((e) => String(e.id)));
    expect(ids.size).toBe(4);
    for (const e of live(els)) {
      expect(e.kind).toBe('Rectangle');
      expect([tf(e).w, tf(e).h]).toEqual([tf(orig).w, tf(orig).h]);
      expect(e.fill_color).toEqual(orig.fill_color);
    }
    // Context menu copy/paste too.
    await contextAction(alice, 800, 600, 'copy');
    await alice.mouse.move(400, 600);
    await contextAction(alice, 400, 600, 'paste');
    els = await waitExport(request, board, (els) => live(els).length === 5, 'pasted from the context menu');
    expect(new Set(live(els).map((e) => String(e.id))).size).toBe(5);
  });

  test('z-order: bring forward / send back converge on a peer', async ({ alice, bob, board, request }) => {
    await openBoard(alice, board);
    await openBoard(bob, board);
    // Three overlapping rects with different strokes, so a page's style panel tells which one a
    // click selected, i.e. which is on top there in that page's replica.
    const STROKE = { A: '#dd3438ff', B: '#1a7fdbff', C: '#13963eff' };
    const boxes: Array<[keyof typeof STROKE, number, number]> = [['A', 300, 300], ['B', 350, 330], ['C', 400, 360]];
    for (const [k, x, y] of boxes) {
      await selectTool(alice, 'rectangle');
      await pickStyle(alice, 'stroke', STROKE[k]);
      await drag(alice, x, y, x + 200, y + 150);
    }
    const els = await waitBoxes(request, board, [[300, 300, 200, 150], [350, 330, 200, 150], [400, 360, 200, 150]]);
    const id = (x: number) => String(at(els, x).id);
    const [A, B, C] = [id(300), id(350), id(400)];
    const order = (els: ExportedElement[]) => paintOrder(els).map((e) => String(e.id));
    expect(order(els)).toEqual([A, B, C]);
    const expectOrder = (want: string[], msg: string) =>
      waitExport(request, board, (els) => JSON.stringify(order(els)) === JSON.stringify(want), msg);

    // Points inside all three, and inside A and B only. Successive clicks cycle through points
    // >6px apart, so two never make a double-click (which edits a shape's label).
    const ALL: Array<[number, number]> = [[420, 380], [440, 400], [460, 420], [480, 440]];
    const AB: Array<[number, number]> = [[380, 340], [420, 345], [460, 350]];
    let n = 0;
    /** Wait until clicking around `pts` in `page` selects `want` (its replica has caught up). */
    const topIs = (page: Page, pts: Array<[number, number]>, want: keyof typeof STROKE) =>
      expect(async () => {
        const [x, y] = pts[n++ % pts.length];
        await page.keyboard.press('Escape');
        await page.mouse.click(x, y);
        await expect.poll(async () => (await panelState(page)).stroke, { timeout: 500 }).toEqual([STROKE[want]]);
      }, `topmost is ${want}`).toPass({ timeout: 10_000 });

    // Alice: A one step up (]).
    await topIs(alice, [[320, 320], [330, 310]], 'A');
    await alice.keyboard.press(']');
    await expectOrder([B, A, C], 'A brought forward');

    // Bob, once A is above B in his replica: C (topmost) one step down, between B and A.
    await topIs(bob, AB, 'A');
    await topIs(bob, ALL, 'C');
    await bob.keyboard.press('[');
    await expectOrder([B, C, A], 'C sent backward by Bob');

    // Bob: the overlap's topmost is now A; Mod+[ sends it to the back.
    await topIs(bob, ALL, 'A');
    await bob.keyboard.press('ControlOrMeta+[');
    await expectOrder([A, B, C], 'A sent to back by Bob');

    // Alice gets Bob's order (C on top again), then uses the layers buttons.
    await topIs(alice, ALL, 'C');
    await alice.locator('#style-panel [data-group="layers"] [data-action="send-to-back"]').click();
    await expectOrder([C, A, B], 'C sent to back by Alice');
    await alice.locator('#style-panel [data-group="layers"] [data-action="bring-forward"]').click();
    await expectOrder([A, C, B], 'C brought forward by Alice');
    // Bob agrees (B on top) and sends B one step down, under C.
    await topIs(bob, ALL, 'B');
    await bob.locator('#style-panel [data-group="layers"] [data-action="send-backward"]').click();
    await expectOrder([A, B, C], 'B sent backward by Bob');
  });

  test('locked elements cannot be moved, resized, restyled, deleted or edited', async ({ alice, board, request }) => {
    await openBoard(alice, board);
    await drawRect(alice, 400, 300, 600, 400);
    const orig = live(await waitBoxes(request, board, [[400, 300, 200, 100]]))[0];
    await alice.keyboard.press('ControlOrMeta+Shift+l');
    await waitExport(request, board, (els) => live(els)[0].locked === true, 'locked');

    // Still selectable (clicks are kept >6px apart: no accidental double-clicks).
    const reselect = async (x: number, y: number) => {
      await alice.keyboard.press('Escape');
      await alice.mouse.click(x, y);
      await expect(alice.locator('#style-panel [data-group="layers"]')).toBeVisible();
    };
    await reselect(500, 350);
    await drag(alice, 530, 330, 590, 360); // body
    await drag(alice, 600, 400, 650, 450); // where the SE handle would be
    await reselect(520, 360);
    await alice.keyboard.press('ArrowRight');
    await alice.keyboard.press('Shift+ArrowDown');
    await alice.locator('#style-panel button[data-style="stroke"][aria-label="Stroke: red"]').click();
    await alice.keyboard.press('Delete');
    await alice.keyboard.press('Enter');
    await expect(alice.locator('textarea#text-editor'), 'Enter edits no label on a locked shape').toBeHidden();
    await alice.mouse.dblclick(450, 330);
    await expect(alice.locator('textarea#text-editor'), 'double-click edits no label on a locked shape').toBeHidden();
    // No rotate handle either: a drag from where it would be is a marquee.
    await reselect(540, 370);
    await drag(alice, 500, 284, 640, 350);
    // Select-all and marquee skip it.
    await alice.keyboard.press('ControlOrMeta+a');
    await alice.keyboard.press('Delete');
    await drag(alice, 350, 250, 700, 500);
    await alice.keyboard.press('Delete');

    // A later op from the same client: once it's on the server, so would be anything above.
    await drawRect(alice, 800, 500, 900, 600);
    let els = await waitExport(request, board, (els) => live(els).length === 2, 'marker rect');
    const now = live(els).find((e) => e.id === orig.id)!;
    expect(now.transform).toEqual(orig.transform);
    expect(now.stroke_color).toEqual(orig.stroke_color);
    expect(now.text).toBe('');
    expect(now.locked).toBe(true);

    // Unlock from the context menu: it moves again.
    await contextAction(alice, 480, 340, 'toggle-lock');
    await waitExport(request, board, (els) => live(els).find((e) => e.id === orig.id)!.locked === false, 'unlocked');
    await drag(alice, 500, 360, 520, 360);
    els = await waitExport(request, board, (els) => near(tf(live(els).find((e) => e.id === orig.id)!).x, tf(orig).x + 20), 'moved after unlock');
  });
});
