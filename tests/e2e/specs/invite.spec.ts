// Invite links (/i/{token}) end to end, dev login on the shared server: viewing the page
// (a GET) never redeems, only "Join board" (POST) does; a link stays usable by others
// until revoked; a revoked or unknown token says so; joining again, or as the owner,
// changes nothing. Membership is checked through the API.
import {
  accountsTest as test, expect, mainBase, userName, call, devSignIn, requireDevLogin, claimBoard,
  createInvite, acceptInvite, waitForBoard
} from './fixtures';
import type { Page } from '@playwright/test';

type Members = { owner: { id: number }; members: Array<{ id: number; display_name: string }> };

async function members(owner: Page, base: string, board: string): Promise<string[]> {
  const r = await call(owner.request, base, 'GET', `/api/boards/${board}/members`);
  expect(r.status()).toBe(200);
  return ((await r.json()) as Members).members.map((m) => m.display_name);
}

async function expectInviteError(page: Page, title: string) {
  await expect(page.locator('#invite-title')).toHaveText(title);
  await expect(page.locator('#invite-join')).toBeHidden();
}

test.describe('invites', () => {
  test.beforeEach(async ({ request }) => { await requireDevLogin(request); });

  test('viewing an invite never redeems it; joining does, and the link keeps working', async ({ alice, bob, board, newContext }, info) => {
    const base = mainBase(info);
    const bobName = userName(info, 'Bob');
    expect((await devSignIn(alice.request, base, userName(info, 'Owner'))).status()).toBe(204);
    await claimBoard(alice, base, board);
    const invite = await createInvite(alice.request, base, board);
    expect(invite.url).toMatch(/^\/i\/[A-Za-z0-9_-]+$/);

    // Signed out: the page sends you to sign in and back.
    await bob.goto(invite.url);
    await bob.waitForURL((u) => u.pathname === '/login' && u.searchParams.get('next') === invite.url);

    // Signed in: GETs of the page (and of the accept endpoint) leave Bob outside.
    expect((await devSignIn(bob.request, base, bobName)).status()).toBe(204);
    const page = await bob.request.get(invite.url);
    expect(page.status()).toBe(200);
    const token = invite.url.slice('/i/'.length);
    expect((await bob.request.get(`/api/invites/${token}/accept`)).status()).toBe(405);
    await bob.goto(invite.url);
    await expect(bob.locator('#invite-join')).toBeVisible();
    await expect(bob.locator('#invite-msg')).toContainText(`Join as ${bobName}`);
    await bob.reload();
    await expect(bob.locator('#invite-join')).toBeVisible();
    expect(await members(alice, base, board)).toEqual([]);
    expect((await call(bob.request, base, 'GET', `/api/boards/${board}`)).status()).toBe(403);

    // Join board: a member, on the board.
    await bob.locator('#invite-join').click();
    await bob.waitForURL((u) => u.pathname === `/b/${board}`);
    await waitForBoard(bob);
    await expect(bob.locator('#access-gate')).toBeHidden();
    expect(await members(alice, base, board)).toEqual([bobName]);
    expect(await (await call(bob.request, base, 'GET', `/api/boards/${board}`)).json())
      .toMatchObject({ owned: true, role: 'member' });

    // The same link still works for someone else (it's multi-use until revoked or expired).
    const carolName = userName(info, 'Carol');
    const carol = await (await newContext(undefined, 'Carol')).newPage();
    expect((await devSignIn(carol.request, base, carolName)).status()).toBe(204);
    const r = await acceptInvite(carol.request, base, invite.url);
    expect(await r.json()).toEqual({ board_id: board });
    expect(await members(alice, base, board)).toEqual([bobName, carolName]);
  });

  test('a revoked or unknown token is refused', async ({ alice, bob, board }, info) => {
    const base = mainBase(info);
    expect((await devSignIn(alice.request, base, userName(info, 'Owner'))).status()).toBe(204);
    await claimBoard(alice, base, board);
    const invite = await createInvite(alice.request, base, board);
    const listed = await (await call(alice.request, base, 'GET', `/api/boards/${board}/invites`)).json();
    expect(listed.invites.map((i: { id: string }) => i.id)).toEqual([invite.id]);
    expect((await call(alice.request, base, 'DELETE', `/api/boards/${board}/invites/${invite.id}`)).status()).toBe(204);
    expect((await (await call(alice.request, base, 'GET', `/api/boards/${board}/invites`)).json()).invites).toEqual([]);
    // Revoking twice: no such live invite.
    expect((await call(alice.request, base, 'DELETE', `/api/boards/${board}/invites/${invite.id}`)).status()).toBe(404);

    expect((await devSignIn(bob.request, base, userName(info, 'Bob'))).status()).toBe(204);
    const r = await acceptInvite(bob.request, base, invite.url);
    expect(r.status()).toBe(410);
    expect(await r.json()).toEqual({ error: 'invite_revoked' });
    await bob.goto(invite.url);
    await bob.locator('#invite-join').click();
    await expectInviteError(bob, 'This invite link was revoked');
    expect(await members(alice, base, board)).toEqual([]);

    // A well-formed token nobody issued, and a malformed one.
    const unknown = '/i/' + 'A'.repeat(43);
    const u = await acceptInvite(bob.request, base, unknown);
    expect(u.status()).toBe(404);
    expect(await u.json()).toEqual({ error: 'invite_not_found' });
    await bob.goto(unknown);
    await bob.locator('#invite-join').click();
    await expectInviteError(bob, 'This invite link isn’t valid');
    await bob.goto('/i/not*valid');
    await expectInviteError(bob, 'This invite link isn’t valid');
  });

  test('joining again, or as the owner, changes nothing', async ({ alice, bob, board }, info) => {
    const base = mainBase(info);
    const bobName = userName(info, 'Bob');
    expect((await devSignIn(alice.request, base, userName(info, 'Owner'))).status()).toBe(204);
    await claimBoard(alice, base, board);
    const invite = await createInvite(alice.request, base, board);
    expect((await devSignIn(bob.request, base, bobName)).status()).toBe(204);
    expect(await (await acceptInvite(bob.request, base, invite.url)).json()).toEqual({ board_id: board });
    const before = await (await call(alice.request, base, 'GET', `/api/boards/${board}/members`)).json();

    // Bob again, through the page: straight to the board, still one membership.
    await bob.goto(invite.url);
    await bob.locator('#invite-join').click();
    await bob.waitForURL((u) => u.pathname === `/b/${board}`);
    const after = await (await call(alice.request, base, 'GET', `/api/boards/${board}/members`)).json();
    expect(after).toEqual(before);

    // The owner redeeming her own link isn't added as a member.
    expect(await (await acceptInvite(alice.request, base, invite.url)).json()).toEqual({ board_id: board });
    expect(await members(alice, base, board)).toEqual([bobName]);
    expect(await (await call(alice.request, base, 'GET', `/api/boards/${board}`)).json()).toMatchObject({ role: 'owner' });
    const mine = await (await call(bob.request, base, 'GET', '/api/boards?filter=shared')).json();
    expect(mine.boards.filter((b: { id: string }) => b.id === board)).toHaveLength(1);
  });
});
