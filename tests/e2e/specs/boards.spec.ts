// The /boards page (dev login; the spawned server sets XTT_DEV_LOGIN=1): the empty state,
// a page of 12 with a pager, a thumbnail for a drawn board, rename, search, filters, the
// list view, delete, and thumbnail access for someone signed out.
import {
  accountsTest as test, expect, openBoard, waitForBoard, drawRect, expectExport, exportBoard, live, type Page,
  mainBase, userName, call, devSignIn, claimBoard, createInvite, acceptInvite,
} from './fixtures';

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
    test.skip(!cfg.enabled_providers.includes('dev'), 'server was started without XTT_DEV_LOGIN=1');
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

  test('filters, search, the empty state and paging edges', async ({ alice, bob, board }, info) => {
    test.setTimeout(120_000);
    const base = mainBase(info);
    const cards = alice.locator('#boards-grid > li[data-board-id]');
    expect((await devSignIn(alice.request, base, userName(info, 'Lister'))).status()).toBe(204);

    // A new user: "No boards yet", with New board and no Clear.
    await alice.goto('/boards');
    await expect(alice.locator('body')).toHaveAttribute('data-status', 'empty');
    await expect(alice.locator('#boards-empty-h')).toHaveText('No boards yet');
    await expect(alice.locator('#boards-empty-new')).toBeVisible();
    await expect(alice.locator('#boards-empty-clear')).toBeHidden();

    // 11 boards of her own, 2 shared with her by Bob: 13 in all.
    const stem = board.slice(0, 56);
    const owned = Array.from({ length: 11 }, (_, i) => `${stem}-o${i}`);
    const shared = [`${stem}-s0`, `${stem}-s1`];
    for (const id of owned) await claimBoard(alice, base, id);
    expect((await devSignIn(bob.request, base, userName(info, 'Sharer'))).status()).toBe(204);
    for (const id of shared) {
      await claimBoard(bob, base, id);
      const inv = await createInvite(bob.request, base, id);
      expect((await acceptInvite(alice.request, base, inv.url)).status()).toBe(200);
    }
    expect((await call(bob.request, base, 'PATCH', `/api/boards/${shared[0]}`, { title: 'Zebra plan' })).status()).toBe(200);
    expect((await call(alice.request, base, 'PATCH', `/api/boards/${owned[3]}`, { title: 'zebra notes' })).status()).toBe(200);

    // Page 1 of 2.
    await alice.goto('/boards');
    await expect(alice.locator('body')).toHaveAttribute('data-status', 'ready');
    await expect(cards).toHaveCount(12);
    await expect(alice.locator('#boards-range')).toHaveText('1–12 of 13 boards');
    await expect(alice.locator('#boards-prev')).toBeDisabled();
    await expect(alice.locator('#boards-next')).toBeEnabled();
    await expect(alice.locator('#boards-pages button')).toHaveText(['1', '2']);

    // Past the end clamps to the last page; nonsense pages are page 1.
    await alice.goto('/boards?page=99');
    await expect(alice).toHaveURL(/\/boards\?page=2$/);
    await expect(cards).toHaveCount(1);
    await expect(alice.locator('#boards-range')).toHaveText('13–13 of 13 boards');
    await expect(alice.locator('#boards-next')).toBeDisabled();
    await expect(alice.locator('#boards-pages [aria-current="page"]')).toHaveText('2');
    for (const p of ['0', '-3', 'abc']) {
      await alice.goto(`/boards?page=${p}`);
      await expect(cards).toHaveCount(12);
      await expect(alice.locator('#boards-pages [aria-current="page"]')).toHaveText('1');
    }
    // The API: an empty page past the end, the limit capped, a bad filter refused.
    expect(await (await call(alice.request, base, 'GET', '/api/boards?page=5')).json())
      .toMatchObject({ boards: [], total: 13, page: 5, limit: 12 });
    const big = await (await call(alice.request, base, 'GET', '/api/boards?limit=1000')).json();
    expect(big).toMatchObject({ total: 13, limit: 100 });
    expect(big.boards).toHaveLength(13);
    const bad = await call(alice.request, base, 'GET', '/api/boards?filter=mine');
    expect(bad.status()).toBe(400);
    expect(await bad.json()).toEqual({ error: 'invalid_filter' });

    // Filters.
    await alice.goto('/boards');
    await expect(cards).toHaveCount(12);
    await alice.locator('#boards-filter [data-filter="owned"]').click();
    await expect(alice).toHaveURL(/\/boards\?filter=owned$/);
    await expect(alice.locator('#boards-filter [data-filter="owned"]')).toHaveAttribute('aria-checked', 'true');
    await expect(cards).toHaveCount(11);
    await expect(alice.locator('#boards-grid > li[data-role="owner"]')).toHaveCount(11);
    await expect(alice.locator('#boards-pager')).toBeHidden();
    await alice.locator('#boards-filter [data-filter="shared"]').click();
    await expect(alice).toHaveURL(/\/boards\?filter=shared$/);
    await expect(cards).toHaveCount(2);
    await expect(alice.locator('#boards-grid > li[data-role="member"]')).toHaveCount(2);
    expect((await cards.evaluateAll((els) => els.map((e) => (e as HTMLElement).dataset.boardId))).sort()).toEqual(shared);

    // A member's card menu has no owner actions.
    await alice.locator(`#boards-grid > li[data-board-id="${shared[1]}"] button[aria-haspopup="menu"]`).click();
    const menu = alice.locator('#board-menu');
    await expect(menu.locator('[role=menuitem]:visible')).toHaveText(['Open in new tab', 'Copy link']);
    await expect(menu.locator('[data-member-only]')).toBeVisible();
    await alice.keyboard.press('Escape');
    await expect(menu).toBeHidden();

    // Search: case-insensitive, over titles and ids, combined with the filter.
    await alice.locator('#boards-search').fill('ZEBRA');
    await expect(alice).toHaveURL(/\/boards\?filter=shared&q=ZEBRA$/);
    await expect(cards).toHaveCount(1);
    await expect(alice.locator(`#boards-grid > li[data-board-id="${shared[0]}"]`)).toContainText('Zebra plan');
    await alice.locator('#boards-filter [data-filter="all"]').click();
    await expect(cards).toHaveCount(2);
    await alice.locator('#boards-search').fill(`${stem}-o1`);
    await expect(cards).toHaveCount(2); // -o1 and -o10
    await alice.locator('#boards-search').fill('no board is called this');
    await expect(alice.locator('body')).toHaveAttribute('data-status', 'empty');
    await expect(alice.locator('#boards-empty-h')).toHaveText('No boards found');
    await expect(alice.locator('#boards-empty-new')).toBeHidden();
    await alice.locator('#boards-empty-clear').click();
    await expect(alice).toHaveURL(/\/boards$/);
    await expect(alice.locator('#boards-search')).toHaveValue('');
    await expect(cards).toHaveCount(12);
    await expect(alice.locator('#boards-pager')).toBeVisible();

    // Exactly 12: no pager.
    expect((await call(alice.request, base, 'DELETE', `/api/boards/${owned[0]}`)).status()).toBe(204);
    await alice.reload();
    await expect(cards).toHaveCount(12);
    await expect(alice.locator('#boards-pager')).toBeHidden();
  });

  test('rename and delete from the card menu; the deleted board is gone', async ({ alice, bob, board }, info) => {
    test.setTimeout(90_000);
    const base = mainBase(info);
    const card = alice.locator(`#boards-grid > li[data-board-id="${board}"]`);
    const more = card.locator('button[aria-haspopup="menu"]');
    const menu = alice.locator('#board-menu');
    expect((await devSignIn(alice.request, base, userName(info, 'Owner'))).status()).toBe(204);
    await claimBoard(alice, base, board);

    // Bob, a member, is on the board and draws.
    expect((await devSignIn(bob.request, base, userName(info, 'Member'))).status()).toBe(204);
    const inv = await createInvite(alice.request, base, board);
    expect((await acceptInvite(bob.request, base, inv.url)).status()).toBe(200);
    await openBoard(bob, board);
    await drawRect(bob, 400, 300, 560, 400);
    await expectExport(alice.request, board, (els) => live(els).length === 1, 'Bob’s rect saved');

    // Rename, then clear the title back to "Untitled board".
    await alice.goto('/boards');
    await expect(card).toBeVisible();
    await more.click();
    await menu.locator('[data-board-action="rename"]').click();
    await alice.locator('#rename-input').fill('  Launch plan  ');
    await alice.locator('#rename-form button[type=submit]').click();
    await expect(alice.locator('#rename-dialog')).toBeHidden();
    await expect(card).toContainText('Launch plan');
    expect((await (await call(alice.request, base, 'GET', `/api/boards/${board}`)).json()).title).toBe('Launch plan');
    await alice.reload();
    await expect(card).toContainText('Launch plan');
    await more.click();
    await menu.locator('[data-board-action="rename"]').click();
    await expect(alice.locator('#rename-input')).toHaveValue('Launch plan');
    await alice.locator('#rename-input').fill('');
    await alice.locator('#rename-form button[type=submit]').click();
    await expect(card).toContainText('Untitled board');
    expect((await (await call(alice.request, base, 'GET', `/api/boards/${board}`)).json()).title).toBeNull();

    // Delete: cancel first, then confirm.
    await more.click();
    await menu.locator('[data-board-action="delete"]').click();
    await expect(alice.locator('#delete-dialog')).toBeVisible();
    await alice.keyboard.press('Escape');
    await expect(alice.locator('#delete-dialog')).toBeHidden();
    await expect(card).toBeVisible();
    await more.click();
    await menu.locator('[data-board-action="delete"]').click();
    await alice.locator('#delete-confirm').click();
    await expect(card).toHaveCount(0);
    await expect(alice.locator('body')).toHaveAttribute('data-status', 'empty');

    // Gone: Bob was put out, it's in nobody's list, its thumbnail 404s, and the id is a
    // new, empty, unowned board.
    await expect(bob.locator('#access-gate')).toBeVisible();
    await expect(bob.locator('body')).toHaveAttribute('data-gate', 'forbidden');
    for (const p of [alice, bob]) {
      const list = await (await call(p.request, base, 'GET', '/api/boards')).json();
      expect(list.boards.map((b: { id: string }) => b.id)).not.toContain(board);
    }
    expect((await call(alice.request, base, 'GET', `/api/boards/${board}/thumbnail`)).status()).toBe(404);
    expect(await (await call(alice.request, base, 'GET', `/api/boards/${board}`)).json())
      .toMatchObject({ owned: false, role: 'none', title: null });
    expect(live(await exportBoard(alice.request, board))).toEqual([]);
    expect((await call(alice.request, base, 'DELETE', `/api/boards/${board}`)).status()).toBe(403);
    expect((await call(alice.request, base, 'GET', `/api/boards/${board}/invites`)).status()).toBe(403);
  });
});
