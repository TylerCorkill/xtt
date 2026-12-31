// The array of the theory pack (XTT-61): placed from the panel, its cells typed as lines.
import { test, expect, prepContext } from './fixtures';
import { signIn, userName, ready, panel, elements } from './finish-helpers';

test('an array gets a cell for every typed line', async ({ page, board }, info) => {
  await prepContext(page.context(), 'Ada', info);
  await signIn(page, userName('Owner', info), `/b/${board}`);
  await ready(page);
  const all = () => elements(page.request, board);

  await page.mouse.move(500, 300);
  await page.keyboard.press('/');
  await page.keyboard.type('array');
  await page.keyboard.press('Enter');
  await expect(panel(page)).toBeHidden();
  await expect.poll(async () => (await all()).length).toBe(1);
  const before = (await all())[0];
  expect(before.shape).toBe('th.array');

  await page.keyboard.press('Enter');
  const editor = page.locator('textarea#text-editor');
  await expect(editor).toHaveAttribute('data-kind', 'cells');
  await expect(editor).toHaveValue(before.text!);
  await expect(editor).toHaveCSS('text-align', 'center');
  const text = '11\n22\n33\n44\n55\n66';
  await editor.fill(text);
  await page.screenshot({ path: info.outputPath('editing.png') });
  await page.keyboard.press('Escape');
  await expect(editor).toBeHidden();

  await expect.poll(async () => (await all())[0].text).toBe(text);
  expect((await all())[0].transform).toEqual(before.transform);
  await page.keyboard.press('Escape');
  await page.screenshot({ path: info.outputPath('light.png') });
  await page.emulateMedia({ colorScheme: 'dark' });
  await page.screenshot({ path: info.outputPath('dark.png') });
});
