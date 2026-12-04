// Text editing through the `textarea#text-editor` overlay: IME composition, multi-line text,
// sticky notes, font size and shape labels. Results are read from the export.
import {
  test, expect, openBoard, selectTool, drag, waitExport, live, ofKind, rgba, pickStyle,
} from './fixtures';

const editor = (p: import('@playwright/test').Page) => p.locator('textarea#text-editor');
/** Put the editor's caret after its last character. */
const caretToEnd = (p: import('@playwright/test').Page) =>
  editor(p).evaluate((el) => {
    const t = el as HTMLTextAreaElement;
    t.setSelectionRange(t.value.length, t.value.length);
  });

test.describe('text', () => {
  test('IME composition and insertText round-trip', async ({ alice, board, request }) => {
    await openBoard(alice, board);
    await selectTool(alice, 'text');
    await alice.mouse.click(400, 300);
    await expect(editor(alice)).toBeVisible();
    await expect(editor(alice)).toBeFocused();
    await editor(alice).evaluate((el) => {
      const log: string[] = ((window as any).__composition = []);
      for (const t of ['compositionstart', 'compositionupdate', 'compositionend']) {
        el.addEventListener(t, (e) => log.push(`${t}:${(e as CompositionEvent).data}`));
      }
    });
    // A real composition (Chromium's IME path): two updates, then the committed text.
    const cdp = await alice.context().newCDPSession(alice);
    await cdp.send('Input.imeSetComposition', { text: 'に', selectionStart: 1, selectionEnd: 1 });
    await cdp.send('Input.imeSetComposition', { text: 'にほん', selectionStart: 3, selectionEnd: 3 });
    await expect(editor(alice)).toHaveValue('にほん');
    await cdp.send('Input.insertText', { text: '日本' });
    const log = await alice.evaluate(() => (window as any).__composition as string[]);
    expect(log[0]).toBe('compositionstart:');
    expect(log).toContain('compositionupdate:にほん');
    expect(log[log.length - 1]).toBe('compositionend:日本');
    // insertText: text input without key events (dictation, emoji pickers, paste-like input).
    await alice.keyboard.insertText('語');
    await alice.keyboard.type(' ok');
    await expect(editor(alice)).toHaveValue('日本語 ok');
    await alice.keyboard.press('Escape');
    await expect(editor(alice)).toBeHidden();
    await waitExport(request, board, (els) => live(els).length === 1 && live(els)[0].kind === 'Text' && live(els)[0].text === '日本語 ok', 'composed text committed');
  });

  test('multi-line text keeps its lines and grows', async ({ alice, board, request }) => {
    await openBoard(alice, board);
    await selectTool(alice, 'text');
    await alice.mouse.click(400, 300);
    await alice.keyboard.type('first line');
    await alice.keyboard.press('Enter'); // a newline, not a commit
    await alice.keyboard.type('second');
    await alice.keyboard.press('Enter');
    await alice.keyboard.type('third');
    await expect(editor(alice)).toBeVisible();
    await alice.keyboard.press('ControlOrMeta+Enter'); // commits
    await expect(editor(alice)).toBeHidden();
    const els = await waitExport(request, board, (els) => live(els)[0]?.text === 'first line\nsecond\nthird', 'three lines');
    const t = live(els)[0].transform!;
    expect(t.h, 'three lines of 20px at line-height 1.25').toBeGreaterThanOrEqual(3 * 20 * 1.25 - 1);
    // Re-editing shows the same lines; adding one keeps them.
    await alice.mouse.dblclick(t.x + 20, t.y + 10);
    await expect(editor(alice)).toHaveValue('first line\nsecond\nthird');
    await caretToEnd(alice);
    await alice.keyboard.press('Enter');
    await alice.keyboard.type('fourth');
    await alice.keyboard.press('Escape');
    const after = await waitExport(request, board, (els) => live(els)[0]?.text === 'first line\nsecond\nthird\nfourth', 'four lines');
    expect(live(after)).toHaveLength(1);
    expect(live(after)[0].transform!.h).toBeGreaterThan(t.h);
  });

  test('sticky notes: click and drag sizes, text, note colour', async ({ alice, board, request }) => {
    await openBoard(alice, board);
    await selectTool(alice, 'sticky');
    await alice.mouse.click(450, 350);
    await expect(editor(alice)).toHaveAttribute('data-kind', 'sticky');
    await alice.keyboard.type('Click note');
    await alice.keyboard.press('Escape');
    await selectTool(alice, 'sticky');
    await drag(alice, 750, 250, 1050, 400);
    await expect(editor(alice)).toHaveAttribute('data-kind', 'sticky');
    await alice.keyboard.type('Wide note');
    await alice.keyboard.press('Escape');
    let els = await waitExport(request, board, (els) => ofKind(els, 'Sticky').filter((e) => e.text).length === 2, 'two notes');
    const click = ofKind(els, 'Sticky').find((e) => e.text === 'Click note')!;
    const wide = ofKind(els, 'Sticky').find((e) => e.text === 'Wide note')!;
    expect([click.transform!.w, click.transform!.h]).toEqual([200, 200]);
    expect(click.fill_color).toEqual(rgba('#edca71ff')); // yellow-300, the default note colour
    expect(wide.transform!.w).toBeCloseTo(300, 0);
    expect(wide.transform!.h).toBeCloseTo(150, 0);

    // Selected, a note offers the note colours only.
    const t = click.transform!;
    await alice.mouse.click(t.x + t.w / 2, t.y + t.h - 20);
    await expect(alice.locator('#style-panel')).toHaveAttribute('data-context', 'sticky');
    await expect(alice.locator('#style-panel button[data-style="fill"][data-sticky="true"]:visible')).toHaveCount(6);
    await expect(alice.locator('#style-panel button[data-style="fill"][data-sticky="false"]:visible')).toHaveCount(0);
    await pickStyle(alice, 'fill', '#ffb5d1ff');
    els = await waitExport(request, board, (els) => JSON.stringify(live(els).find((e) => e.id === click.id)!.fill_color) === JSON.stringify(rgba('#ffb5d1ff')), 'note turned pink');
    // Double-click edits the note's text in place.
    await alice.mouse.dblclick(t.x + 40, t.y + 40);
    await expect(editor(alice)).toHaveAttribute('data-kind', 'sticky');
    await expect(editor(alice)).toHaveValue('Click note');
    await caretToEnd(alice);
    await alice.keyboard.type('!');
    await alice.keyboard.press('Escape');
    await waitExport(request, board, (els) => live(els).find((e) => e.id === click.id)!.text === 'Click note!', 'note text edited');
  });

  test('font size: the current size for new text, resizing selected text', async ({ alice, board, request }) => {
    await openBoard(alice, board);
    await selectTool(alice, 'text');
    await expect(alice.locator('#style-panel [data-group="font"]')).toBeVisible();
    await pickStyle(alice, 'font', '28');
    await alice.mouse.click(400, 400);
    await alice.keyboard.type('Large');
    await alice.keyboard.press('Escape');
    let els = await waitExport(request, board, (els) => live(els)[0]?.text === 'Large', 'text committed');
    const before = live(els)[0];
    expect(before.font_size).toBe(28);

    // Select it and pick XL: the size and the box scale together, as one element.
    const t = before.transform!;
    await alice.mouse.click(t.x + t.w / 2, t.y + t.h / 2);
    await expect(alice.locator('#sr-status')).toHaveText('Text selected');
    await expect(alice.locator('#style-panel button[data-style="font"][data-value="28"]')).toHaveAttribute('aria-pressed', 'true');
    await pickStyle(alice, 'font', '36');
    els = await waitExport(request, board, (els) => live(els)[0]?.font_size === 36, 'font XL');
    const after = live(els)[0].transform!;
    expect(after.w).toBeCloseTo((t.w * 36) / 28, 0);
    expect(after.h).toBeCloseTo((t.h * 36) / 28, 0);
    expect(live(els)).toHaveLength(1);
    // The current size sticks for the next text.
    await selectTool(alice, 'text');
    await alice.mouse.click(400, 600);
    await expect(editor(alice)).toBeVisible();
    await alice.keyboard.type('Next');
    await alice.keyboard.press('Escape');
    await waitExport(request, board, (els) => live(els).find((e) => e.text === 'Next')?.font_size === 36, 'next text at XL');
  });

  test('labels inside shapes: double-click, Enter, re-edit, font size', async ({ alice, board, request }) => {
    await openBoard(alice, board);
    await selectTool(alice, 'ellipse');
    await drag(alice, 400, 300, 600, 420);
    await alice.mouse.dblclick(500, 360);
    await expect(editor(alice)).toHaveAttribute('data-kind', 'label');
    await alice.keyboard.type('Hi');
    await alice.keyboard.press('Escape');
    await waitExport(request, board, (els) => ofKind(els, 'Ellipse')[0]?.text === 'Hi', 'ellipse labelled');

    // Enter on the selected shape re-opens its label; Mod+Enter commits.
    await expect(alice.locator('#sr-status')).toHaveText('Ellipse selected');
    await alice.keyboard.press('Enter');
    await expect(editor(alice)).toHaveAttribute('data-kind', 'label');
    await expect(editor(alice)).toHaveValue('Hi');
    await caretToEnd(alice);
    await alice.keyboard.type(' there');
    await alice.keyboard.press('ControlOrMeta+Enter');
    await expect(editor(alice)).toBeHidden();
    await waitExport(request, board, (els) => ofKind(els, 'Ellipse')[0]?.text === 'Hi there', 'label re-edited');

    // The font group sizes the label of a selected shape.
    await expect(alice.locator('#style-panel [data-group="font"]')).toBeVisible();
    await pickStyle(alice, 'font', '16');
    await waitExport(request, board, (els) => ofKind(els, 'Ellipse')[0]?.font_size === 16, 'label font S');

    // A diamond: label typed, committed by clicking away (blur).
    await selectTool(alice, 'diamond');
    await drag(alice, 700, 300, 900, 450);
    await alice.keyboard.press('Enter');
    await expect(editor(alice)).toHaveAttribute('data-kind', 'label');
    await alice.keyboard.type('Decide');
    await alice.mouse.click(800, 650);
    await expect(editor(alice)).toBeHidden();
    const els = await waitExport(request, board, (els) => ofKind(els, 'Diamond')[0]?.text === 'Decide', 'diamond labelled');
    // Labels live on the shapes: no separate text elements.
    expect(ofKind(els, 'Text')).toHaveLength(0);
    expect(live(els)).toHaveLength(2);
  });
});
