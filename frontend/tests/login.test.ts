// login.ts runs on import, against pages/login.astro's markup.
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { flush, openPage, stubFetch, type Answer } from './page';

let replace: ReturnType<typeof vi.fn<(url: string | URL) => void>>;

async function load(url: string, answers: Answer[]) {
  const f = stubFetch(answers);
  await openPage('login', url, () => import('../src/scripts/login'));
  return f;
}

const $ = <T extends HTMLElement = HTMLElement>(id: string) => document.getElementById(id) as T;
const step = () => document.body.dataset.step;
const cfg = (over: Record<string, unknown> = {}): Answer => ({
  status: 200,
  body: { enabled_providers: ['github', 'dev'], allow_signup: true, user: null, mfa_pending: false, ...over },
});
const ada = { id: 1, display_name: 'Ada', email: null };

function submit(form: string) {
  $(form).dispatchEvent(new Event('submit', { cancelable: true }));
}

beforeEach(() => {
  replace = vi.fn<(url: string | URL) => void>();
  vi.spyOn(location, 'replace').mockImplementation(replace);
});
afterEach(() => {
  vi.unstubAllGlobals();
  vi.restoreAllMocks();
});

describe('login page: providers', () => {
  it('shows the enabled providers, carrying next', async () => {
    await load('/login?next=%2Fb%2Fx', [cfg()]);
    expect(step()).toBe('providers');
    const gh = document.querySelector<HTMLAnchorElement>('[data-provider="github"]')!;
    expect(gh.hidden).toBe(false);
    expect(gh.getAttribute('href')).toBe('/auth/github/start?next=%2Fb%2Fx');
    expect(document.querySelector<HTMLAnchorElement>('[data-provider="google"]')!.hidden).toBe(true);
    expect($('login-dev').hidden).toBe(false);
    expect($('login-dev').classList.contains('auth-dev--alone')).toBe(false);
    expect($('login-none').hidden).toBe(true);
  });

  it('drops an unsafe next', async () => {
    await load('/login?next=https%3A%2F%2Fevil.com', [cfg({ enabled_providers: ['google'] })]);
    expect(document.querySelector('[data-provider="google"]')!.getAttribute('href')).toBe('/auth/google/start');
    expect($('login-dev').hidden).toBe(true);
  });

  it('says when nothing is set up', async () => {
    await load('/login', [cfg({ enabled_providers: [] })]);
    expect($('login-none').hidden).toBe(false);
  });

  it('shows the dev form alone', async () => {
    await load('/login', [cfg({ enabled_providers: ['dev'] })]);
    expect($('login-dev').classList.contains('auth-dev--alone')).toBe(true);
    expect(document.activeElement).toBe($('login-dev-name'));
  });

  it('shows an OAuth #error and clears it', async () => {
    await load('/login#error=denied', [cfg()]);
    expect($('login-error').hidden).toBe(false);
    expect($('login-error').textContent).toBe('Sign-in was cancelled.');
    expect(location.hash).toBe('');
  });

  it('copes with an unreachable or failing server', async () => {
    await load('/login', ['offline']);
    expect($('login-error').textContent).toContain('couldn’t reach the server');
    expect(step()).toBe('providers');
    await load('/login', [{ status: 500 }]);
    expect($('login-error').textContent).toBe('Something went wrong. Please try again.');
    expect($('login-none').hidden).toBe(true);
  });
});

describe('login page: signed in', () => {
  it('carries on to next', async () => {
    await load('/login?next=%2Fboards', [cfg({ user: ada })]);
    expect(replace).toHaveBeenCalledWith('/boards');
  });

  it('says who, without next, and can sign out', async () => {
    const f = await load('/login', [cfg({ user: ada }), { status: 204 }]);
    expect(step()).toBe('done');
    expect($('login-done-name').textContent).toBe('Ada');
    expect($('login-done-continue').getAttribute('href')).toBe('/');
    $('login-done-signout').click();
    await flush();
    expect(f.mock.calls[1][0]).toBe('/auth/logout');
    expect(step()).toBe('providers');
  });
});

describe('login page: dev sign-in', () => {
  it('signs in and goes on', async () => {
    const f = await load('/login?next=%2Fi%2Ft', [cfg(), { status: 204 }]);
    $<HTMLInputElement>('login-dev-name').value = '  Ada ';
    submit('login-dev');
    await flush();
    expect(JSON.parse(f.mock.calls[1][1].body as string)).toEqual({ name: 'Ada' });
    expect(replace).toHaveBeenCalledWith('/i/t');
  });

  it('ignores an empty name', async () => {
    const f = await load('/login', [cfg()]);
    submit('login-dev');
    await flush();
    expect(f).toHaveBeenCalledTimes(1);
  });

  it('asks for the second factor', async () => {
    await load('/login', [cfg(), { status: 200, body: { mfa_required: true } }]);
    $<HTMLInputElement>('login-dev-name').value = 'Ada';
    submit('login-dev');
    await flush();
    expect(step()).toBe('2fa');
    expect(location.hash).toBe('#2fa');
  });

  it('shows errors', async () => {
    await load('/login', [cfg(), { status: 403, body: { error: 'signup_disabled' } }, 'offline']);
    $<HTMLInputElement>('login-dev-name').value = 'Ada';
    submit('login-dev');
    await flush();
    expect($('login-error').textContent).toContain('New accounts can’t be created');
    submit('login-dev');
    await flush();
    expect($('login-error').textContent).toContain('couldn’t reach the server');
  });
});

describe('login page: second factor', () => {
  const pending = () => cfg({ mfa_pending: true });

  it('opens on a pending session, and finishes', async () => {
    const f = await load('/login?next=%2Faccount#2fa', [pending(), { status: 204 }]);
    expect(step()).toBe('2fa');
    $<HTMLInputElement>('login-2fa-code').value = ' 123456 ';
    submit('login-2fa-form');
    await flush();
    expect(JSON.parse(f.mock.calls[1][1].body as string)).toEqual({ code: '123456' });
    expect(replace).toHaveBeenCalledWith('/account');
  });

  it('goes on when already fully signed in (409)', async () => {
    await load('/login#2fa', [pending(), { status: 409, body: { error: 'not_pending' } }]);
    $<HTMLInputElement>('login-2fa-code').value = '1';
    submit('login-2fa-form');
    await flush();
    expect(replace).toHaveBeenCalledWith('/');
  });

  it('ignores an empty code, and shows a wrong one', async () => {
    const f = await load('/login#2fa', [pending(), { status: 400, body: { error: 'invalid_code' } }, 'offline']);
    submit('login-2fa-form');
    await flush();
    expect(f).toHaveBeenCalledTimes(1);
    $<HTMLInputElement>('login-2fa-code').value = '000000';
    submit('login-2fa-form');
    await flush();
    expect($('login-2fa-error').textContent).toBe('That code didn’t work. Check it and try again.');
    submit('login-2fa-form');
    await flush();
    expect($('login-2fa-error').textContent).toContain('couldn’t reach the server');
  });

  it('goes back to the first factor when locked out', async () => {
    await load('/login#2fa', [pending(), { status: 401, body: { error: 'locked_out' } }]);
    $<HTMLInputElement>('login-2fa-code').value = '000000';
    submit('login-2fa-form');
    await flush();
    expect(step()).toBe('providers');
    expect($('login-error').textContent).toBe('Too many wrong codes. Please sign in again.');
  });

  it('can be cancelled', async () => {
    await load('/login#2fa', [pending(), { status: 204 }]);
    $('login-2fa-cancel').click();
    await flush();
    expect(step()).toBe('providers');
    expect(location.hash).toBe('');
  });

  it('explains a #2fa link whose session expired', async () => {
    await load('/login#2fa', [cfg()]);
    expect(step()).toBe('providers');
    expect($('login-error').textContent).toBe('Your session has ended. Please sign in again.');
    expect(location.hash).toBe('');
  });
});
