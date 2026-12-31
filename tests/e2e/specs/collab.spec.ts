import { test, expect, openBoard, drawRect, drag, exportBoard, expectExport, live, inkPixels, selectTool, waitForBoard } from './fixtures';

test.describe('collaboration (two contexts on one board)', () => {
  test('rectangle drawn in A appears in B', async ({ alice, bob, board, request }) => {
    await openBoard(alice, board);
    await openBoard(bob, board);
    const before = await inkPixels(bob, 380, 280, 200, 140);
    await drawRect(alice, 400, 300, 560, 400);
    await expectExport(request, board, (els) => live(els).some((e) => e.kind === 'Rectangle'), 'server has the rectangle');
    // Fresh contexts share the default camera, so B should render it at the same screen spot.
    await expect.poll(() => inkPixels(bob, 380, 280, 200, 140), { message: 'rectangle pixels visible in B' })
      .toBeGreaterThan(before + 50);
    await expect(bob.locator('#empty-state')).toBeHidden();
  });

  test('rounded rectangle drawn in A appears in B with rounded corners', async ({ alice, bob, board, request }) => {
    await openBoard(alice, board);
    await openBoard(bob, board);
    await alice.locator('#toolbar [data-tool-group="rect"]').hover();
    await alice.locator('#rect-menu [data-tool="rounded-rectangle"]').click();
    await expect(alice.locator('#toolbar [data-tool-group="rect"]')).toHaveAttribute('aria-pressed', 'true');
    await alice.locator('#style-panel [data-style="fill"][aria-label="Fill: red"]').click();
    // 200×120 → corner radius 30.
    await drag(alice, 400, 300, 600, 420);
    await expectExport(request, board, (els) => live(els).some((e) => e.kind === 'RoundedRectangle'), 'server has the rounded rectangle');
    // inkPixels takes a clip's first pixel as the background, so each clip starts outside the shape.
    await expect.poll(() => inkPixels(bob, 370, 340, 80, 40), { message: 'filled body visible in B' }).toBeGreaterThan(1000);
    // Deselect, so A's selection outline (drawn in B too) is gone from the corner.
    await alice.keyboard.press('Escape');
    // The sharp box corner lies ~12px outside the 30px arc: nothing is drawn there,
    // while the same-size clip on the straight top edge catches the stroke.
    await expect.poll(() => inkPixels(bob, 401, 301, 6, 6), { message: 'cut-off corner is empty in B' }).toBe(0);
    expect(await inkPixels(bob, 500, 296, 6, 6)).toBeGreaterThan(5);
  });

  test('double arrow drawn in A shows both heads in B; the style panel changes them', async ({ alice, bob, board, request }) => {
    type Heads = { start: string; end: string };
    const arrowWith = (start: string, end: string) => (els: Parameters<typeof live>[0]) =>
      live(els).some((e) => e.kind === 'Arrow' && (e.arrowheads as Heads).start === start && (e.arrowheads as Heads).end === end);
    await openBoard(alice, board);
    await openBoard(bob, board);
    await alice.locator('#toolbar [data-tool-group="arrow"]').hover();
    await alice.locator('#arrow-menu [data-tool="double-arrow"]').click();
    await expect(alice.locator('#toolbar [data-tool-group="arrow"]')).toHaveAttribute('aria-pressed', 'true');
    await drag(alice, 400, 300, 600, 300);
    await expectExport(request, board, arrowWith('Arrow', 'Arrow'), 'server has a two-headed arrow');
    // Deselect, so A's selection outline (drawn in B too) is out of the way.
    await alice.keyboard.press('Escape');
    // Head wings spread ~7px off the line, back from each tip. Each clip sits above the
    // line and starts outside the wing (inkPixels takes its first pixel as the background).
    const startWing = () => inkPixels(bob, 403, 291, 9, 7);
    const endWing = () => inkPixels(bob, 588, 291, 9, 7);
    await expect.poll(startWing, { message: 'start head visible in B' }).toBeGreaterThan(3);
    await expect.poll(endWing, { message: 'end head visible in B' }).toBeGreaterThan(3);

    // Select it in A: the panel shows both heads; pick none.
    await alice.mouse.click(500, 300);
    const heads = alice.locator('#style-panel [data-group="arrowheads"]');
    await expect(heads).toBeVisible();
    for (const end of ['start', 'end']) {
      await expect(heads.locator(`[data-head-end="${end}"]`)).toHaveAttribute('data-value', 'arrow');
      await heads.locator(`[data-head-end="${end}"]`).click();
      await heads.locator(`[data-style="head-${end}"][data-value="none"]`).click();
    }
    await expectExport(request, board, arrowWith('None', 'None'), 'heads removed on the server');
    await alice.keyboard.press('Escape');
    await expect.poll(startWing, { message: 'start head gone in B' }).toBe(0);
    await expect.poll(endWing, { message: 'end head gone in B' }).toBe(0);
    // Undo brings both back, everywhere.
    await alice.keyboard.press('ControlOrMeta+z');
    await alice.keyboard.press('ControlOrMeta+z');
    await expectExport(request, board, arrowWith('Arrow', 'Arrow'), 'undo restores the heads');
    await expect.poll(startWing, { message: 'start head back in B' }).toBeGreaterThan(3);
  });

  test('remote cursor and presence avatar are visible', async ({ alice, bob, board }) => {
    await openBoard(alice, board);
    await openBoard(bob, board);
    // DOM contract v1.1: <li data-client-id> wrapping <button data-slot="button" aria-label=name>.
    await expect(bob.locator('#presence [data-client-id]:not([data-overflow])')).toHaveCount(1);
    await expect(bob.locator('#presence [data-client-id] [data-slot="button"]').first()).toHaveAttribute('aria-label', /Alice/);
    const region = { x: 690, y: 490, w: 140, h: 60 };
    const before = await inkPixels(bob, region.x, region.y, region.w, region.h);
    await alice.mouse.move(650, 450);
    await alice.mouse.move(700, 500, { steps: 5 });
    // Either DOM-fallback cursor with label, or renderer-drawn cursor + name pill pixels.
    await expect.poll(async () => {
      const dom = await bob.locator('#cursor-layer .cursor-name', { hasText: 'Alice' }).count();
      if (dom > 0) return true;
      return (await inkPixels(bob, region.x, region.y, region.w, region.h)) > before + 30;
    }, { message: 'Alice cursor visible in Bob' }).toBe(true);
  });

  test('undo in A does not remove B\'s shape', async ({ alice, bob, board, request }) => {
    await openBoard(alice, board);
    await openBoard(bob, board);
    // x ≥ 260: the style panel (left, ~210px wide) opens with the rectangle tool.
    await drawRect(alice, 300, 200, 400, 300);
    await expectExport(request, board, (els) => live(els).length === 1, 'A rect');
    await drawRect(bob, 600, 200, 700, 300);
    await expectExport(request, board, (els) => live(els).length === 2, 'both rects');
    const els = await exportBoard(request, board);
    await alice.locator('#board').focus();
    await alice.keyboard.press('ControlOrMeta+z');
    await expectExport(request, board, (e) => live(e).length === 1, 'one rect after undo');
    const after = await exportBoard(request, board);
    // The survivor must be Bob's (the one at x≈600 in screen space → larger world x).
    const xs = live(els).map((e) => e.transform!.x).sort((a, b) => a - b);
    expect(live(after)[0].transform!.x).toBeCloseTo(xs[1], 0);
    await expect(bob.locator('#btn-undo')).toBeEnabled();
    // Redo brings A's back.
    await alice.keyboard.press('ControlOrMeta+Shift+z');
    await expectExport(request, board, (e) => live(e).length === 2, 'redo restores');
  });

  test('reload keeps the board', async ({ alice, board, request }) => {
    await openBoard(alice, board);
    await drawRect(alice, 300, 300, 450, 420);
    await expectExport(request, board, (els) => live(els).length === 1, 'saved');
    await alice.reload();
    await openBoard(alice, board);
    await expect(alice.locator('#empty-state')).toBeHidden();
    expect(await inkPixels(alice, 280, 280, 200, 170)).toBeGreaterThan(50);
  });

  test('offline edits sync after coming back online', async ({ alice, aliceCtx, bob, board, request }) => {
    await openBoard(alice, board);
    await openBoard(bob, board);
    await aliceCtx.setOffline(true);
    // Client should notice (WS closes or pings fail). Not all Chromium builds kill open sockets;
    // tolerate that but record it.
    const noticed = await expect(alice.locator('#conn-status')).not.toHaveAttribute('data-state', 'online', { timeout: 8_000 })
      .then(() => true, () => false);
    test.info().annotations.push({ type: 'offline-detected', description: String(noticed) });
    await drawRect(alice, 500, 300, 650, 420);
    if (noticed) {
      // Optimistic local render + pending counter while offline.
      expect(await inkPixels(alice, 480, 280, 200, 160)).toBeGreaterThan(50);
      await expect(alice.locator('#conn-pending')).toBeVisible();
      expect(live(await exportBoard(request, board))).toHaveLength(0);
    }
    await aliceCtx.setOffline(false);
    await expect(alice.locator('#conn-status')).toHaveAttribute('data-state', 'online', { timeout: 20_000 });
    await expectExport(request, board, (els) => live(els).length === 1, 'offline rect synced exactly once');
    await expect.poll(() => inkPixels(bob, 480, 280, 200, 160)).toBeGreaterThan(50);
  });

  test('peer leaving removes their avatar', async ({ alice, bob, bobCtx, board }) => {
    await openBoard(alice, board);
    await openBoard(bob, board);
    await expect(alice.locator('#presence [data-client-id]:not([data-overflow])')).toHaveCount(1);
    await bob.close();
    await expect(alice.locator('#presence [data-client-id]:not([data-overflow])')).toHaveCount(0);
    void bobCtx;
  });
});

test.describe('elbow arrows (two contexts)', () => {
  test('a shape dropped on an arrow sends it around, for both, across a reload', async ({ alice, bob, board, request }) => {
    type Pt = { x: number; y: number };
    const found = (els: Parameters<typeof live>[0], kind: string) => live(els).find((e) => e.kind === kind);
    /** Does the exported arrow's path enter the exported rectangle? */
    const crosses = (els: Parameters<typeof live>[0]) => {
      const arrow = found(els, 'Arrow')!;
      const r = found(els, 'Rectangle')!.transform!;
      const path = (arrow.points as Pt[]).map((p) => ({ x: arrow.transform!.x + p.x, y: arrow.transform!.y + p.y }));
      return path.slice(1).some((b, i) => {
        const a = path[i];
        return Math.min(a.x, b.x) < r.x + r.w - 0.01 && Math.max(a.x, b.x) > r.x + 0.01
          && Math.min(a.y, b.y) < r.y + r.h - 0.01 && Math.max(a.y, b.y) > r.y + 0.01;
      });
    };
    await openBoard(alice, board);
    await openBoard(bob, board);
    await selectTool(alice, 'arrow');
    await drag(alice, 300, 300, 900, 300);
    await drawRect(alice, 500, 500, 620, 600);
    await expectExport(request, board, (els) => !!found(els, 'Arrow') && !!found(els, 'Rectangle'), 'server has both');
    const straight = found(await exportBoard(request, board), 'Arrow')!.points as Pt[];
    expect(straight).toHaveLength(2);

    // Still selected: drag it up onto the arrow.
    await drag(alice, 560, 550, 560, 300);
    await expectExport(
      request,
      board,
      (els) => (found(els, 'Arrow')!.points as Pt[]).length > 2 && !crosses(els),
      'the arrow goes around the shape',
    );
    const dropped = await exportBoard(request, board);

    for (const page of [alice, bob]) {
      await page.reload();
      await waitForBoard(page);
    }
    expect(await exportBoard(request, board)).toEqual(dropped);
  });
});
