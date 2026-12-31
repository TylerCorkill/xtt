// Building a whole diagram as a person does: shapes from the panel, their text, arrows drawn
// and styled. Used by the software and systems finish lines.
import * as fs from 'node:fs';
import { expect, selectTool, drag, exportBoard, type Page } from './fixtures';
import type { APIRequestContext, TestInfo } from '@playwright/test';
import { elements, panel, settle, thumbnail, exportPng, type El } from './finish-helpers';

export type Pt = { x: number; y: number };

export function diagram(page: Page, board: string) {
  const all = () => elements(page.request, board);
  const get = async (id: unknown) => (await all()).find((e) => JSON.stringify(e.id) === JSON.stringify(id))!;

  async function deselect() {
    await selectTool(page, 'select');
    await page.keyboard.press('Escape');
  }

  /** The one element added by `act`. */
  async function added(act: () => Promise<void>): Promise<El> {
    const before = new Set((await all()).map((e) => JSON.stringify(e.id)));
    await act();
    let found: El | undefined;
    await expect.poll(async () => (found = (await all()).find((e) => !before.has(JSON.stringify(e.id)))) !== undefined).toBe(true);
    return found!;
  }

  /** Replace the selected element's text. */
  async function type(id: unknown, text: string) {
    await page.keyboard.press('Enter');
    const editor = page.locator('textarea#text-editor');
    await expect(editor).toBeVisible();
    await editor.fill(text);
    await page.keyboard.press('Escape');
    await expect(editor).toBeHidden();
    await expect.poll(async () => (await get(id)).text).toBe(text);
  }

  /** Search the panel for `name` and place it with its centre at `at`. */
  async function place(name: string, at: Pt, text?: string): Promise<El> {
    await deselect();
    await page.mouse.move(at.x, at.y);
    await settle(page);
    const e = await added(async () => {
      await page.keyboard.press('/');
      await page.keyboard.type(name);
      await page.keyboard.press('Enter');
      await expect(panel(page)).toBeHidden();
    });
    if (text !== undefined) await type(e.id, text);
    return get(e.id);
  }

  /** Drag the bottom right handle of the just placed, still selected, `e` to `to`. */
  async function stretch(e: El, to: Pt) {
    await settle(page);
    const t = (await get(e.id)).transform;
    await drag(page, t.x + t.w, t.y + t.h, to.x, to.y);
    await expect.poll(async () => Math.abs((await get(e.id)).transform.h - (to.y - t.y))).toBeLessThan(2);
    return get(e.id);
  }

  /** Plain text of its own, with its top left near `at`. */
  async function note(at: Pt, text: string) {
    await deselect();
    await selectTool(page, 'text');
    return added(async () => {
      await page.mouse.click(at.x, at.y);
      const editor = page.locator('textarea#text-editor');
      await expect(editor).toBeVisible();
      await editor.fill(text);
      await page.keyboard.press('Escape');
      await expect(editor).toBeHidden();
    });
  }

  async function head(end: 'start' | 'end', value: string) {
    await page.locator(`#style-panel [data-head-end="${end}"]`).click();
    await page.locator(`#head-menu-${end} [data-value="${value}"]`).click();
  }

  type Look = { start?: string; end?: string; dash?: 'solid' | 'dashed'; label?: string; via?: Pt };
  /** An arrow from one point to another, with its heads, line style and label. */
  async function arrow(from: Pt, to: Pt, { start = 'none', end = 'arrow', dash = 'solid', label, via }: Look = {}) {
    await deselect();
    await page.keyboard.press('a');
    const a = await added(async () => {
      if (!via) return drag(page, from.x, from.y, to.x, to.y);
      // Out of the shape and back, which is how an arrow gets both ends on it.
      await page.mouse.move(from.x, from.y);
      await page.mouse.down();
      await page.mouse.move(via.x, via.y, { steps: 8 });
      await page.mouse.move(to.x, to.y, { steps: 8 });
      await page.mouse.up();
    });
    await expect(page.locator('#style-panel [data-group="routing"]')).toBeVisible();
    await head('start', start);
    await head('end', end);
    await page.locator(`#style-panel [data-style="dash"][data-value="${dash}"]`).click();
    if (label !== undefined) await type(a.id, label);
    return get(a.id);
  }

  return { all, get, deselect, type, place, stretch, note, arrow };
}

export const box = (e: El) => {
  const { x, y, w, h } = e.transform;
  return { x, y, w, h, l: x, r: x + w, t: y, b: y + h, cx: x + w / 2, cy: y + h / 2 };
};

/** Light and dark screenshots, the PNG export and the thumbnail (as SVG and as a picture). */
export async function pictures(page: Page, request: APIRequestContext, board: string, info: TestInfo, name: string) {
  await selectTool(page, 'select');
  await page.keyboard.press('Escape');
  await page.mouse.move(2, 2);
  for (const scheme of ['dark', 'light'] as const) {
    await page.emulateMedia({ colorScheme: scheme });
    await settle(page);
    await page.waitForTimeout(400);
    await page.screenshot({ path: info.outputPath(`${name}-${scheme}.png`) });
  }
  const png = await exportPng(page, info, `${name}-export`);
  const svg = await thumbnail(request, board, info, `${name}-thumbnail`);
  const view = await page.context().newPage();
  await view.setContent(`<style>body{margin:0;background:#fff}svg{width:1200px;height:auto;display:block}</style>${svg}`);
  await view.locator('body > svg').screenshot({ path: info.outputPath(`${name}-thumbnail.png`) });
  await view.close();
  fs.writeFileSync(info.outputPath(`${name}.json`), JSON.stringify(await exportBoard(request, board), null, 1));
  return { png, svg };
}
