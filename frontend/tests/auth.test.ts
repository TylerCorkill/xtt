import { afterEach, describe, expect, it, vi } from 'vitest';
import {
  accountProviders, api, boardIdFromPath, boardTitle, errorCode, errorText, failText, fmtAgo, fmtDate,
  fmtSecret, fmtWhen, initials, inviteFailure, inviteToken, providerLabel, roleLabel, safeNext, signOut,
  takeHashError, visLabel, withNext, type ApiResult,
} from '../src/scripts/auth';

afterEach(() => { vi.unstubAllGlobals(); });

function stubFetch(status: number, body?: unknown, bad = false) {
  const fetch = vi.fn(async (_path: string, _init: RequestInit) => ({
    status,
    ok: status >= 200 && status < 300,
    json: async () => { if (bad) throw new SyntaxError('not json'); return body; },
  }));
  vi.stubGlobal('fetch', fetch);
  return fetch;
}

describe('api', () => {
  it('GETs with credentials and no body', async () => {
    const f = stubFetch(200, { a: 1 });
    expect(await api<{ a: number }>('GET', '/api/x')).toEqual({ ok: true, status: 200, data: { a: 1 } });
    const [path, init] = f.mock.calls[0];
    expect(path).toBe('/api/x');
    expect(init).toEqual({ method: 'GET', credentials: 'same-origin', headers: { Accept: 'application/json' } });
  });

  it('sends a JSON body', async () => {
    const f = stubFetch(200, null);
    await api('PATCH', '/api/boards/b', { title: 't' });
    const init = f.mock.calls[0][1];
    expect(init.body).toBe('{"title":"t"}');
    expect(init.headers).toEqual({ Accept: 'application/json', 'Content-Type': 'application/json' });
  });

  it('answers 204 with null data', async () => {
    stubFetch(204);
    expect(await api('DELETE', '/api/x')).toEqual({ ok: true, status: 204, data: null });
  });

  it('passes error bodies through, and null for unparsable ones', async () => {
    stubFetch(403, { error: 'forbidden' });
    expect(await api('GET', '/api/x')).toEqual({ ok: false, status: 403, data: { error: 'forbidden' } });
    stubFetch(500, undefined, true);
    expect(await api('GET', '/api/x')).toEqual({ ok: false, status: 500, data: null });
  });

  it('rejects when the server is unreachable', async () => {
    vi.stubGlobal('fetch', vi.fn(async () => { throw new TypeError('offline'); }));
    await expect(api('GET', '/api/x')).rejects.toThrow('offline');
  });

  it('signOut POSTs /auth/logout', async () => {
    const f = stubFetch(204);
    await signOut();
    expect(f.mock.calls[0][0]).toBe('/auth/logout');
    expect(f.mock.calls[0][1].method).toBe('POST');
  });
});

describe('errors', () => {
  const fail = (data: { error?: string } | null): ApiResult<unknown> => ({ ok: false, status: 400, data });
  it('errorCode', () => {
    expect(errorCode(fail({ error: 'bad' }))).toBe('bad');
    expect(errorCode(fail(null))).toBeUndefined();
    expect(errorCode(fail({}))).toBeUndefined();
    expect(errorCode({ ok: true, status: 200, data: { error: 'x' } })).toBeUndefined();
    expect(errorCode(null)).toBeUndefined();
    expect(errorCode(undefined)).toBeUndefined();
  });
  it('failText', () => {
    expect(failText('rename the board')).toBe('Couldn’t rename the board');
    expect(failText('change access', 'not_owner')).toBe('Couldn’t change access (not owner)');
  });
  it('errorText', () => {
    expect(errorText('denied')).toBe('Sign-in was cancelled.');
    expect(errorText('nope')).toBe('Something went wrong. Please try again.');
    expect(errorText(null)).toBe('Something went wrong. Please try again.');
    expect(errorText(undefined)).toBe('Something went wrong. Please try again.');
  });
});

describe('safeNext', () => {
  it.each([
    [null, '/'], ['', '/'], ['/account', '/account'], ['/boards', '/boards'], ['/b/abc', '/b/abc'],
    ['/i/tok?x=1#y', '/i/tok?x=1#y'], ['/', '/'], ['/login', '/'], ['//evil.com', '/'], ['/b/', '/'],
    ['https://evil.com/b/x', '/'], ['/b/x\\y', '/'], ['/b/x//y', '/'], ['/b/../account', '/'],
    ['/b/x/..', '/'], ['/b/a b', '/'], ['/b/é', '/'], ['/b/' + 'x'.repeat(600), '/'],
  ])('%s → %s', (n, want) => { expect(safeNext(n)).toBe(want); });
});

describe('paths', () => {
  it('withNext', () => {
    expect(withNext('/auth/github/start', '/')).toBe('/auth/github/start');
    expect(withNext('/auth/github/start', '/b/x y')).toBe('/auth/github/start?next=%2Fb%2Fx%20y');
    expect(withNext('/a?intent=link', '/account')).toBe('/a?intent=link&next=%2Faccount');
  });
  it('boardIdFromPath', () => {
    expect(boardIdFromPath('/b/abc')).toBe('abc');
    expect(boardIdFromPath('/b/a%20b')).toBe('a b');
    expect(boardIdFromPath('/b/abc/x')).toBeNull();
    expect(boardIdFromPath('/')).toBeNull();
  });
  it('inviteToken', () => {
    expect(inviteToken('/i/Ab-9_x')).toBe('Ab-9_x');
    expect(inviteToken('/i/')).toBeUndefined();
    expect(inviteToken('/i/a.b')).toBeUndefined();
    expect(inviteToken('/b/abc')).toBeUndefined();
  });
  it('inviteFailure', () => {
    expect(inviteFailure('invite_expired')[0]).toBe('This invite link has expired');
    expect(inviteFailure('invite_revoked')[0]).toBe('This invite link was revoked');
    expect(inviteFailure('invite_not_found')[0]).toBe('This invite link isn’t valid');
    expect(inviteFailure(undefined)).toEqual(['Something went wrong', 'Reload to try again.']);
  });
});

describe('labels', () => {
  it('providerLabel', () => {
    expect(providerLabel('github')).toBe('GitHub');
    expect(providerLabel('dev')).toBe('Dev sign-in');
    expect(providerLabel('gitlab')).toBe('gitlab');
  });
  it('initials', () => {
    expect(initials('Ada Lovelace')).toBe('AL');
    expect(initials('  ada   b  lovelace ')).toBe('AL');
    expect(initials('ada')).toBe('AD');
    expect(initials('x')).toBe('X');
    expect(initials('   ')).toBe('?');
    expect(initials(null)).toBe('?');
    expect(initials(undefined)).toBe('?');
  });
  it('fmtSecret', () => {
    expect(fmtSecret('ABCDEFGHIJ')).toBe('ABCD EFGH IJ');
    expect(fmtSecret('ABCDEFGH')).toBe('ABCD EFGH');
    expect(fmtSecret('')).toBe('');
  });
  it('accountProviders', () => {
    expect(accountProviders({
      enabled_providers: ['github', 'dev', 'google'],
      providers: [{ provider: 'google', email: null }, { provider: 'apple', email: 'a@b' }, { provider: 'dev', email: null }],
    })).toEqual(['github', 'google', 'apple', 'dev']);
    expect(accountProviders({ enabled_providers: [], providers: [] })).toEqual([]);
  });
  it('boards', () => {
    expect(boardTitle({ title: 'Plan' })).toBe('Plan');
    expect(boardTitle({ title: '' })).toBe('Untitled board');
    expect(boardTitle({ title: null })).toBe('Untitled board');
    expect(boardTitle(null)).toBe('Untitled board');
    expect(visLabel('private')).toBe('Private');
    expect(visLabel('public')).toBe('Anyone with the link');
    expect(roleLabel('owner')).toBe('Owner');
    expect(roleLabel('member')).toBe('Member');
  });
});

describe('dates', () => {
  // Local times, so the tests don't depend on the machine's time zone.
  const at = (y: number, mo: number, d: number, h = 12, mi = 0, s = 0) => new Date(y, mo, d, h, mi, s).getTime();
  const secs = (ms: number) => ms / 1000;
  const now = at(2026, 10, 28, 15, 30);

  it('fmtAgo', () => {
    expect(fmtAgo(secs(now), now)).toBe('Just now');
    expect(fmtAgo(secs(now + 5000), now)).toBe('Just now'); // clock skew: never negative
    expect(fmtAgo(secs(now - 59_000), now)).toBe('Just now');
    expect(fmtAgo(secs(now - 12 * 60_000), now)).toBe('12 min ago');
    expect(fmtAgo(secs(now - 2 * 3600_000), now)).toBe('2 h ago');
    expect(fmtAgo(secs(at(2026, 10, 27, 23, 0)), now)).toBe('Yesterday');
    expect(fmtAgo(secs(at(2026, 10, 25, 9)), now)).toBe('3 days ago');
    const old = at(2026, 10, 2);
    expect(fmtAgo(secs(old), now)).toBe(new Date(old).toLocaleDateString(undefined, { month: 'short', day: 'numeric' }));
    const lastYear = at(2025, 10, 24);
    expect(fmtAgo(secs(lastYear), now)).toBe(
      new Date(lastYear).toLocaleDateString(undefined, { month: 'short', day: 'numeric', year: 'numeric' }));
    expect(typeof fmtAgo(secs(Date.now()))).toBe('string');
  });

  it('fmtWhen', () => {
    const time = (ms: number) => new Date(ms).toLocaleTimeString(undefined, { hour: 'numeric', minute: '2-digit' });
    const today = at(2026, 10, 28, 9, 41);
    expect(fmtWhen(secs(today), now)).toBe('Today, ' + time(today));
    const yday = at(2026, 10, 27, 16, 12);
    expect(fmtWhen(secs(yday), now)).toBe('Yesterday, ' + time(yday));
    const old = at(2026, 10, 2);
    expect(fmtWhen(secs(old), now)).toBe(fmtDate(secs(old)));
    expect(fmtDate(secs(old))).toBe(new Date(old).toLocaleDateString(undefined, { year: 'numeric', month: 'short', day: 'numeric' }));
    expect(typeof fmtWhen(secs(Date.now()))).toBe('string');
  });
});

describe('takeHashError', () => {
  it('takes #error=<code> off the address bar', () => {
    history.replaceState(null, '', '/login?next=%2Fboards#error=denied');
    expect(takeHashError()).toBe('denied');
    expect(location.pathname + location.search + location.hash).toBe('/login?next=%2Fboards');
  });
  it('leaves other hashes alone', () => {
    history.replaceState(null, '', '/login#2fa');
    expect(takeHashError()).toBeNull();
    expect(location.hash).toBe('#2fa');
  });
});
