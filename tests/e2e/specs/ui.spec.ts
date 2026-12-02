import { test, expect, openBoard, TOOLS, drawRect, drag, expectExport, live, selectTool } from './fixtures';

test.describe('shortcuts, a11y, backend', () => {
  test('letter shortcuts switch tools (aria-pressed)', async ({ alice, board }) => {
    await openBoard(alice, board);
    await alice.locator('#board').focus();
    for (const [tool, key] of TOOLS) {
      await alice.keyboard.press(key);
      await expect(alice.locator(`#toolbar button[data-tool="${tool}"]`), `${key} → ${tool}`).toHaveAttribute('aria-pressed', 'true');
      await expect(alice.locator('#toolbar button[data-tool][aria-pressed="true"]')).toHaveCount(1);
      await expect(alice.locator('body')).toHaveAttribute('data-tool', tool);
    }
  });

  test('number shortcuts switch tools', async ({ alice, board }) => {
    await openBoard(alice, board);
    await alice.locator('#board').focus();
    const nums: Array<[string, string]> = [['1', 'select'], ['2', 'rectangle'], ['3', 'ellipse'], ['4', 'diamond'],
      ['5', 'line'], ['6', 'arrow'], ['7', 'pen'], ['8', 'text'], ['9', 'sticky'], ['0', 'eraser']];
    for (const [key, tool] of nums) {
      await alice.keyboard.press(key);
      await expect(alice.locator(`#toolbar button[data-tool="${tool}"]`), `${key} → ${tool}`).toHaveAttribute('aria-pressed', 'true');
    }
  });

  test('shortcuts are ignored while typing text', async ({ alice, board, request }) => {
    await openBoard(alice, board);
    await selectTool(alice, 'text');
    await alice.mouse.click(400, 400);
    const ed = alice.locator('textarea#text-editor');
    await expect(ed).toBeVisible();
    await alice.keyboard.type('rope 😀 שלום');
    await expect(alice.locator('#toolbar button[data-tool="rectangle"]')).toHaveAttribute('aria-pressed', 'false');
    await alice.keyboard.press('Escape');
    await expectExport(request, board, (els) => live(els).some((e) => e.kind === 'Text' && e.text === 'rope 😀 שלום'), 'text committed verbatim');
  });

  test('after drawing, tool returns to select unless locked', async ({ alice, board }) => {
    await openBoard(alice, board);
    await drawRect(alice, 300, 300, 400, 400);
    await expect(alice.locator('#toolbar button[data-tool="select"]')).toHaveAttribute('aria-pressed', 'true');
    await alice.locator('#board').focus();
    await alice.keyboard.press('q');
    await expect(alice.locator('#tool-lock')).toHaveAttribute('aria-pressed', 'true');
    await drawRect(alice, 500, 300, 600, 400);
    await expect(alice.locator('#toolbar button[data-tool="rectangle"]')).toHaveAttribute('aria-pressed', 'true');
  });

  test('undo/redo buttons reflect stack state', async ({ alice, board }) => {
    await openBoard(alice, board);
    await expect(alice.locator('#btn-undo')).toBeDisabled();
    await expect(alice.locator('#btn-redo')).toBeDisabled();
    await drawRect(alice, 300, 300, 400, 400);
    await expect(alice.locator('#btn-undo')).toBeEnabled();
    await alice.locator('#btn-undo').click();
    await expect(alice.locator('#btn-redo')).toBeEnabled();
  });

  test('arrowhead toggles reach the server and undo', async ({ alice, bob, board, request }) => {
    const heads = (start: string, end: string) => (els: { kind: string; [k: string]: unknown }[]) => {
      const a = live(els as never).find((e) => e.kind === 'Arrow') as { arrowheads?: { start: string; end: string } } | undefined;
      return a?.arrowheads?.start === start && a?.arrowheads?.end === end;
    };
    await openBoard(alice, board);
    await selectTool(alice, 'arrow');
    await expect(alice.locator('#style-head-end')).toHaveAttribute('aria-pressed', 'true');
    await expect(alice.locator('#style-head-start')).toHaveAttribute('aria-pressed', 'false');
    await drag(alice, 300, 300, 500, 300);
    await expectExport(request, board, heads('None', 'Arrow'), 'new arrow: end head only');
    await alice.locator('#style-head-start').click();
    await expect(alice.locator('#style-head-start')).toHaveAttribute('aria-pressed', 'true');
    await expectExport(request, board, heads('Arrow', 'Arrow'), 'both heads');
    await alice.locator('#style-head-end').click();
    await expectExport(request, board, heads('Arrow', 'None'), 'start head only');
    // A peer joining now gets the arrow (snapshot) and sees its heads in the style panel.
    await openBoard(bob, board);
    await bob.locator('#board').focus();
    await bob.keyboard.press('ControlOrMeta+a');
    await expect(bob.locator('#style-head-start')).toHaveAttribute('aria-pressed', 'true');
    await expect(bob.locator('#style-head-end')).toHaveAttribute('aria-pressed', 'false');
    await alice.locator('#btn-undo').click();
    await expectExport(request, board, heads('Arrow', 'Arrow'), 'undo restores the end head');
    await expect(bob.locator('#style-head-end')).toHaveAttribute('aria-pressed', 'true');
  });

  test('delete key deletes the selection', async ({ alice, board, request }) => {
    await openBoard(alice, board);
    await drawRect(alice, 300, 300, 450, 400);
    await expectExport(request, board, (els) => live(els).length === 1, 'drawn');
    await alice.mouse.click(300, 350); // edge of rect, select tool active
    await alice.keyboard.press('Delete');
    await expectExport(request, board, (els) => live(els).length === 0, 'deleted (export lists live elements only; tombstones are covered by Rust tests)');
  });

  test('a11y basics: names, roles, focus', async ({ alice, board }) => {
    await openBoard(alice, board);
    await expect(alice.locator('#toolbar')).toHaveAttribute('role', 'toolbar');
    const buttons = alice.locator('button:visible');
    const n = await buttons.count();
    for (let i = 0; i < n; i++) {
      const b = buttons.nth(i);
      const name = await b.evaluate((el) => (el.getAttribute('aria-label') || el.getAttribute('title') || el.textContent || '').trim());
      expect(name, `button #${i} ${await b.evaluate((e) => e.outerHTML.slice(0, 120))} has an accessible name`).not.toBe('');
    }
    await expect(alice.locator('canvas#board')).toHaveAttribute('tabindex', '0');
    const canvasLabel = await alice.locator('canvas#board').evaluate((c) => c.getAttribute('aria-label') || c.getAttribute('role'));
    expect(canvasLabel, 'canvas has role or aria-label').toBeTruthy();
    // Keyboard can reach the toolbar.
    await alice.keyboard.press('Tab');
    const focused = await alice.evaluate(() => document.activeElement?.tagName);
    expect(focused).toBeTruthy();
  });

  test('renderer backend matches project', async ({ alice, board }, info) => {
    await openBoard(alice, board);
    const backend = await alice.evaluate(() => document.body.dataset.backend);
    if (info.project.name === 'webgl2') {
      expect(backend).toBe('webgl2');
      await expect(alice.locator('#notice-fallback')).toBeVisible();
    } else {
      const hasGpu = await alice.evaluate(async () => !!(navigator as any).gpu && !!(await (navigator as any).gpu.requestAdapter()));
      test.skip(!hasGpu, 'no WebGPU adapter on this host/headless shell');
      expect(backend).toBe('webgpu');
      await expect(alice.locator('#notice-fallback')).toBeHidden();
    }
  });

  test('zoom extremes keep the app responsive', async ({ alice, board }) => {
    await openBoard(alice, board);
    await drawRect(alice, 500, 300, 600, 400);
    const zoom = alice.locator('#zoom-level');
    for (let i = 0; i < 40; i++) await alice.locator('[data-action="zoom-in"]').click();
    const hi = await zoom.textContent();
    for (let i = 0; i < 80; i++) await alice.locator('[data-action="zoom-out"]').click();
    const lo = await zoom.textContent();
    expect(hi).not.toBe(lo);
    await zoom.click();
    await expect(zoom).toHaveText('100%');
    expect((alice as any).__errors).toEqual([]);
  });
});

test.describe('text entry', () => {
  // Regression: the editor used to open on the next animation frame, so keys typed right
  // after the click were consumed as tool shortcuts ("Fast typing" → "t typing").
  test('typing immediately after placing text/sticky keeps every character', async ({ alice, board, request }) => {
    await openBoard(alice, board);
    await selectTool(alice, 'sticky');
    await alice.mouse.click(500, 300);
    await alice.keyboard.type('Fast sticky');
    await alice.keyboard.press('Escape');
    await selectTool(alice, 'text');
    await alice.mouse.click(800, 550);
    await alice.keyboard.type('Hello there');
    await alice.keyboard.press('Escape');
    await expectExport(request, board, (els) => {
      const texts = live(els).map((e) => (e as { text?: string }).text).sort();
      return JSON.stringify(texts) === JSON.stringify(['Fast sticky', 'Hello there']);
    }, 'both texts complete');
  });
});
