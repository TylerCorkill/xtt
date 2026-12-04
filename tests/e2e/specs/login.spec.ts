// /login end to end (dev login on the shared server): `?next=` redirects, and TOTP with
// codes generated here (otpauth): enable, the #2fa step, recovery codes, the five-wrong-
// codes lockout, and disable. The server refuses a TOTP step it has already accepted (and
// older ones), so every code comes from a step newer than the last one used: no code is
// reused and nothing sleeps; if the ±1-step window runs out, the test polls the clock.
import * as OTPAuth from 'otpauth';
import {
  accountsTest as test, expect, mainBase, userName, call, signInUi, requireDevLogin
} from './fixtures';
import type { Page } from '@playwright/test';

const STEP = 30;
const nowStep = () => Math.floor(Date.now() / 1000 / STEP);

/** An authenticator app that never hands out the same (or an older) step twice. */
class Authenticator {
  private last = -Infinity;
  private totp: OTPAuth.TOTP;
  constructor(base32: string) {
    this.totp = new OTPAuth.TOTP({ secret: OTPAuth.Secret.fromBase32(base32), algorithm: 'SHA1', digits: 6, period: STEP });
  }
  private at(step: number) { return this.totp.generate({ timestamp: step * STEP * 1000 }); }
  /** A code the server accepts now (its window is the current step ±1). */
  async next(): Promise<string> {
    let step = Math.max(this.last + 1, nowStep() - 1);
    // The previous step stops being accepted at the rollover: don't cut it close.
    if (step === nowStep() - 1 && (Date.now() / 1000) % STEP > STEP - 5) step += 1;
    if (step > nowStep() + 1) {
      await expect.poll(() => nowStep() + 1, { message: 'next TOTP step', timeout: 2 * STEP * 1000, intervals: [250] })
        .toBeGreaterThanOrEqual(step);
    }
    this.last = step;
    return this.at(step);
  }
  /** The code last handed out (already used). */
  replay(): string { return this.at(this.last); }
  /** A well-formed code that's outside the window. */
  wrong(): string {
    const cur = nowStep();
    const valid = new Set([cur - 1, cur, cur + 1, cur + 2].map((s) => this.at(s)));
    for (let s = cur - 20; ; s--) if (!valid.has(this.at(s))) return this.at(s);
  }
}

async function authConfig(page: Page) {
  return (await page.request.get('/api/auth/config')).json();
}

/** Sign out, then sign in again with the dev form, expecting the #2fa step. */
async function firstFactor(page: Page, base: string, name: string, next: string) {
  await call(page.request, base, 'POST', '/auth/logout');
  await page.goto(`/login?next=${encodeURIComponent(next)}`);
  await page.locator('#login-dev-name').fill(name);
  await page.locator('#login-dev button[type=submit]').click();
  await expect(page.locator('body')).toHaveAttribute('data-step', '2fa');
  await expect(page.locator('#login-2fa')).toBeVisible();
  await expect(page).toHaveURL(/#2fa$/);
}

async function submitCode(page: Page, code: string) {
  await page.locator('#login-2fa-code').fill(code);
  await page.locator('#login-2fa-form button[type=submit]').click();
}

async function expectCodeRefused(page: Page) {
  await expect(page.locator('#login-2fa-error')).toHaveText('That code didn’t work. Check it and try again.');
  await expect(page.locator('body')).toHaveAttribute('data-step', '2fa');
  // Re-arm the check for the next attempt.
  await page.evaluate(() => { const e = document.getElementById('login-2fa-error')!; e.hidden = true; e.textContent = ''; });
}

test.describe('login', () => {
  test.beforeEach(async ({ request }) => { await requireDevLogin(request); });

  test('?next= returns to where sign-in started; unsafe targets go home', async ({ alice, board, newContext }, info) => {
    const base = mainBase(info);
    const name = userName(info, 'Next');
    await signInUi(alice, name, `/b/${board}`);
    expect((await authConfig(alice)).user.display_name).toBe(name);

    // Already signed in: /login with a next goes straight there, without one it says so.
    for (const next of ['/boards', '/account', `/b/${board}?x=1`]) {
      await alice.goto(`/login?next=${encodeURIComponent(next)}`);
      await alice.waitForURL((u) => u.pathname + u.search === next);
    }
    await alice.goto('/login');
    await expect(alice.locator('body')).toHaveAttribute('data-step', 'done');
    await expect(alice.locator('#login-done-name')).toHaveText(name);
    await expect(alice.locator('#login-done-continue')).toHaveAttribute('href', '/');

    // Off-site, protocol-relative and dot-dot targets are dropped for /.
    for (const next of ['https://evil.example/x', '//evil.example/x', '/b/../account', '/elsewhere']) {
      const page = await (await newContext()).newPage();
      await page.goto(`/login?next=${encodeURIComponent(next)}`);
      await page.locator('#login-dev-name').fill(name);
      await page.locator('#login-dev button[type=submit]').click();
      await page.waitForURL((u) => u.pathname !== '/login');
      const u = new URL(page.url());
      expect(u.origin, next).toBe(new URL(base).origin);
      // Home, which the board page may already have swapped for a new board's /b/<id>.
      expect(u.pathname, next).toMatch(/^\/(b\/[A-Za-z0-9_-]+)?$/);
    }
  });

  test('TOTP: enable, sign in with a code or a recovery code, lockout, disable', async ({ alice }, info) => {
    test.setTimeout(150_000);
    const base = mainBase(info);
    const name = userName(info, 'Totp');
    await signInUi(alice, name, '/account');

    // Enable: the key from the page, a code from our authenticator, ten recovery codes.
    await expect(alice.locator('#totp-off')).toBeVisible();
    await alice.locator('#totp-setup').click();
    await expect(alice.locator('#totp-enroll')).toBeVisible();
    const secret = (await alice.locator('#totp-secret').textContent())!.replace(/\s+/g, '');
    await expect(alice.locator('#totp-uri')).toHaveAttribute('href', new RegExp(`secret=${secret}`));
    const auth = new Authenticator(secret);
    await alice.locator('#totp-enable-code').fill(await auth.next());
    await alice.locator('#totp-enable-form button[type=submit]').click();
    await expect(alice.locator('#totp-codes')).toBeVisible();
    const codes = await alice.locator('#totp-codes-list li').allTextContents();
    expect(codes).toHaveLength(10);
    for (const c of codes) expect(c).toMatch(/^[0-9a-z]{4}(-[0-9a-z]{4}){3}$/);
    await alice.locator('#totp-codes-done').click();
    await expect(alice.locator('#totp-on')).toBeVisible();
    await expect(alice.locator('#totp-badge')).toBeVisible();
    expect((await (await alice.request.get('/api/me')).json()).totp).toBe(true);

    // Sign in again: the first factor leaves a pending session that counts as signed out.
    await firstFactor(alice, base, name, '/boards');
    expect(await authConfig(alice)).toMatchObject({ mfa_pending: true, user: null });
    expect((await alice.request.get('/api/me')).status()).toBe(401);
    expect((await alice.request.get('/api/boards')).status()).toBe(401);
    await submitCode(alice, await auth.next());
    await alice.waitForURL((u) => u.pathname === '/boards');
    expect(await authConfig(alice)).toMatchObject({ mfa_pending: false, user: { display_name: name } });

    // The code just used is refused (replay guard); a recovery code works.
    await firstFactor(alice, base, name, '/boards');
    await submitCode(alice, auth.replay());
    await expectCodeRefused(alice);
    await submitCode(alice, codes[0].toUpperCase());
    await alice.waitForURL((u) => u.pathname === '/boards');
    expect((await authConfig(alice)).user.display_name).toBe(name);

    // "Sign in with a different account" drops the pending session.
    await firstFactor(alice, base, name, '/boards');
    await alice.locator('#login-2fa-cancel').click();
    await expect(alice.locator('body')).toHaveAttribute('data-step', 'providers');
    expect(await authConfig(alice)).toMatchObject({ mfa_pending: false, user: null });

    // Five wrong codes (a used recovery code among them) revoke the pending session.
    await firstFactor(alice, base, name, '/boards');
    await submitCode(alice, codes[0]);
    await expectCodeRefused(alice);
    for (let i = 0; i < 3; i++) {
      await submitCode(alice, auth.wrong());
      await expectCodeRefused(alice);
    }
    await submitCode(alice, auth.wrong());
    await expect(alice.locator('body')).toHaveAttribute('data-step', 'providers');
    await expect(alice.locator('#login-error')).toHaveText('Too many wrong codes. Please sign in again.');
    expect(await authConfig(alice)).toMatchObject({ mfa_pending: false, user: null });
    const gone = await call(alice.request, base, 'POST', '/auth/2fa', { code: await auth.next() });
    expect(gone.status()).toBe(401);
    expect(await gone.json()).toEqual({ error: 'not_signed_in' });

    // A fresh sign-in (with another recovery code) still works, and TOTP can be turned off.
    await firstFactor(alice, base, name, '/account');
    await submitCode(alice, codes[1]);
    await alice.waitForURL((u) => u.pathname === '/account');
    await expect(alice.locator('#totp-on')).toBeVisible();
    await alice.locator('#totp-disable-code').fill(auth.wrong());
    await alice.locator('#totp-disable-form button[type=submit]').click();
    await expect(alice.locator('#totp-error')).toBeVisible();
    await alice.locator('#totp-disable-code').fill(await auth.next());
    await alice.locator('#totp-disable-form button[type=submit]').click();
    await expect(alice.locator('#totp-off')).toBeVisible();
    await expect(alice.locator('#totp-badge')).toBeHidden();
    expect((await (await alice.request.get('/api/me')).json()).totp).toBe(false);

    // Off: signing in needs no second step.
    await call(alice.request, base, 'POST', '/auth/logout');
    await signInUi(alice, name, '/boards');
    expect(await authConfig(alice)).toMatchObject({ mfa_pending: false, user: { display_name: name } });
  });
});
