// Board access end to end: the access gate (`#access-gate`, `body[data-gate]`) for a
// refused join (4401 sign in, 4403 forbidden), live revocation of a connected member or
// viewer, and the XTT_ALLOW_UNOWNED_BOARDS=0 / XTT_ALLOW_SIGNUP=0 settings on a second
// server. State is checked through the JSON API and raw joins, not pixels.
import {
  accountsTest as test, expect, openBoard, drawRect, expectExport, live, boardId,
  mainBase, userName, call, devSignIn, requireDevLogin, joinWs, claimBoard, createInvite, acceptInvite
} from './fixtures';
import type { Page } from '@playwright/test';

async function expectGate(page: Page, gate: 'sign-in' | 'forbidden', path: string) {
  await expect(page.locator('#access-gate')).toBeVisible();
  await expect(page.locator('body')).toHaveAttribute('data-gate', gate);
  await expect(page.locator('#access-gate-title')).not.toBeEmpty();
  const signin = page.locator('#access-gate-signin');
  if (gate === 'sign-in') await expect(signin).toHaveAttribute('href', `/login?next=${path}`);
  else await expect(signin).toBeHidden();
}

test.describe('access gate', () => {
  test.beforeEach(async ({ request }) => { await requireDevLogin(request); });

  test('signed out gets the sign-in gate (4401), a non-member the forbidden gate (4403)', async ({ alice, bob, board }, info) => {
    const base = mainBase(info);
    expect((await devSignIn(alice.request, base, userName(info, 'Owner'))).status()).toBe(204);
    await claimBoard(alice, base, board);

    // Signed out: a raw join closes 4401, the API answers 401, the page shows the gate.
    expect(await joinWs(bob, base, board)).toBe(4401);
    expect((await call(bob.request, base, 'GET', `/api/boards/${board}`)).status()).toBe(401);
    expect((await call(bob.request, base, 'GET', `/api/boards/${board}/export`)).status()).toBe(401);
    await bob.goto(`/b/${board}`);
    await expectGate(bob, 'sign-in', `/b/${board}`);
    await expect(bob.locator('#account')).toHaveAttribute('data-state', 'signed-out');

    // "Sign in" goes through /login and back to the board, where Bob is now forbidden.
    await bob.locator('#access-gate-signin').click();
    await bob.waitForURL((u) => u.pathname === '/login');
    await bob.locator('#login-dev-name').fill(userName(info, 'Stranger'));
    await bob.locator('#login-dev button[type=submit]').click();
    await bob.waitForURL((u) => u.pathname === `/b/${board}`);
    await expectGate(bob, 'forbidden', `/b/${board}`);
    await expect(bob.locator('#account')).toHaveAttribute('data-state', 'signed-in');
    expect((await call(bob.request, base, 'GET', `/api/boards/${board}`)).status()).toBe(403);
    expect(await joinWs(await bob.context().newPage(), base, board)).toBe(4403);

    // The owner is let in.
    await openBoard(alice, board);
    await expect(alice.locator('#access-gate')).toBeHidden();
    await expect(alice.locator('body')).not.toHaveAttribute('data-gate', /.*/);
  });

  test('removing a connected member closes their socket with 4403', async ({ alice, bob, board }, info) => {
    const base = mainBase(info);
    const bobName = userName(info, 'Member');
    expect((await devSignIn(alice.request, base, userName(info, 'Owner'))).status()).toBe(204);
    await claimBoard(alice, base, board);
    const invite = await createInvite(alice.request, base, board);
    expect((await devSignIn(bob.request, base, bobName)).status()).toBe(204);
    const accepted = await acceptInvite(bob.request, base, invite.url);
    expect(await accepted.json()).toEqual({ board_id: board });

    await openBoard(bob, board);
    await expect(bob.locator('#access-gate')).toBeHidden();

    const members = await (await call(alice.request, base, 'GET', `/api/boards/${board}/members`)).json();
    const bobId = members.members.find((m: { display_name: string }) => m.display_name === bobName)?.id;
    expect(bobId, 'Bob is a member').toBeDefined();
    expect((await call(alice.request, base, 'DELETE', `/api/boards/${board}/members/${bobId}`)).status()).toBe(204);

    // Terminal: the gate stays up and the client doesn't reconnect.
    await expectGate(bob, 'forbidden', `/b/${board}`);
    await expect(bob.locator('#conn-status')).not.toHaveAttribute('data-state', 'online');
    expect(await joinWs(await bob.context().newPage(), base, board)).toBe(4403);
    const mine = await (await call(bob.request, base, 'GET', '/api/boards')).json();
    expect(mine.boards.map((b: { id: string }) => b.id)).not.toContain(board);
  });

  test('making a public board private closes an anonymous viewer with 4401', async ({ alice, bob, board }, info) => {
    const base = mainBase(info);
    expect((await devSignIn(alice.request, base, userName(info, 'Owner'))).status()).toBe(204);
    await claimBoard(alice, base, board);
    expect((await call(alice.request, base, 'PATCH', `/api/boards/${board}`, { visibility: 'public' })).status()).toBe(200);

    await openBoard(bob, board);
    await expect(bob.locator('#access-gate')).toBeHidden();
    expect((await call(alice.request, base, 'PATCH', `/api/boards/${board}`, { visibility: 'private' })).status()).toBe(200);
    await expectGate(bob, 'sign-in', `/b/${board}`);
  });
});

test.describe('XTT_ALLOW_UNOWNED_BOARDS=0', () => {
  test('anonymous visitors are refused; a signed-in user\'s new board is private', async ({ xttServer, newContext }, info) => {
    const srv = await xttServer({ XTT_ALLOW_UNOWNED_BOARDS: '0' });
    const board = boardId(info);
    const anon = await (await newContext(srv.url)).newPage();
    const cfg = await (await anon.request.get('/api/auth/config')).json();
    expect(cfg.enabled_providers).toContain('dev');

    // Anonymous: even a brand-new id is refused.
    expect(await joinWs(anon, srv.url, board)).toBe(4401);
    expect((await call(anon.request, srv.url, 'GET', `/api/boards/${board}`)).status()).toBe(401);
    await anon.goto(`/b/${board}`);
    await expectGate(anon, 'sign-in', `/b/${board}`);

    // Signed in: opening it claims it, private.
    const owner = await (await newContext(srv.url, 'Owner')).newPage();
    expect((await devSignIn(owner.request, srv.url, userName(info, 'Owner'))).status()).toBe(204);
    await openBoard(owner, board);
    await expect(owner.locator('#access-gate')).toBeHidden();
    expect(await (await call(owner.request, srv.url, 'GET', `/api/boards/${board}`)).json())
      .toMatchObject({ owned: true, role: 'owner', visibility: 'private' });

    // Another signed-in user is forbidden; anonymous still has to sign in.
    const other = await (await newContext(srv.url, 'Other')).newPage();
    expect((await devSignIn(other.request, srv.url, userName(info, 'Other'))).status()).toBe(204);
    expect(await joinWs(other, srv.url, board)).toBe(4403);
    expect(await joinWs(anon, srv.url, board)).toBe(4401);
  });

  test('an unowned board with data is refused to everyone once they are off', async ({ xttServer, newContext }, info) => {
    test.setTimeout(90_000);
    const board = boardId(info);
    // Made anonymously while unowned boards were allowed.
    const before = await xttServer({}, { fresh: true });
    const ctx = await newContext(before.url);
    const anon = await ctx.newPage();
    await openBoard(anon, board);
    await drawRect(anon, 400, 300, 560, 400);
    await expectExport(anon.request, board, (els) => live(els).length === 1, 'rect saved');
    await anon.close();
    await before.stop();

    const srv = await xttServer({ XTT_ALLOW_UNOWNED_BOARDS: '0' }, { db: before.db });
    const visitor = await (await newContext(srv.url)).newPage();
    expect(await joinWs(visitor, srv.url, board)).toBe(4401);
    expect((await call(visitor.request, srv.url, 'GET', `/api/boards/${board}/export`)).status()).toBe(401);
    await visitor.goto(`/b/${board}`);
    await expectGate(visitor, 'sign-in', `/b/${board}`);

    const user = await (await newContext(srv.url, 'User')).newPage();
    expect((await devSignIn(user.request, srv.url, userName(info, 'User'))).status()).toBe(204);
    expect((await call(user.request, srv.url, 'GET', `/api/boards/${board}/export`)).status()).toBe(403);
    await user.goto(`/b/${board}`);
    await expectGate(user, 'forbidden', `/b/${board}`);
    // Not claimed by trying.
    expect((await (await call(user.request, srv.url, 'GET', '/api/boards')).json()).total).toBe(0);
  });
});

test.describe('XTT_ALLOW_SIGNUP=0', () => {
  test('an unknown name is refused with signup_disabled; an existing user still signs in', async ({ xttServer, newContext }, info) => {
    const existing = userName(info, 'Existing');
    const open = await xttServer({}, { fresh: true });
    const first = await newContext(open.url);
    expect((await devSignIn(first.request, open.url, existing)).status()).toBe(204);
    await open.stop();

    const srv = await xttServer({ XTT_ALLOW_SIGNUP: '0' }, { db: open.db });
    const page = await (await newContext(srv.url)).newPage();
    const cfg = await (await page.request.get('/api/auth/config')).json();
    expect(cfg).toMatchObject({ allow_signup: false, user: null });

    const r = await devSignIn(page.request, srv.url, userName(info, 'Newcomer'));
    expect(r.status()).toBe(403);
    expect(await r.json()).toEqual({ error: 'signup_disabled' });

    // The login page shows why, and stays put.
    await page.goto('/login?next=/boards');
    await page.locator('#login-dev-name').fill(userName(info, 'Newcomer'));
    await page.locator('#login-dev button[type=submit]').click();
    await expect(page.locator('#login-error')).toContainText('New accounts can’t be created right now');
    expect(new URL(page.url()).pathname).toBe('/login');
    expect((await (await page.request.get('/api/auth/config')).json()).user).toBeNull();

    await page.locator('#login-dev-name').fill(existing);
    await page.locator('#login-dev button[type=submit]').click();
    await page.waitForURL((u) => u.pathname === '/boards');
    expect((await (await page.request.get('/api/auth/config')).json()).user.display_name).toBe(existing);
  });
});
