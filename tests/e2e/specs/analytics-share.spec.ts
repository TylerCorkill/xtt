// What the sharing controls send to Umami (dev login, as accounts.spec.ts).
import { test, expect, openBoard, waitForBoard, type Page } from './fixtures';
import { STATS, stubUmami, type UmamiStub } from './umami-stub';

/** Sign in through /login's dev form and land on `next`. */
async function signIn(page: Page, name: string, next: string) {
  await page.goto(`/login?next=${encodeURIComponent(next)}`);
  await page.locator('#login-dev-name').fill(name);
  await page.locator('#login-dev button[type=submit]').click();
  await page.waitForURL((u) => u.pathname === next);
}

/** A display name of this test's own, so its user has only this test's board. */
const person = (who: string, board: string) => `${who} ${board.slice(-8)}`;

/** Sign in on a new private board that has a title to look for in the messages. */
async function ownBoard(page: Page, board: string) {
  await signIn(page, person('Owner', board), `/b/${board}`);
  await openBoard(page, board);
  const status = await page.evaluate(async ([id, title]) => (await fetch(`/api/boards/${id}`, {
    method: 'PATCH', headers: { 'content-type': 'application/json' }, body: JSON.stringify({ title }),
  })).status, [board, `Secret plan ${board}`]);
  expect(status).toBe(200);
}

const sent = (umami: UmamiStub, name: string) => () => umami.events(name).map((e) => e.data);

/** Time for a message that shouldn't be sent to show up; call after a positive signal. */
const settle = (page: Page) => page.waitForTimeout(500);

async function openBoardShare(page: Page) {
  await page.locator('button[data-action="share"]').click();
  await expect(page.locator('#share-owner')).toBeVisible();
}

async function closeDialog(page: Page, id: string) {
  await page.keyboard.press('Escape');
  await expect(page.locator(id)).toBeHidden();
}

async function boardsMenu(page: Page, board: string, action: 'copy-link' | 'share') {
  await page.locator(`#boards-grid [data-board-id="${board}"] .board-more`).click();
  await page.locator(`#board-menu [data-board-action="${action}"]`).click();
}

async function createInvite(page: Page): Promise<string> {
  await page.locator('#share-invite-create').click();
  const url = page.locator('#share-invite-url');
  await expect(url).toHaveValue(/\/i\/[A-Za-z0-9_-]+$/);
  return new URL(await url.inputValue()).pathname;
}

/** No message, address and referrer included, names any of `secrets`. */
function expectClean(umami: UmamiStub, ...secrets: string[]) {
  const all = JSON.stringify(umami.messages);
  for (const secret of secrets) expect(all).not.toContain(secret);
}

test.describe('sharing analytics', () => {
  test.beforeEach(async ({ request }) => {
    const cfg = await (await request.get('/api/auth/config')).json();
    test.skip(!cfg.enabled_providers.includes('dev'), 'server was started without XTT_DEV_LOGIN=1');
  });

  test('each way into a share dialog counts one open', async ({ aliceCtx, board }) => {
    const umami = await stubUmami(aliceCtx);
    const page = await aliceCtx.newPage();
    const opens = sent(umami, 'share-open');
    await ownBoard(page, board);

    await openBoardShare(page);
    await expect.poll(opens).toEqual([{ from: 'board' }]);
    // A call that finds it open already sends nothing.
    await page.evaluate(() => (window as any).xtt.openDialog('share-dialog'));
    await settle(page);
    expect(opens()).toEqual([{ from: 'board' }]);

    await page.goto('/boards');
    await boardsMenu(page, board, 'share');
    await expect.poll(opens).toEqual([{ from: 'board' }, { from: 'boards' }]);
    await settle(page);
    expect(opens()).toHaveLength(2);

    // The "manage" link goes on to the board's own dialog, which counts again.
    await page.locator('#share-manage').click();
    await page.waitForURL((u) => u.pathname === `/b/${board}`);
    await expect(page.locator('#share-owner')).toBeVisible();
    await expect.poll(opens).toEqual([{ from: 'board' }, { from: 'boards' }, { from: 'board' }]);
    await settle(page);
    expect(opens()).toHaveLength(3);

    // And a direct visit to #share.
    await page.goto('/login');
    await page.goto(`/b/${board}#share`);
    await expect(page.locator('#share-owner')).toBeVisible();
    await expect.poll(opens).toHaveLength(4);
    await settle(page);
    expect(opens().slice(3)).toEqual([{ from: 'board' }]);

    expectClean(umami, board, 'Secret plan', person('Owner', board));
  });

  test('a #share dialog that opens before the tracker loads is still counted', async ({ aliceCtx, board }) => {
    const umami = await stubUmami(aliceCtx);
    const page = await aliceCtx.newPage();
    await ownBoard(page, board);
    await page.goto('/login');

    let release!: () => void;
    const held = new Promise<void>((resolve) => { release = resolve; });
    await page.route(STATS, async (route) => {
      await held;
      await route.fallback();
    });
    await page.goto(`/b/${board}#share`, { waitUntil: 'domcontentloaded' });
    await expect(page.locator('#share-dialog')).toBeVisible();
    expect(umami.events('share-open')).toEqual([]);
    release();
    await expect.poll(sent(umami, 'share-open')).toEqual([{ from: 'board' }]);
    await waitForBoard(page);
    await settle(page);
    expect(umami.events('share-open')).toHaveLength(1);
  });

  for (const works of [true, false]) {
    test(works ? 'each copy control counts one copy' : 'a copy that fails is not counted', async ({ aliceCtx, board }) => {
      await aliceCtx.grantPermissions(['clipboard-read', 'clipboard-write']);
      if (!works) {
        await aliceCtx.addInitScript(() => {
          Clipboard.prototype.writeText = () => Promise.reject(new Error('refused'));
          Document.prototype.execCommand = () => false;
        });
      }
      const umami = await stubUmami(aliceCtx);
      const page = await aliceCtx.newPage();
      await ownBoard(page, board);
      const copies: Record<string, string>[] = [];

      /** Click a copy control, then check its toast and everything counted so far. */
      async function copy(click: () => Promise<void>, from: string, kind: string, failure = 'Press Ctrl+C to copy') {
        await click();
        const toast = page.locator('#toasts .toast', { hasText: works ? 'Link copied' : failure });
        await expect(toast).toBeVisible();
        if (works) copies.push({ from, kind });
        await expect.poll(sent(umami, 'link-copy')).toEqual(copies);
        await settle(page);
        expect(sent(umami, 'link-copy')()).toEqual(copies);
        await expect(page.locator('#toasts .toast')).toHaveCount(0);
      }

      await openBoardShare(page);
      await copy(() => page.locator('#share-dialog [data-action="copy-link"]').click(), 'board', 'board');
      const invite = await createInvite(page);
      await copy(() => page.locator('#share-invite-copy').click(), 'board', 'invite');

      await page.goto('/boards');
      await boardsMenu(page, board, 'share');
      await copy(() => page.locator('#share-copy').click(), 'boards', 'board');
      await closeDialog(page, '#boards-share-dialog');
      await copy(() => boardsMenu(page, board, 'copy-link'), 'boards', 'board', 'Couldn’t copy the link');

      expect(copies).toHaveLength(works ? 4 : 0);
      expectClean(umami, board, 'Secret plan', person('Owner', board), invite.slice('/i/'.length));
    });
  }
});
