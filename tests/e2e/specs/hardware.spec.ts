// The hardware pack (XTT-51): a NAND from the shapes panel, wired at one of its pins.
import { test, expect, drag, prepContext } from './fixtures';
import { ready, elements, pathOf, saved } from './finish-helpers';

test('a NAND placed from the panel takes a wire on its pin', async ({ page, request, board }, info) => {
  await prepContext(page.context(), 'Ada', info);
  await page.goto(`/b/${board}`);
  await ready(page);
  const all = () => elements(request, board);
  const count = (n: number) => expect.poll(async () => (await all()).length).toBe(n);

  await page.mouse.move(640, 400);
  await page.keyboard.press('/');
  await page.keyboard.type('NAND');
  await page.keyboard.press('Enter');
  await count(1);
  const [gate] = await all();
  expect(gate.shape).toBe('hw.nand');
  expect([gate.transform.w, gate.transform.h]).toEqual([96, 64]);

  // Dropped a little off the top input: it takes the pin, and its tip is on it.
  const pin = { x: gate.transform.x, y: gate.transform.y + 18 };
  await page.keyboard.press('Escape');
  await page.keyboard.press('a');
  await drag(page, 420, 250, pin.x + 3, pin.y - 2);
  await count(2);
  const arrow = (await saved(page, request, board)).find((e) => e.kind === 'Arrow')!;
  expect(arrow.bindings?.end).toBeTruthy();
  const tip = pathOf(arrow).at(-1)!;
  expect(Math.hypot(tip.x - pin.x, tip.y - pin.y)).toBeLessThan(0.1);
  await page.screenshot({ path: info.outputPath('wired.png') });
});
