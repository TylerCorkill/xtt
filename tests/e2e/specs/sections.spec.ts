// The class shape (XTT-31): placed from the panel, edited, and grown to fit.
import { test, expect, prepContext } from './fixtures';
import { signIn, userName, ready, panel, elements } from './finish-helpers';

test('a class is placed from the panel, edited and grows to fit', async ({ page, board }, info) => {
  await prepContext(page.context(), 'Ada', info);
  await signIn(page, userName('Owner', info), `/b/${board}`);
  await ready(page);
  const all = () => elements(page.request, board);

  await page.mouse.move(500, 300);
  await page.keyboard.press('/');
  await page.keyboard.type('class');
  await page.keyboard.press('Enter');
  await expect(panel(page)).toBeHidden();
  await expect.poll(async () => (await all()).length).toBe(1);
  const before = (await all())[0];
  expect(before.shape).toBe('uml.class');
  expect(before.text).toBe('ClassName\n---\n+ field: Type\n---\n+ method()');

  await page.keyboard.press('Enter');
  const editor = page.locator('textarea#text-editor');
  await expect(editor).toHaveAttribute('data-kind', 'sections');
  await expect(editor).toHaveValue(before.text!);
  await expect(editor).toHaveCSS('text-align', 'left');
  await expect(editor).toHaveCSS('white-space', 'pre');
  const text = 'Order\n---\n+ id: Uuid\n+ a_rather_long_field_name: Vec<OrderLine>\n---\n+ place()\n+ cancel()';
  await editor.fill(text);
  await page.screenshot({ path: info.outputPath('editing.png') });
  await page.keyboard.press('Escape');
  await expect(editor).toBeHidden();

  await expect.poll(async () => (await all())[0].text).toBe(text);
  const after = (await all())[0];
  expect(after.transform.x).toBe(before.transform.x);
  expect(after.transform.y).toBe(before.transform.y);
  expect(after.transform.w).toBeGreaterThan(before.transform.w);
  expect(after.transform.h).toBeGreaterThan(before.transform.h);
  await page.keyboard.press('Escape');
  await page.screenshot({ path: info.outputPath('light.png') });
  await page.emulateMedia({ colorScheme: 'dark' });
  await page.screenshot({ path: info.outputPath('dark.png') });
});
