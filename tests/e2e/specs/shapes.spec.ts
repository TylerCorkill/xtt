// The Shapes menu (XTT-56): arming by mouse, placing from the keyboard, keys and touch.
import { test, expect, boardId, prepContext } from './fixtures';
import type { Page } from '@playwright/test';

const NAMES = [
  'Process', 'Decision', 'Terminator', 'Data', 'Document', 'Multi-document', 'Database',
  'Predefined process', 'Manual input', 'Manual operation', 'Preparation', 'Delay',
  'Display', 'Stored data', 'Internal storage', 'On-page connector', 'Off-page connector', 'Merge',
  'Sort', 'Collate', 'Summing junction', 'Or junction', 'Card', 'Note',
];

async function board(page: Page) {
  await prepContext(page.context(), 'Ada', test.info());
  await page.goto(`/b/${boardId(test.info())}`);
  await expect(page.locator('body')).toHaveAttribute('data-boot', 'ready');
  await expect(page.locator('#btn-shapes')).toBeEnabled();
}

const button = (page: Page) => page.getByRole('button', { name: 'Shapes', exact: true });
const menu = (page: Page) => page.getByRole('menu', { name: 'Shapes' });
const item = (page: Page, name: string) => menu(page).getByRole('menuitemradio', { name, exact: true });
const status = (page: Page) => page.locator('#sr-status');

test('the menu lists the catalogue and arms a shape by mouse', async ({ page }) => {
  await board(page);
  await button(page).hover();
  await expect(menu(page)).toBeHidden();
  await button(page).click();
  await expect(menu(page)).toBeVisible();
  await expect(button(page)).toHaveAttribute('aria-expanded', 'true');
  await expect(menu(page).getByRole('menuitemradio')).toHaveText(NAMES);
  await expect(menu(page).locator('svg path.shape-stroke')).toHaveCount(NAMES.length);
  await item(page, 'Database').click();
  await expect(menu(page)).toBeHidden();
  await expect(page.locator('body')).toHaveAttribute('data-tool', 'shape');
  await expect(button(page)).toHaveAttribute('aria-pressed', 'true');
  await expect(status(page)).toHaveText('Database');
  await page.mouse.move(400, 300);
  await page.mouse.down();
  await page.mouse.move(600, 450, { steps: 4 });
  await page.mouse.up();
  await expect(status(page)).toHaveText('Database selected');
  await expect(page.locator('body')).toHaveAttribute('data-tool', 'select');
});

test('keys open, move, close and place', async ({ page }) => {
  await board(page);
  await button(page).focus();
  for (const key of ['Enter', 'Space', 'ArrowDown']) {
    await page.keyboard.press(key);
    await expect(menu(page)).toBeVisible();
    await expect(item(page, 'Process')).toBeFocused();
    await page.keyboard.press('Escape');
    await expect(menu(page)).toBeHidden();
    await expect(button(page)).toBeFocused();
  }
  await page.keyboard.press('Enter');
  await page.keyboard.press('ArrowRight');
  await expect(item(page, 'Decision')).toBeFocused();
  await page.keyboard.press('ArrowDown');
  await expect(item(page, 'Document')).toBeFocused();
  await page.keyboard.press('End');
  await expect(item(page, 'Note')).toBeFocused();
  await page.keyboard.press('Home');
  await expect(item(page, 'Process')).toBeFocused();
  await page.keyboard.press('Tab');
  await expect(menu(page)).toBeHidden();

  // Two placements in a row are both announced.
  await page.evaluate(() => {
    const w = window as unknown as { said: string[] };
    w.said = [];
    const el = document.querySelector('#sr-status')!;
    new MutationObserver(() => el.textContent && w.said.push(el.textContent)).observe(el, { childList: true, characterData: true, subtree: true });
  });
  for (let i = 0; i < 2; i++) {
    await button(page).focus();
    await page.keyboard.press('Enter');
    await page.keyboard.press('Enter');
    await expect(menu(page)).toBeHidden();
    await expect(page.locator('#board')).toBeFocused();
    await expect.poll(() => page.evaluate(() => (window as unknown as { said: string[] }).said.filter((s) => s.trim() === 'Process selected').length)).toBe(i + 1);
  }
});

test.describe('on a phone', () => {
  test.use({ viewport: { width: 390, height: 844 }, hasTouch: true, isMobile: true });

  test('tap the button, pick and place', async ({ page }) => {
    await board(page);
    await button(page).tap();
    await expect(menu(page)).toBeVisible();
    const box = (await menu(page).boundingBox())!;
    expect(box.x).toBeGreaterThanOrEqual(0);
    expect(box.x + box.width).toBeLessThanOrEqual(390);
    expect(box.y + box.height).toBeLessThanOrEqual(844);
    for (const el of [button(page), ...(await menu(page).getByRole('menuitemradio').all())]) {
      const b = (await el.boundingBox())!;
      expect(Math.min(b.width, b.height)).toBeGreaterThanOrEqual(40);
    }
    await item(page, 'Delay').tap();
    await expect(menu(page)).toBeHidden();
    await page.touchscreen.tap(195, 500);
    await expect(status(page)).toHaveText('Delay selected');
  });
});
