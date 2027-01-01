// Safari-specific WebGPU gaps. Playwright's WebKit build implements more of GPUAdapterInfo than
// shipping Safari, so we remove the members Safari lacks to reproduce its boot path.
import { test, expect } from '@playwright/test';
import { openBoard, boardId, drag } from './fixtures';

test('boots, connects and draws when GPUAdapterInfo lacks subgroup sizes (Safari)', async ({ page }, info) => {
  await page.addInitScript(() => {
    try { localStorage.setItem('xtt:name', 'Safari'); } catch {} // skip the first-visit name dialog
    const P = (globalThis as any).GPUAdapterInfo?.prototype;
    if (!P) return;
    for (const k of ['subgroupMinSize', 'subgroupMaxSize']) {
      for (let o = P; o; o = Object.getPrototypeOf(o)) {
        if (Object.prototype.hasOwnProperty.call(o, k)) { delete o[k]; break; }
      }
    }
  });
  await openBoard(page, boardId(info));
  await expect(page.locator('body')).toHaveAttribute('data-boot', 'ready');
  // A fallback renderer would also boot and draw, and wouldn't exercise the gap above.
  await expect(page.locator('body')).toHaveAttribute('data-backend', info.project.metadata.backend);
  await expect(page.locator('#conn-status')).toHaveAttribute('data-state', 'online');

  // Interaction works: draw a rectangle and it becomes undoable.
  await page.locator('#toolbar button[data-tool="rectangle"]').click();
  await drag(page, 400, 300, 600, 450);
  await expect(page.locator('#btn-undo')).toBeEnabled();
  expect((page as any).__errors).toEqual([]);
});
