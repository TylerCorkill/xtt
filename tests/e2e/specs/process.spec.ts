// The BPMN shapes (XTT-33) and a turned pool title (XTT-71), from the shapes panel.
import { test, expect, drag, prepContext, inkPixels } from './fixtures';
import { ready, elements, centre, labelSelected, settle, type El } from './finish-helpers';
import type { Page } from '@playwright/test';

async function place(page: Page, name: string, x: number, y: number) {
  await page.mouse.move(x, y);
  await page.keyboard.press('/');
  await page.keyboard.type(name);
  await page.keyboard.press('Enter');
}

test('a pool and a lane take a turned title typed upright', async ({ page, request, board }, info) => {
  await prepContext(page.context(), 'Ada', info);
  await page.goto(`/b/${board}`);
  await ready(page);
  const all = () => elements(request, board);
  const count = (n: number) => expect.poll(async () => (await all()).length).toBe(n);

  for (const [i, name, shape] of [[1, 'Pool', 'bp.pool'], [2, 'Lane', 'bp.lane']] as const) {
    await place(page, name, 640, i === 1 ? 260 : 540);
    await count(i);
    const el = (await all()).find((e) => e.shape === shape)!;
    const { x, y, h } = el.transform;
    // In the band, clear of its two lines; and beyond it, where an upright title would reach.
    const band = () => inkPixels(page, x + 6, y + h / 2 - 40, 32, 80);
    const beside = () => inkPixels(page, x + 50, y + h / 2 - 12, 80, 24);
    await page.keyboard.press('Escape');
    await settle(page);
    const before = await band();

    await page.mouse.dblclick(x + 22, y + h / 2);
    const editor = page.locator('textarea#text-editor');
    await expect(editor).toBeVisible();
    const box = (await editor.boundingBox())!;
    expect(box.width).toBeGreaterThan(box.height);
    expect(Math.abs(box.x + box.width / 2 - (x + 22))).toBeLessThan(2);
    await page.keyboard.type('Sales team');
    await page.keyboard.press('Escape');
    await expect(editor).toBeHidden();
    await page.keyboard.press('Escape');
    await settle(page);
    await expect.poll(band).toBeGreaterThan(before + 40);
    expect(await beside()).toBe(0);
    await expect.poll(async () => (await all()).find((e) => e.shape === shape)!.text).toBe('Sales team');
  }
  await page.screenshot({ path: info.outputPath('lanes.png') });
});

test('an event, a task and a gateway are placed, connected and labelled', async ({ page, request, board }, info) => {
  await prepContext(page.context(), 'Ada', info);
  await page.goto(`/b/${board}`);
  await ready(page);
  const all = () => elements(request, board);
  const count = (n: number) => expect.poll(async () => (await all()).length).toBe(n);

  const names = ['Start event', 'Task', 'Exclusive gateway'];
  for (const [i, name] of names.entries()) {
    await place(page, name, 400 + 240 * i, 360);
    await count(i + 1);
    await labelSelected(page, `Step ${i + 1}`);
    await page.keyboard.press('Escape');
  }
  const placed: El[] = await all();
  expect(placed.map((e) => e.shape).sort()).toEqual(['bp.exclusive', 'bp.start', 'bp.task']);
  const at = (shape: string) => centre(placed.find((e) => e.shape === shape)!);
  for (const [i, [from, to]] of [['bp.start', 'bp.task'], ['bp.task', 'bp.exclusive']].entries()) {
    await page.keyboard.press('a');
    await drag(page, at(from).x, at(from).y, at(to).x, at(to).y);
    await count(4 + i);
    await page.keyboard.press('Escape');
  }
  const arrows = (await all()).filter((e) => e.kind === 'Arrow');
  expect(arrows.every((a) => a.bindings?.start && a.bindings?.end)).toBe(true);
  await expect.poll(async () => (await all()).map((e) => e.text).filter(Boolean).sort()).toEqual(['Step 1', 'Step 2', 'Step 3']);
  await page.screenshot({ path: info.outputPath('process.png') });
});
