// Arrowheads in the style panel: a head for each end, by mouse, keyboard and touch.
import { test, expect, openBoard, prepContext, drag, selectTool, exportBoard, expectExport, live,
  type Page, type ExportedElement } from './fixtures';

type Heads = { start: string; end: string };
const arrowsOf = (els: ExportedElement[]) => live(els).filter((e) => e.kind === 'Arrow');
const headsAre = (start: string, end: string) => (els: ExportedElement[]) => {
  const h = arrowsOf(els)[0]?.arrowheads as Heads | undefined;
  return h?.start === start && h.end === end;
};

const button = (page: Page, end: 'start' | 'end') => page.locator(`#style-panel [data-head-end="${end}"]`);
const menu = (page: Page, end: 'start' | 'end') => page.locator(`#head-menu-${end}`);
const choice = (page: Page, end: 'start' | 'end', value: string) => menu(page, end).locator(`[data-value="${value}"]`);

async function drawArrow(page: Page, y: number) {
  await selectTool(page, 'arrow');
  await drag(page, 400, y, 650, y);
}

/** Choose a head with the mouse. */
async function pick(page: Page, end: 'start' | 'end', value: string) {
  await button(page, end).click();
  await choice(page, end, value).click();
}

async function expectShown(page: Page, start: string, end: string) {
  for (const [which, value] of [['start', start], ['end', end]] as const) {
    await expect(button(page, which)).toHaveAttribute('data-value', value);
    await expect(menu(page, which).locator('[aria-pressed="true"]')).toHaveCount(1);
    await expect(choice(page, which, value)).toHaveAttribute('aria-pressed', 'true');
  }
}

test('a head for each end, by mouse and by keyboard, kept across a reload', async ({ alice, board, request }) => {
  await openBoard(alice, board);
  await drawArrow(alice, 300);
  await pick(alice, 'start', 'filled-diamond');
  await expect(button(alice, 'start')).toBeFocused();
  await pick(alice, 'end', 'none');
  await expectExport(request, board, headsAre('FilledDiamond', 'None'), 'both picks are saved');
  await expectShown(alice, 'filled-diamond', 'none');
  const points = arrowsOf(await exportBoard(request, board))[0].points;
  const transform = arrowsOf(await exportBoard(request, board))[0].transform;

  // Keyboard only: Tab to End, Enter opens, arrows move in the grid, Space picks.
  await button(alice, 'start').focus();
  await alice.keyboard.press('Tab');
  await expect(button(alice, 'end')).toBeFocused();
  await alice.keyboard.press('Enter');
  await expect(choice(alice, 'end', 'none')).toBeFocused();
  await alice.keyboard.press('ArrowDown');
  await alice.keyboard.press('ArrowRight');
  await expect(choice(alice, 'end', 'open-diamond')).toBeFocused();
  await alice.keyboard.press('Space');
  await expect(menu(alice, 'end')).toBeHidden();
  await expect(button(alice, 'end')).toBeFocused();
  await expectExport(request, board, headsAre('FilledDiamond', 'OpenDiamond'), 'only the end changed');
  const after = arrowsOf(await exportBoard(request, board))[0];
  expect(after.points, 'the arrow keys did not nudge the arrow').toEqual(points);
  expect(after.transform).toEqual(transform);

  // Escape closes the grid, keeps the selection and returns focus; so does Space to open.
  await alice.keyboard.press('Space');
  await expect(menu(alice, 'end')).toBeVisible();
  await alice.keyboard.press('Escape');
  await expect(menu(alice, 'end')).toBeHidden();
  await expect(button(alice, 'end')).toBeFocused();
  await expect(alice.locator('#style-panel [data-group="arrowheads"]')).toBeVisible();
  // Tab and an outside click close it too.
  await button(alice, 'end').click();
  await alice.keyboard.press('Tab');
  await expect(menu(alice, 'end')).toBeHidden();
  await button(alice, 'end').click();
  await alice.mouse.click(900, 600);
  await expect(menu(alice, 'end')).toBeHidden();

  await alice.reload();
  await openBoard(alice, board);
  await expectExport(request, board, headsAre('FilledDiamond', 'OpenDiamond'), 'kept');
  await selectTool(alice, 'select');
  await alice.mouse.click(525, 300);
  await expectShown(alice, 'filled-diamond', 'open-diamond');
});

test('a mixed end says so and presses nothing', async ({ alice, board, request }) => {
  await openBoard(alice, board);
  await drawArrow(alice, 250);
  await pick(alice, 'end', 'circle');
  await drawArrow(alice, 400);
  await expectExport(request, board, (els) => arrowsOf(els).length === 2, 'two arrows');
  await selectTool(alice, 'select');
  await alice.keyboard.press('ControlOrMeta+a');
  await expect(button(alice, 'end')).toHaveAttribute('data-value', 'mixed');
  await expect(button(alice, 'end')).toHaveAccessibleName('End head: mixed');
  await expect(menu(alice, 'end').locator('[aria-pressed="true"]')).toHaveCount(0);
  await expect(button(alice, 'start')).toHaveAccessibleName('Start head: No head');
});

test('named, 40px by touch, and not clipped on a phone', async ({ browser, board }, info) => {
  const ctx = await browser.newContext({ viewport: { width: 375, height: 812 }, hasTouch: true, isMobile: true });
  await prepContext(ctx, 'Tess', info);
  const page = await ctx.newPage();
  await openBoard(page, board);
  await selectTool(page, 'arrow');
  await drag(page, 60, 300, 260, 300);
  await page.locator('#style-panel-toggle').tap();
  for (const end of ['start', 'end'] as const) {
    const check = async (el: ReturnType<typeof button>) => {
      await expect(el).toHaveAccessibleName(/\S/);
      const box = (await el.boundingBox())!;
      expect(box.width).toBeGreaterThanOrEqual(40);
      expect(box.height).toBeGreaterThanOrEqual(40);
      expect(box.x).toBeGreaterThanOrEqual(0);
      expect(box.x + box.width).toBeLessThanOrEqual(375);
    };
    await button(page, end).scrollIntoViewIfNeeded();
    await check(button(page, end));
    await button(page, end).tap();
    const choices = menu(page, end).locator('button');
    await expect(choices).toHaveCount(12);
    for (const c of await choices.all()) {
      await check(c);
      const box = (await c.boundingBox())!;
      expect(box.y).toBeGreaterThanOrEqual(0);
      expect(box.y + box.height).toBeLessThanOrEqual(812);
    }
    await choice(page, end, 'bar').tap();
    await expect(button(page, end)).toHaveAccessibleName(`${end === 'start' ? 'Start' : 'End'} head: Bar`);
  }
  await ctx.close();
});
