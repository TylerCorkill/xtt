// The wireframe shapes (XTT-34): placed from the panel, their text edited, two connected.
import { test, expect, drag, prepContext } from './fixtures';
import { ready, elements, centre, labelSelected, saved, type El } from './finish-helpers';

const SHAPES = [
  ['Window', 'bp.window'],
  ['Phone screen', 'bp.phone-screen'],
  ['Button', 'bp.button'],
  ['Text input', 'bp.input'],
  ['Checkbox', 'bp.checkbox'],
  ['Menu', 'bp.menu'],
  ['Image', 'bp.image'],
  ['Data grid', 'bp.table'],
] as const;

test('the eight wireframe shapes keep their text and arrows over a reload', async ({ page, request, board }, info) => {
  await prepContext(page.context(), 'Ada', info);
  await page.goto(`/b/${board}`);
  await ready(page);
  const all = () => elements(request, board);
  const count = (n: number) => expect.poll(async () => (await all()).length).toBe(n);

  for (const [i, [name, shape]] of SHAPES.entries()) {
    await page.mouse.move(360 + 240 * (i % 4), i < 4 ? 220 : 500);
    await page.keyboard.press('/');
    await page.keyboard.type(name);
    await page.keyboard.press('Enter');
    await count(i + 1);
    expect((await all()).some((e) => e.shape === shape)).toBe(true);
    if (shape === 'bp.button' || shape === 'bp.table') {
      // Enter selects all of the starting text, so typing replaces it.
      await labelSelected(page, shape === 'bp.button' ? 'Save' : 'Id');
    }
    await page.keyboard.press('Escape');
  }
  const placed = await all();
  const at = (shape: string) => centre(placed.find((e) => e.shape === shape)!);
  await page.keyboard.press('a');
  await drag(page, at('bp.button').x, at('bp.button').y, at('bp.table').x, at('bp.table').y);
  await count(9);

  const state = (els: El[]) =>
    els.map((e) => [e.kind, e.shape ?? '', e.text ?? '', JSON.stringify(e.transform)].join('|')).sort();
  const done = await saved(page, request, board);
  expect(done.find((e) => e.shape === 'bp.button')!.text).toContain('Save');
  const before = state(done);
  const arrow = done.find((e) => e.kind === 'Arrow')!;
  expect(arrow.bindings?.start && arrow.bindings?.end).toBeTruthy();
  await page.reload();
  await ready(page);
  expect(state(await all())).toEqual(before);
  await page.screenshot({ path: info.outputPath('wireframe.png') });
});
