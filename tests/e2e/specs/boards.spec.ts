// The /boards page (dev login; the spawned server sets XTT_DEV_LOGIN=1): the empty state,
// a page of 12 with a pager, a thumbnail for a drawn board, rename, search, filters, the
// list view, delete, and thumbnail access for someone signed out.
import { test, expect, openBoard, waitForBoard, drawRect, expectExport, live, skipOrFail, type Page } from './fixtures';

async function signIn(page: Page, name: string, next: string) {
  await page.goto(`/login?next=${encodeURIComponent(next)}`);
  await expect(page.locator('#login-providers')).toBeVisible();
  await page.locator('#login-dev-name').fill(name);
  await page.locator('#login-dev button[type=submit]').click();
  await page.waitForURL((u) => u.pathname === next);
}

/** Console errors on a page from now on. */
function watchErrors(page: Page): string[] {
  const errors: string[] = [];
  page.on('pageerror', (e) => errors.push(String(e)));
  page.on('console', (m) => { if (m.type() === 'error') errors.push(m.text()); });
  return errors;
}

test.describe('boards page', () => {
  test.beforeEach(async ({ request }) => {
    const cfg = await (await request.get('/api/auth/config')).json();
    skipOrFail(!cfg.enabled_providers.includes('dev'), 'server was started without XTT_DEV_LOGIN=1');
  });

  test('lists boards a page at a time, with thumbnails and owner actions', async ({ alice, browser, board }, info) => {
    test.setTimeout(180_000);
    // A user of its own, so the list holds only this test's boards.
    const user = `Boards ${info.project.name} ${Date.now().toString(36)}`;
    await signIn(alice, user, '/boards');
    await expect(alice.locator('body')).toHaveAttribute('data-status', 'empty');
    await expect(alice.locator('#boards-empty h2')).toHaveText('No boards yet');

    // 13 boards: opening an empty board signed in claims it.
    const ids = Array.from({ length: 13 }, (_, i) => `${board.slice(0, 58)}-${i}`);
    await openBoard(alice, ids[0]);
    for (const id of ids.slice(1)) {
      await alice.goto(`/b/${id}`);
      await waitForBoard(alice);
    }
    // Draw on the first one last, so it's the most recently edited.
    await alice.goto(`/b/${ids[0]}`);
    await waitForBoard(alice);
    await drawRect(alice, 400, 300, 600, 420);
    await expectExport(alice.request, ids[0], (els) => live(els).length === 1, 'rect stored');

    const errors = watchErrors(alice);
    await alice.goto('/boards');
    await expect(alice.locator('body')).toHaveAttribute('data-status', 'ready');
    const cards = alice.locator('#boards-grid .board-card');
    await expect(cards).toHaveCount(12);
    await expect(alice.locator('#boards-range')).toHaveText('1–12 of 13 boards');
    const first = cards.first();
    await expect(first).toHaveAttribute('data-board-id', ids[0]);
    await expect(first.locator('.board-card-title')).toHaveText('Untitled board');
    await expect(first.locator('.board-thumb')).toHaveAttribute('data-thumb', 'ready');
    // An empty board has no preview.
    await expect(cards.nth(1).locator('.board-thumb')).toHaveAttribute('data-thumb', 'none');

    // Page 2 has the 13th; the page is in the URL.
    await alice.locator('#boards-next').click();
    await expect(cards).toHaveCount(1);
    await expect(alice).toHaveURL(/\/boards\?page=2$/);
    await expect(alice.locator('#boards-pages [aria-current="page"]')).toHaveText('2');
    await alice.locator('#boards-prev').click();
    await expect(cards).toHaveCount(12);

    // Rename from the card menu.
    await first.locator('.board-more').click();
    const menu = alice.locator('#board-menu');
    await expect(menu).toBeVisible();
    await expect(menu.locator('[role=menuitem]:visible')).toHaveText(['Open in new tab', 'Rename…', 'Share…', 'Copy link', 'Delete…']);
    await menu.locator('[data-board-action="rename"]').click();
    await alice.locator('#rename-input').fill('Q3 product roadmap');
    await alice.locator('#rename-form button[type=submit]').click();
    await expect(alice.locator('#rename-dialog')).toBeHidden();
    await expect(first.locator('.board-card-title')).toHaveText('Q3 product roadmap');

    // Share: make it public from here.
    await first.locator('.board-more').click();
    await menu.locator('[data-board-action="share"]').click();
    const share = alice.locator('#boards-share-dialog');
    await expect(share.locator('#share-url')).toHaveValue(new RegExp(`/b/${ids[0]}$`));
    await expect(share.locator('#share-counts')).toHaveText('0 members · 0 active invite links.');
    await share.locator('[data-visibility="public"]').click();
    await expect(first.locator('.board-vis')).toHaveText('Anyone with the link');
    await share.locator('footer [data-close]').click();
    await expect(share).toBeHidden();

    // Search and filters.
    await alice.locator('#boards-search').fill('roadmap');
    await expect(cards).toHaveCount(1);
    await expect(alice).toHaveURL(/q=roadmap/);
    await expect(alice.locator('#boards-pager')).toBeHidden();
    await alice.locator('#boards-filter [data-filter="shared"]').click();
    await expect(alice.locator('body')).toHaveAttribute('data-status', 'empty');
    await expect(alice.locator('#boards-empty h2')).toHaveText('No boards found');
    await alice.locator('#boards-empty-clear').click();
    await expect(cards).toHaveCount(12);
    await expect(alice).toHaveURL(/\/boards$/);

    // List view, remembered across a reload.
    await alice.locator('#boards-view [data-view="list"]').click();
    await expect(alice.locator('#boards-rows tr')).toHaveCount(12);
    await expect(alice.locator('#boards-grid')).toBeHidden();
    await alice.reload();
    await expect(alice.locator('#boards-rows tr').first()).toContainText('Q3 product roadmap');
    await alice.locator('#boards-view [data-view="grid"]').click();

    // Delete the newest board: 12 left, no pager.
    await first.locator('.board-more').click();
    await menu.locator('[data-board-action="delete"]').click();
    await expect(alice.locator('#delete-title')).toHaveText('Delete “Q3 product roadmap”?');
    await alice.locator('#delete-confirm').click();
    await expect(cards).toHaveCount(12);
    await expect(alice.locator(`#boards-grid [data-board-id="${ids[0]}"]`)).toHaveCount(0);
    await expect(alice.locator('#boards-pager')).toBeHidden();
    expect(errors).toEqual([]);

    // The account page previews the 3 latest; its old #boards link lands here.
    await alice.goto('/account');
    await expect(alice.locator('#account-boards li')).toHaveCount(3);
    await alice.goto('/account#boards');
    await alice.waitForURL((u) => u.pathname === '/boards');

    // Signed out: /boards goes to sign-in, and a private board's thumbnail is refused.
    const anon = await browser.newContext();
    try {
      const page = await anon.newPage();
      await page.goto('/boards');
      await page.waitForURL((u) => u.pathname === '/login' && u.searchParams.get('next') === '/boards');
      const r = await page.request.get(`/api/boards/${ids[1]}/thumbnail`);
      expect(r.status()).toBe(401);
    } finally {
      await anon.close();
    }
  });
});
