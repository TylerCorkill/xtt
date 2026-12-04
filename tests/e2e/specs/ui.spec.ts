import { test, expect, openBoard, TOOLS, drawRect, expectExport, live, selectTool, requireGpu } from './fixtures';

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

  test('2 cycles the rectangle variants on one toolbar button; hovering it shows a menu', async ({ alice, board }) => {
    await openBoard(alice, board);
    await alice.locator('#board').focus();
    const rect = alice.locator('#toolbar [data-tool-group="rect"]');
    const expectTool = async (tool: string) => {
      await expect(rect).toHaveAttribute('data-tool', tool);
      await expect(rect).toHaveAttribute('aria-pressed', 'true');
      await expect(alice.locator('body')).toHaveAttribute('data-tool', tool);
      await expect(alice.locator('#toolbar button[data-tool][aria-pressed="true"]')).toHaveCount(1);
    };
    await alice.keyboard.press('2');
    await expectTool('rectangle');
    await alice.keyboard.press('2');
    await expectTool('rounded-rectangle');
    await expect(rect).toHaveAttribute('aria-label', 'Rounded rectangle');
    await expect(rect.locator('use')).toHaveAttribute('href', '#i-rounded-rectangle');
    await alice.keyboard.press('2');
    await expectTool('rectangle');
    // The button remembers the last variant while another tool is active.
    await alice.keyboard.press('2');
    await alice.keyboard.press('v');
    await expect(rect).toHaveAttribute('aria-pressed', 'false');
    await expect(rect).toHaveAttribute('data-tool', 'rounded-rectangle');
    await alice.keyboard.press('r');
    await expectTool('rounded-rectangle');

    // Hover menu: lists both, marks the current one, picks and closes.
    const menu = alice.locator('#rect-menu');
    await expect(alice.locator('#rect-menu-btn')).toHaveCount(0); // no separate caret
    await rect.hover();
    await expect(menu).toBeVisible();
    await expect(rect).toHaveAttribute('aria-expanded', 'true');
    await expect(menu.locator('[aria-checked="true"]')).toHaveAttribute('data-tool', 'rounded-rectangle');
    await menu.locator('[data-tool="rectangle"]').click(); // pointer crosses the gap from the button
    await expect(menu).toBeHidden();
    await expectTool('rectangle');
    // Moving away closes it without changing the tool. Escape closes it too.
    await rect.hover();
    await expect(menu).toBeVisible();
    await alice.mouse.move(640, 600);
    await expect(menu).toBeHidden();
    await expect(rect).toHaveAttribute('aria-expanded', 'false');
    await rect.hover();
    await expect(menu).toBeVisible();
    await alice.keyboard.press('Escape');
    await expect(menu).toBeHidden();
  });

  test('6 cycles the arrow variants on one toolbar button; hovering it shows a menu', async ({ alice, board }) => {
    await openBoard(alice, board);
    await alice.locator('#board').focus();
    const arrow = alice.locator('#toolbar [data-tool-group="arrow"]');
    const expectTool = async (tool: string) => {
      await expect(arrow).toHaveAttribute('data-tool', tool);
      await expect(arrow).toHaveAttribute('aria-pressed', 'true');
      await expect(alice.locator('body')).toHaveAttribute('data-tool', tool);
      await expect(alice.locator('#toolbar button[data-tool][aria-pressed="true"]')).toHaveCount(1);
    };
    await alice.keyboard.press('6');
    await expectTool('arrow');
    await alice.keyboard.press('6');
    await expectTool('double-arrow');
    await expect(arrow).toHaveAttribute('aria-label', 'Double arrow');
    await expect(arrow.locator('use')).toHaveAttribute('href', '#i-double-arrow');
    // The button remembers the last variant while another tool is active; the rectangle
    // group is unaffected.
    await alice.keyboard.press('v');
    await expect(arrow).toHaveAttribute('aria-pressed', 'false');
    await expect(arrow).toHaveAttribute('data-tool', 'double-arrow');
    await expect(alice.locator('#toolbar [data-tool-group="rect"]')).toHaveAttribute('data-tool', 'rectangle');
    await alice.keyboard.press('a');
    await expectTool('double-arrow');

    const menu = alice.locator('#arrow-menu');
    await arrow.hover();
    await expect(menu).toBeVisible();
    await expect(alice.locator('#rect-menu')).toBeHidden();
    await expect(arrow).toHaveAttribute('aria-expanded', 'true');
    await expect(menu.locator('[aria-checked="true"]')).toHaveAttribute('data-tool', 'double-arrow');
    await menu.locator('[data-tool="arrow"]').click();
    await expect(menu).toBeHidden();
    await expectTool('arrow');
    await arrow.hover();
    await expect(menu).toBeVisible();
    await alice.keyboard.press('Escape');
    await expect(menu).toBeHidden();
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

  test('double-clicking a shape edits its centred label', async ({ alice, board, request }) => {
    await openBoard(alice, board);
    await drawRect(alice, 300, 300, 500, 400);
    await alice.mouse.dblclick(400, 350);
    const ed = alice.locator('textarea#text-editor');
    await expect(ed).toBeVisible();
    await expect(ed).toHaveAttribute('data-kind', 'label');
    await alice.keyboard.type('Label');
    // The editor sits centred on the shape, inside it.
    const b = (await ed.boundingBox())!;
    expect(Math.abs(b.x + b.width / 2 - 400)).toBeLessThan(3);
    expect(Math.abs(b.y + b.height / 2 - 350)).toBeLessThan(3);
    expect(b.width).toBeLessThan(200);
    await alice.keyboard.press('Escape');
    await expect(ed).toBeHidden();
    await expectExport(
      request,
      board,
      (els) => {
        const l = live(els);
        return l.length === 1 && l[0].kind === 'Rectangle' && l[0].text === 'Label';
      },
      'label stored on the rectangle',
    );
    // Double-clicking empty canvas still makes a text element.
    await alice.mouse.dblclick(700, 600);
    await expect(ed).toHaveAttribute('data-kind', 'text');
    await alice.keyboard.press('Escape');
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
    if (info.project.metadata.backend === 'webgl2') {
      expect(backend).toBe('webgl2');
      await expect(alice.locator('#notice-fallback')).toBeVisible();
    } else {
      const hasGpu = await alice.evaluate(async () => !!(navigator as any).gpu && !!(await (navigator as any).gpu.requestAdapter()));
      if (requireGpu) expect(hasGpu, 'WebGPU adapter (XTT_E2E_REQUIRE_GPU is set)').toBe(true);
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
