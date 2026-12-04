// invite.ts runs on import, against pages/invite.astro's markup.
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { flush, openPage, stubFetch, type Answer } from './page';

let replace: ReturnType<typeof vi.fn<(url: string | URL) => void>>;

async function load(path: string, answers: Answer[]) {
  const f = stubFetch(answers);
  await openPage('invite', path, () => import('../src/scripts/invite'));
  return f;
}

const text = (id: string) => document.getElementById(id)!.textContent;
const join = () => document.getElementById('invite-join') as HTMLButtonElement;
const signedIn: Answer = { status: 200, body: { user: { id: 1, display_name: 'Ada', email: null } } };

beforeEach(() => {
  replace = vi.fn<(url: string | URL) => void>();
  vi.spyOn(location, 'replace').mockImplementation(replace);
});
afterEach(() => {
  vi.unstubAllGlobals();
  vi.restoreAllMocks();
});

describe('invite page', () => {
  it('rejects a malformed link without asking the server', async () => {
    const f = await load('/i/not.valid', []);
    expect(f).not.toHaveBeenCalled();
    expect(text('invite-title')).toBe('This invite link isn’t valid');
    expect(join().hidden).toBe(true);
    expect(document.querySelector('#invite-icon use')!.getAttribute('href')).toBe('#i-warning');
  });

  it('sends a signed-out visitor to sign in, and back', async () => {
    await load('/i/tok', [{ status: 200, body: { user: null } }]);
    expect(replace).toHaveBeenCalledWith('/login?next=%2Fi%2Ftok');
  });

  it('offers to join, then opens the board', async () => {
    const f = await load('/i/tok', [signedIn, { status: 200, body: { board_id: 'b 1' } }]);
    expect(text('invite-msg')).toContain('Join as Ada');
    expect(join().hidden).toBe(false);
    join().click();
    await flush();
    expect(f.mock.calls[1][0]).toBe('/api/invites/tok/accept');
    expect(f.mock.calls[1][1].method).toBe('POST');
    expect(replace).toHaveBeenCalledWith('/b/b%201');
  });

  it.each([
    ['invite_expired', 'This invite link has expired'],
    ['invite_revoked', 'This invite link was revoked'],
    ['invite_not_found', 'This invite link isn’t valid'],
    ['weird', 'Something went wrong'],
  ])('explains %s', async (code, title) => {
    await load('/i/tok', [signedIn, { status: 410, body: { error: code } }]);
    join().click();
    await flush();
    expect(text('invite-title')).toBe(title);
    expect(join().hidden).toBe(true);
    expect(join().disabled).toBe(false);
  });

  it('sends a session that ended to sign in', async () => {
    await load('/i/tok', [signedIn, { status: 401, body: { error: 'not_signed_in' } }]);
    join().click();
    await flush();
    expect(replace).toHaveBeenCalledWith('/login?next=%2Fi%2Ftok');
  });

  it('says so when the server is unreachable', async () => {
    await load('/i/tok', ['offline']);
    expect(text('invite-title')).toBe('Something went wrong');
    expect(text('invite-msg')).toContain('couldn’t reach the server');
  });

  it('says so when the server fails, or goes away before joining', async () => {
    await load('/i/tok', [{ status: 500 }]);
    expect(text('invite-title')).toBe('Something went wrong');
    await load('/i/tok', [signedIn]);
    join().click();
    await flush();
    expect(text('invite-msg')).toContain('couldn’t reach the server');
    expect(join().disabled).toBe(false);
  });
});
