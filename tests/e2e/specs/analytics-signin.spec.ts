// The sign-in events: what a tab records from the start of a sign-in to its end, the errors
// on the way, and two-factor being turned on or off.
import { createHmac } from 'node:crypto';
import { test, expect, boardId, skipOrFail, type BrowserContext, type Page } from './fixtures';
import { stubUmami, type UmamiStub } from './umami-stub';

const STORE = 'xtt:signin';

/** Dev users live as long as the server, so every test signs in as a new one. */
let users = 0;
const newName = () => `Zelda ${process.pid}-${Date.now()}-${users++}`;

/** The events named `name`, as their data. */
const sent = (umami: UmamiStub, name: string) => umami.events(name).map((m) => m.data);

/** Long enough for a message already on its way to be recorded. */
const settle = (page: Page) => page.waitForTimeout(500);

async function devForm(page: Page, name: string, next: string) {
  await page.goto(`/login?next=${encodeURIComponent(next)}`);
  await page.locator('#login-dev-name').fill(name);
  await page.locator('#login-dev button[type=submit]').click();
}

/** Sign in behind the page's back, with no `signin-start`. */
async function apiSignIn(context: BrowserContext, baseURL: string, name = newName()) {
  const res = await context.request.post('/auth/dev', { data: { name }, headers: { Origin: baseURL } });
  expect(res.ok()).toBe(true);
}

/** `/account` once it knows who is signed in and its page view is recorded. */
async function seeSignedIn(page: Page, umami: UmamiStub) {
  const views = umami.views().length;
  await page.goto('/account');
  await expect(page.locator('#account')).toHaveAttribute('data-state', 'signed-in');
  await expect.poll(() => umami.views().length).toBeGreaterThan(views);
  await settle(page);
}

const config = (over: object) => ({
  json: { enabled_providers: ['github', 'dev'], allow_signup: true, user: null, mfa_pending: false, ...over },
});

/** `/login` as a signed-out visitor of a server with GitHub sign-in, then click the button. */
async function startGithub(page: Page, umami: UmamiStub) {
  await page.route('**/api/auth/config', (route) => route.fulfill(config({})));
  await page.route('**/auth/github/start*', (route) => route.fulfill({ contentType: 'text/html', body: 'GitHub' }));
  await page.goto('/login');
  await expect.poll(() => umami.views().length).toBeGreaterThan(0);
  const before = umami.events('signin-start').length;
  await page.locator('#login-buttons [data-provider="github"]').click();
  await page.waitForURL((u) => u.pathname === '/auth/github/start');
  await expect.poll(() => umami.events('signin-start').length).toBe(before + 1);
  await page.unroute('**/api/auth/config');
}

/** The code for `secret` (base32, as `/account` shows it) `offset` 30-second steps from now. */
function totp(secret: string, offset = 0) {
  const bits = [...secret.replace(/\s/g, '')]
    .map((c) => 'ABCDEFGHIJKLMNOPQRSTUVWXYZ234567'.indexOf(c).toString(2).padStart(5, '0'))
    .join('');
  const key = Buffer.from(bits.match(/.{8}/g)!.map((b) => parseInt(b, 2)));
  const step = Buffer.alloc(8);
  step.writeBigUInt64BE(BigInt(Math.floor(Date.now() / 30_000) + offset));
  const mac = createHmac('sha1', key).update(step).digest();
  return String((mac.readUInt32BE(mac[mac.length - 1] & 15) & 0x7fffffff) % 1_000_000).padStart(6, '0');
}

/** Six digits the server will not take for `secret`. */
function wrongCode(secret: string) {
  const near = [-2, -1, 0, 1, 2].map((offset) => totp(secret, offset));
  return ['135790', '246801', '975310', '864209', '112233', '445566'].find((c) => !near.includes(c))!;
}

/** Turn two-factor on from `/account`, signed in. */
async function enableTotp(page: Page) {
  await page.goto('/account');
  await page.locator('#totp-setup').click();
  await expect(page.locator('#totp-secret')).not.toBeEmpty();
  const secret = (await page.locator('#totp-secret').textContent())!;
  await page.locator('#totp-enable-code').fill(totp(secret));
  await page.locator('#totp-enable-form button[type=submit]').click();
  await expect(page.locator('#totp-codes-list li').first()).toBeVisible();
  const recovery = await page.locator('#totp-codes-list li').allTextContents();
  await page.locator('#totp-codes-done').click();
  return { secret, recovery };
}

test.beforeEach(async ({ request }) => {
  const cfg = await (await request.get('/api/auth/config')).json();
  skipOrFail(!cfg.enabled_providers.includes('dev'), 'server was started without XTT_DEV_LOGIN=1');
});

test('a dev sign-in is one start and one done, wherever it comes back to', async ({ context, page }, info) => {
  const umami = await stubUmami(context);
  const board = boardId(info);
  const name = newName();
  const nexts = [`/b/${board}`, '/i/INVITETOKEN123', '/account'];

  for (const [i, next] of nexts.entries()) {
    await context.clearCookies();
    await devForm(page, name, next);
    await page.waitForURL((u) => u.pathname === next);
    await expect.poll(() => umami.events('signin-done').length, next).toBe(i + 1);
    await settle(page);
    expect(sent(umami, 'signin-start'), next).toEqual(Array(i + 1).fill({ provider: 'dev' }));
    expect(sent(umami, 'signin-done'), next).toEqual(Array(i + 1).fill({ provider: 'dev' }));
  }

  // A reload, and visits by someone already signed in, add nothing.
  const views = umami.views().length;
  await page.reload();
  await expect.poll(() => umami.views().length).toBeGreaterThan(views);
  await seeSignedIn(page, umami);
  await page.goto('/login');
  await expect(page.locator('#login-done')).toBeVisible();
  await settle(page);
  expect(sent(umami, 'signin-done')).toHaveLength(nexts.length);

  const all = JSON.stringify(umami.messages);
  for (const secret of [name, 'Zelda', board, 'INVITETOKEN123', 'next']) expect(all).not.toContain(secret);
});

test('with two-factor on, done waits for the code', async ({ context, page }) => {
  const umami = await stubUmami(context);
  const name = newName();
  await devForm(page, name, '/account');
  await expect.poll(() => umami.events('signin-done').length).toBe(1);
  const { recovery } = await enableTotp(page);

  await context.clearCookies();
  await devForm(page, name, '/account');
  await expect(page.locator('#login-2fa')).toBeVisible();
  await expect.poll(() => umami.events('signin-start').length).toBe(2);
  await settle(page);
  expect(sent(umami, 'signin-done')).toHaveLength(1);

  // A recovery code: the server refuses a time step twice.
  await page.locator('#login-2fa-code').fill(recovery[0]);
  await page.locator('#login-2fa-form button[type=submit]').click();
  await page.waitForURL((u) => u.pathname === '/account');
  await expect.poll(() => umami.events('signin-done').length).toBe(2);
  await settle(page);
  expect(sent(umami, 'signin-done')).toEqual([{ provider: 'dev' }, { provider: 'dev' }]);
  expect(JSON.stringify(umami.messages)).not.toContain('Zelda');
});

test('giving up at the two-factor step forgets the start', async ({ context, page, baseURL }) => {
  const umami = await stubUmami(context);
  const name = newName();
  await apiSignIn(context, baseURL!, name);
  await enableTotp(page);
  await context.clearCookies();
  await devForm(page, name, '/account');
  await page.locator('#login-2fa-cancel').click();
  await expect(page.locator('#login-providers')).toBeVisible();

  await apiSignIn(context, baseURL!);
  await seeSignedIn(page, umami);
  expect(sent(umami, 'signin-start')).toHaveLength(1);
  expect(sent(umami, 'signin-done')).toEqual([]);
});

test('a provider button is remembered for 20 minutes', async ({ context, page, baseURL }) => {
  const umami = await stubUmami(context);
  await startGithub(page, umami);
  expect(sent(umami, 'signin-start')).toEqual([{ provider: 'github' }]);
  await apiSignIn(context, baseURL!);
  await page.clock.setFixedTime(Date.now() + 19 * 60_000);
  await seeSignedIn(page, umami);
  expect(sent(umami, 'signin-done')).toEqual([{ provider: 'github' }]);

  await context.clearCookies();
  await startGithub(page, umami);
  await apiSignIn(context, baseURL!);
  await page.clock.setFixedTime(Date.now() + 41 * 60_000);
  await seeSignedIn(page, umami);
  expect(sent(umami, 'signin-done')).toHaveLength(1);
});

test('no done after a sign-in that ended in an error', async ({ context, page, baseURL }) => {
  const umami = await stubUmami(context);
  await startGithub(page, umami);
  await page.goto('/login#error=denied');
  await expect(page.locator('#login-error')).toHaveText('Sign-in was cancelled.');
  await expect.poll(() => sent(umami, 'signin-error')).toEqual([{ code: 'denied' }]);
  await apiSignIn(context, baseURL!);
  await seeSignedIn(page, umami);
  expect(sent(umami, 'signin-start')).toHaveLength(1);
  expect(sent(umami, 'signin-done')).toEqual([]);
});

test('an error code the app does not know is not sent', async ({ context, page }) => {
  const umami = await stubUmami(context);
  for (const hash of ['#error=made_up_code', '#error=constructor', '#error=', '#2fa']) {
    const views = umami.views().length;
    await page.goto('about:blank');
    await page.goto(`/login${hash}`);
    await expect(page.locator('#login-providers')).toBeVisible();
    if (hash === '#error=made_up_code' || hash === '#error=constructor') {
      await expect(page.locator('#login-error')).toHaveText('Something went wrong. Please try again.');
    }
    await expect.poll(() => umami.views().length).toBeGreaterThan(views);
    await settle(page);
    expect(sent(umami, 'signin-error'), hash).toEqual([]);
  }

  // A known one is sent even when the server can't say who is signed in.
  await page.route('**/api/auth/config', (route) => route.abort());
  await page.goto('about:blank');
  await page.goto('/login#error=bad_state');
  await expect.poll(() => sent(umami, 'signin-error')).toEqual([{ code: 'bad_state' }]);
});

test('a wrong two-factor code is counted, and the right one still finishes', async ({ context, page, baseURL }) => {
  const umami = await stubUmami(context);
  const name = newName();
  await apiSignIn(context, baseURL!, name);
  const { secret, recovery } = await enableTotp(page);
  await context.clearCookies();
  await devForm(page, name, '/account');
  const wrong = wrongCode(secret);
  await page.locator('#login-2fa-code').fill(wrong);
  await page.locator('#login-2fa-form button[type=submit]').click();
  await expect(page.locator('#login-2fa-error')).toBeVisible();
  await page.locator('#login-2fa-code').fill(recovery[0]);
  await page.locator('#login-2fa-form button[type=submit]').click();
  await page.waitForURL((u) => u.pathname === '/account');
  await expect.poll(() => umami.events('signin-done').length).toBe(1);
  await settle(page);
  expect(sent(umami, 'signin-error')).toEqual([{ code: 'invalid_code' }]);
  expect(sent(umami, 'signin-done')).toEqual([{ provider: 'dev' }]);
  const all = JSON.stringify(umami.messages);
  for (const hidden of [wrong, recovery[0], secret.replace(/\s/g, '')]) expect(all).not.toContain(hidden);
});

test('two-factor turned on and off is counted once each way', async ({ context, page, baseURL }) => {
  const umami = await stubUmami(context);
  await apiSignIn(context, baseURL!);
  await page.goto('/account');
  await page.locator('#totp-setup').click();
  await expect(page.locator('#totp-secret')).not.toBeEmpty();
  const secret = (await page.locator('#totp-secret').textContent())!;
  const wrong = wrongCode(secret);

  await page.locator('#totp-enable-code').fill(wrong);
  await page.locator('#totp-enable-form button[type=submit]').click();
  await expect(page.locator('#totp-error')).toBeVisible();
  await expect.poll(() => umami.views().length).toBeGreaterThan(0);
  await settle(page);
  expect(sent(umami, 'totp-change')).toEqual([]);

  const code = totp(secret);
  await page.locator('#totp-enable-code').fill(code);
  await page.locator('#totp-enable-form button[type=submit]').click();
  // Sent when the server accepts, before "Done" on the recovery codes.
  await expect.poll(() => sent(umami, 'totp-change')).toEqual([{ on: true }]);
  const recovery = await page.locator('#totp-codes-list li').allTextContents();
  await page.locator('#totp-codes-done').click();

  await page.locator('#totp-disable-code').fill(wrong);
  await page.locator('#totp-disable-form button[type=submit]').click();
  await expect(page.locator('#totp-error')).toBeVisible();
  await page.locator('#totp-disable-code').fill(recovery[0]);
  await page.locator('#totp-disable-form button[type=submit]').click();
  await expect(page.locator('#totp-off')).toBeVisible();
  await expect.poll(() => sent(umami, 'totp-change').length).toBe(2);
  await settle(page);
  expect(sent(umami, 'totp-change')).toEqual([{ on: true }, { on: false }]);
  const all = JSON.stringify(umami.messages);
  for (const hidden of [wrong, code, ...recovery, secret.replace(/\s/g, ''), secret]) expect(all).not.toContain(hidden);
});

test('a sign-in that fails forgets the start, and a passing fault keeps it', async ({ context, page }) => {
  const umami = await stubUmami(context);
  const stored = () => page.evaluate((key) => sessionStorage.getItem(key), STORE);
  const remember = () => page.evaluate(
    (key) => sessionStorage.setItem(key, JSON.stringify({ provider: 'github', at: Date.now() })), STORE);
  let cfg: object = {};
  let reply = { status: 403, json: { error: 'invalid_code' } };
  await page.route('**/api/auth/config', (route) => route.fulfill(config(cfg)));
  await page.route(/\/auth\/(dev|2fa)$/, (route) => route.fulfill(reply));
  const open = async (hash: string, shown: string) => {
    await page.goto('about:blank');
    await page.goto(`/login${hash}`);
    await expect(page.locator(shown)).toBeVisible();
  };
  const submit = async (form: string, field: string) => {
    await page.locator(field).fill('123456');
    const answered = page.waitForResponse(/\/auth\/(dev|2fa)$/);
    await page.locator(`${form} button[type=submit]`).click();
    await answered;
    await expect(page.locator(`${form} button[type=submit]`)).toBeEnabled();
  };

  // An error from the provider, even with someone signed in.
  await open('', '#login-providers');
  for (const [hash, user] of [['#error=denied', null], ['#error=made_up', { id: 1, display_name: 'A', email: null }]] as const) {
    cfg = { user };
    await remember();
    await open(hash, '#login-providers');
    expect(await stored(), hash).toBeNull();
  }

  // `#2fa` with nothing pending.
  cfg = {};
  await remember();
  await open('#2fa', '#login-providers');
  expect(await stored()).toBeNull();

  // The dev form: a server error keeps the start, a refusal forgets it.
  reply = { status: 500, json: { error: 'oops' } };
  await submit('#login-dev', '#login-dev-name');
  expect(await stored()).not.toBeNull();
  reply = { status: 403, json: { error: 'signup_disabled' } };
  await submit('#login-dev', '#login-dev-name');
  expect(await stored()).toBeNull();

  // The two-factor step: a wrong code and a server error keep it, a 401 forgets it.
  cfg = { mfa_pending: true };
  await open('#2fa', '#login-2fa');
  await remember();
  for (const [status, error] of [[403, 'invalid_code'], [500, 'oops']] as const) {
    reply = { status, json: { error } };
    await submit('#login-2fa-form', '#login-2fa-code');
    expect(await stored(), error).not.toBeNull();
  }
  reply = { status: 401, json: { error: 'locked_out' } };
  await page.locator('#login-2fa-form button[type=submit]').click();
  await expect(page.locator('#login-providers')).toBeVisible();
  expect(await stored()).toBeNull();

  // Sent: the known codes from `#error=` and the code step, not the refused dev sign-in.
  await expect.poll(() => sent(umami, 'signin-error'))
    .toEqual([{ code: 'denied' }, { code: 'invalid_code' }, { code: 'locked_out' }]);
});

test('sign-in works when sessionStorage throws', async ({ context, page }) => {
  const umami = await stubUmami(context);
  await context.addInitScript(() => {
    Object.defineProperty(window, 'sessionStorage', { get() { throw new Error('blocked'); } });
  });
  await devForm(page, newName(), '/account');
  await page.waitForURL((u) => u.pathname === '/account');
  await expect(page.locator('#account')).toHaveAttribute('data-state', 'signed-in');
  await expect.poll(() => sent(umami, 'signin-start')).toEqual([{ provider: 'dev' }]);
});
