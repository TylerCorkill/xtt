// Accounts end to end, signing in with dev login (the spawned server sets XTT_DEV_LOGIN=1):
// a private board, the access gate, an invite, live drawing with a member, removing the
// member, and making the board public.
import { test, expect, openBoard, waitForBoard, drawRect, expectExport, live, inkPixels, prepContext, skipOrFail, type Page } from './fixtures';

/** Sign in through /login's dev form and land on `next`. */
async function signIn(page: Page, name: string, next: string) {
  await page.goto(`/login?next=${encodeURIComponent(next)}`);
  await expect(page.locator('#login-providers')).toBeVisible();
  await page.locator('#login-dev-name').fill(name);
  await page.locator('#login-dev button[type=submit]').click();
  await page.waitForURL((u) => u.pathname === next);
}

async function openShare(page: Page) {
  await page.locator('button[data-action="share"]').click();
  await expect(page.locator('#share-dialog')).toBeVisible();
  await expect(page.locator('#share-owner')).toBeVisible();
}

async function closeShare(page: Page) {
  await page.keyboard.press('Escape');
  await expect(page.locator('#share-dialog')).toBeHidden();
}

test.describe('accounts', () => {
  test.beforeEach(async ({ request }) => {
    const cfg = await (await request.get('/api/auth/config')).json();
    skipOrFail(!cfg.enabled_providers.includes('dev'), 'server was started without XTT_DEV_LOGIN=1');
  });

  test('private board: gate, invite, live collaboration, removal, going public', async ({ alice, bob, board, browser }, info) => {
    test.setTimeout(120_000);

    // 1. Alice signs in and opens a new board: she claims it, and it's private.
    await signIn(alice, 'Alice', `/b/${board}`);
    await openBoard(alice, board);
    await expect(alice.locator('#account')).toHaveAttribute('data-state', 'signed-in');
    await expect(alice.locator('#account-initials')).toHaveText('AL');
    const info1 = await (await alice.request.get(`/api/boards/${board}`)).json();
    expect(info1).toMatchObject({ owned: true, role: 'owner', visibility: 'private' });
    await openShare(alice);
    await expect(alice.locator('#share-owner [data-visibility="private"]')).toHaveAttribute('aria-checked', 'true');

    // 2. Bob, signed out, is stopped at the access gate.
    await bob.goto(`/b/${board}`);
    await expect(bob.locator('#access-gate')).toBeVisible();
    await expect(bob.locator('body')).toHaveAttribute('data-gate', 'sign-in');
    await expect(bob.locator('#account')).toHaveAttribute('data-state', 'signed-out');
    await expect(bob.locator('#access-gate-signin')).toHaveAttribute('href', `/login?next=/b/${board}`);

    // 3. Alice makes an invite link; Bob follows it, signs in, joins, and they draw together.
    await alice.locator('#share-invite-create').click();
    const url = alice.locator('#share-invite-url');
    await expect(url).toHaveValue(/\/i\/[A-Za-z0-9_-]+$/);
    const invite = new URL(await url.inputValue()).pathname;
    await expect(alice.locator('#share-invites li')).toHaveCount(1);
    await closeShare(alice);

    await bob.goto(invite);
    await bob.waitForURL((u) => u.pathname === '/login' && u.searchParams.get('next') === invite);
    await bob.locator('#login-dev-name').fill('Bob');
    await bob.locator('#login-dev button[type=submit]').click();
    await bob.waitForURL((u) => u.pathname === invite);
    await bob.locator('#invite-join').click();
    await bob.waitForURL((u) => u.pathname === `/b/${board}`);
    await waitForBoard(bob);
    await expect(bob.locator('#access-gate')).toBeHidden();
    await expect(bob.locator('#account')).toHaveAttribute('data-state', 'signed-in');

    const before = await inkPixels(bob, 380, 280, 200, 140);
    await drawRect(alice, 400, 300, 560, 400);
    await expect.poll(() => inkPixels(bob, 380, 280, 200, 140), { message: 'Alice’s rectangle visible to Bob' })
      .toBeGreaterThan(before + 50);
    await drawRect(bob, 700, 300, 800, 400);
    await expectExport(alice.request, board, (els) => live(els).length === 2, 'both rectangles saved');

    // The member shows up in the owner's share dialog, and the board in Bob's list (dev
    // users are shared by the projects running in parallel, so he may have others).
    const bobsBoards = await (await bob.request.get('/api/boards')).json();
    expect(bobsBoards.boards).toContainEqual(expect.objectContaining({ id: board, role: 'member' }));
    await openShare(alice);
    const remove = alice.locator('#share-members button[aria-label="Remove Bob"]');
    await expect(remove).toBeVisible();

    // 4. Alice removes Bob: his socket is closed, and he sees the gate again.
    await remove.click();
    await expect(remove).toHaveCount(0);
    await expect(bob.locator('#access-gate')).toBeVisible();
    await expect(bob.locator('body')).toHaveAttribute('data-gate', 'forbidden');
    await expect(bob.locator('#access-gate-signin')).toBeHidden();

    // 5. Alice makes the board public: an anonymous visitor can open it.
    await alice.locator('#share-owner [data-visibility="public"]').click();
    await expect(alice.locator('#share-owner [data-visibility="public"]')).toHaveAttribute('aria-checked', 'true');
    await expect.poll(async () => (await (await alice.request.get(`/api/boards/${board}`)).json()).visibility)
      .toBe('public');
    await closeShare(alice);

    const anonCtx = await browser.newContext({ viewport: { width: 1280, height: 800 } });
    try {
      await prepContext(anonCtx, 'Carol', info);
      const carol = await anonCtx.newPage();
      await openBoard(carol, board);
      await expect(carol.locator('#access-gate')).toBeHidden();
      await expect(carol.locator('#account')).toHaveAttribute('data-state', 'signed-out');
      await expect.poll(() => inkPixels(carol, 380, 280, 200, 140), { message: 'board content visible anonymously' })
        .toBeGreaterThan(50);
    } finally {
      await anonCtx.close();
    }
  });

  test('account chip menu and account page', async ({ alice, board }) => {
    await signIn(alice, 'Alice Liddell', `/b/${board}`);
    await openBoard(alice, board);

    // The chip opens a menu with Boards, Account and Sign out.
    await alice.locator('#account-btn').click();
    const menu = alice.locator('#account-menu');
    await expect(menu).toBeVisible();
    await expect(alice.locator('#account-name')).toHaveText('Alice Liddell');
    await expect(menu.locator('[role=menuitem]')).toHaveText(['Boards', 'Account', 'Sign out']);
    await alice.keyboard.press('Escape');
    await expect(menu).toBeHidden();

    // Boards lists the board she just claimed; the account page previews it too.
    await alice.locator('#account-btn').click();
    await menu.locator('[data-account-item="boards"]').click();
    await alice.waitForURL((u) => u.pathname === '/boards');
    await expect(alice.locator(`#boards-grid [data-board-id="${board}"]`)).toHaveAttribute('data-role', 'owner');
    await alice.locator('.site-nav a[href="/account"]').click();
    await alice.waitForURL((u) => u.pathname === '/account');
    const row = alice.locator(`#account-boards [data-board-id="${board}"]`);
    await expect(row).toBeVisible();
    await expect(row).toHaveAttribute('data-role', 'owner');
    await expect(alice.locator('#account-providers [data-provider="dev"]')).toContainText('Linked');
    await expect(alice.locator('#totp-off')).toBeVisible();

    // TOTP setup shows a QR code and the key, and refuses a wrong code.
    await alice.locator('#totp-setup').click();
    await expect(alice.locator('#totp-qr svg')).toBeVisible();
    await expect(alice.locator('#totp-secret')).not.toBeEmpty();
    await alice.locator('#totp-enable-code').fill('000000');
    await alice.locator('#totp-enable-form button[type=submit]').click();
    await expect(alice.locator('#totp-error')).toBeVisible();
    await alice.locator('#totp-enroll-cancel').click();
    await expect(alice.locator('#totp-off')).toBeVisible();

    // Sign out from the header's chip: back to /login, and the board chip says "Sign in".
    await alice.locator('#account-btn').click();
    await alice.locator('#account-menu [data-account-item="sign-out"]').click();
    await alice.waitForURL((u) => u.pathname === '/login');
    await alice.goto(`/b/${board}`);
    await expect(alice.locator('#account')).toHaveAttribute('data-state', 'signed-out');
    await expect(alice.locator('#access-gate')).toBeVisible();
  });
});
