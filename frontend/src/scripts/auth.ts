/* Shared helpers for the account pages (login, account, boards) and the account chip and
 * share dialog on the board page. Plain DOM over the JSON API in
 * crates/server/src/accounts/; nothing here touches canvas state. The types below are
 * the shapes those endpoints answer with. */

export type Provider = 'github' | 'google' | 'apple' | 'dev';
export type Visibility = 'public' | 'private';
export type Role = 'owner' | 'member';

export interface User {
  id: number;
  display_name: string;
  email: string | null;
}

/** `GET /api/auth/config` (always 200). */
export interface AuthConfig {
  enabled_providers: Provider[];
  allow_signup: boolean;
  /** Null when signed out, and while `mfa_pending`. */
  user: User | null;
  mfa_pending: boolean;
}

/** `GET /api/me`. */
export interface Me {
  user: User;
  providers: { provider: Provider; email: string | null }[];
  enabled_providers: Provider[];
  allow_signup: boolean;
  totp: boolean;
}

/** An entry of `GET /api/boards`. */
export interface BoardSummary {
  id: string;
  role: Role;
  visibility: Visibility;
  owner: { id: number; display_name: string };
  since: number;
  title: string | null;
  created_at: number;
  edited_at: number;
}

/** `GET /api/boards?page=&limit=&filter=&q=`. */
export interface BoardPage {
  boards: BoardSummary[];
  total: number;
  page: number;
  limit: number;
}

/** `GET /api/boards/{id}`. */
export interface BoardInfo {
  id: string;
  owned: boolean;
  role: Role | 'none';
  title: string | null;
  visibility: Visibility;
  owner: { id: number; display_name: string } | null;
}

/** `PATCH /api/boards/{id}`. */
export interface BoardPatch {
  visibility: Visibility;
  title: string | null;
}

/** `GET /api/boards/{id}/members`. */
export interface Members {
  owner: { id: number; display_name: string };
  members: { id: number; display_name: string; added_at: number }[];
}

export interface Invite {
  id: string;
  created_at: number;
  expires_at: number;
}

/** `POST /api/boards/{id}/invites`. */
export interface NewInvite extends Invite {
  url: string;
}

/** `POST /api/me/totp/setup`. */
export interface TotpSetup {
  otpauth_uri: string;
  secret: string;
  qr_svg: string;
}

/** Error bodies are `{error: "<code>"}`. */
export interface ApiError {
  error?: string;
}

export type ApiResult<T> =
  | { ok: true; status: number; data: T }
  | { ok: false; status: number; data: ApiError | null };

/* fetch → {ok, status, data}. Same-origin requests carry the session cookie, and non-GET
 * ones an Origin header, which the server's CSRF check requires. Rejects only when the
 * server can't be reached. A 204 answers `data: null`. */
export async function api<T = null>(method: string, path: string, body?: unknown): Promise<ApiResult<T>> {
  const headers: Record<string, string> = { Accept: 'application/json' };
  const init: RequestInit = { method, credentials: 'same-origin', headers };
  if (body !== undefined) {
    headers['Content-Type'] = 'application/json';
    init.body = JSON.stringify(body);
  }
  const r = await fetch(path, init);
  if (r.status === 204) return { ok: true, status: 204, data: null as T };
  const data: unknown = await r.json().catch(() => null);
  return r.ok
    ? { ok: true, status: r.status, data: data as T }
    : { ok: false, status: r.status, data: data as ApiError | null };
}

/** The error code of a failed call, if the server sent one. */
export function errorCode(res: ApiResult<unknown> | null | undefined): string | undefined {
  return res && !res.ok ? res.data?.error : undefined;
}

const LABELS: Record<string, string> = { github: 'GitHub', google: 'Google', apple: 'Apple', dev: 'Dev sign-in' };
export function providerLabel(p: string): string { return LABELS[p] ?? p; }

/* Mirrors the server's `oauth::safe_next`: a board, an invite, the account page or the
 * boards page; anything else (or anything that could leave the site) is "/". */
export function safeNext(n: string | null): string {
  if (!n) return '/';
  if (n === '/account' || n === '/boards') return n;
  if (!/^\/[bi]\/./.test(n) || n.length > 512) return '/';
  if (!/^[\x21-\x7e]+$/.test(n) || n.includes('\\') || n.includes('//')) return '/';
  if (n.split(/[/?#]/).includes('..')) return '/';
  return n;
}

/* Messages for the `#error=<code>` the OAuth callback redirects with, and API errors. */
const ERRORS: Record<string, string> = {
  bad_state: 'That sign-in took too long, or was started in another tab. Please try again.',
  denied: 'Sign-in was cancelled.',
  provider_error: 'The provider couldn’t sign you in. Please try again.',
  sign_in_failed: 'The provider couldn’t sign you in. Please try again.',
  signup_disabled: 'New accounts can’t be created right now. If you already have one, sign in the way you did before.',
  not_signed_in: 'Your session has ended. Please sign in again.',
  locked_out: 'Too many wrong codes. Please sign in again.',
  identity_in_use: 'That account is already linked to a different xtt user.',
  provider_already_linked: 'You already have an account from that provider linked. Unlink it first.',
  last_identity: 'You need at least one way to sign in, so the last one can’t be unlinked.',
  invalid_code: 'That code didn’t work. Check it and try again.',
};
/* Own keys only: `#error=constructor` must not find an inherited property. */
export function isKnownError(code: string | null | undefined): code is string {
  return !!code && Object.prototype.hasOwnProperty.call(ERRORS, code);
}
export function errorText(code: string | null | undefined): string {
  return isKnownError(code) ? ERRORS[code] : 'Something went wrong. Please try again.';
}

export function initials(n: string | null | undefined): string {
  const p = (n || '').trim().split(/\s+/).filter(Boolean);
  if (!p.length) return '?';
  return (p.length > 1 ? p[0][0] + p[p.length - 1][0] : p[0].slice(0, 2)).toUpperCase();
}

export function fmtDate(secs: number): string {
  return new Date(secs * 1000).toLocaleDateString(undefined, { year: 'numeric', month: 'short', day: 'numeric' });
}

/* ---- Boards (boards.ts, account-page.ts) ---- */
export function boardTitle(b: { title: string | null } | null | undefined): string {
  return b?.title || 'Untitled board';
}
export function visLabel(v: Visibility): string { return v === 'private' ? 'Private' : 'Anyone with the link'; }
export function roleLabel(r: Role): string { return r === 'owner' ? 'Owner' : 'Member'; }

function sameDay(a: Date, b: Date): boolean {
  return a.getFullYear() === b.getFullYear() && a.getMonth() === b.getMonth() && a.getDate() === b.getDate();
}

/* Short "last edited": "Just now", "12 min ago", "2 h ago", "Yesterday", "3 days ago",
 * "Nov 24" (or "Nov 24, 2025" in another year). */
export function fmtAgo(secs: number, now: number = Date.now()): string {
  const d = new Date(secs * 1000), n = new Date(now);
  const s = Math.max(0, Math.round((now - d.getTime()) / 1000));
  if (s < 60) return 'Just now';
  if (s < 3600) return Math.floor(s / 60) + ' min ago';
  if (sameDay(d, n)) return Math.floor(s / 3600) + ' h ago';
  const y = new Date(n); y.setDate(n.getDate() - 1);
  if (sameDay(d, y)) return 'Yesterday';
  const days = Math.round(
    (new Date(n.getFullYear(), n.getMonth(), n.getDate()).getTime() -
      new Date(d.getFullYear(), d.getMonth(), d.getDate()).getTime()) / 864e5);
  if (days < 7) return days + ' days ago';
  const o: Intl.DateTimeFormatOptions = { month: 'short', day: 'numeric' };
  if (d.getFullYear() !== n.getFullYear()) o.year = 'numeric';
  return d.toLocaleDateString(undefined, o);
}

/* Long "last edited": "Today, 9:41 AM", "Yesterday, 4:12 PM", "Nov 28, 2026". */
export function fmtWhen(secs: number, now: number = Date.now()): string {
  const d = new Date(secs * 1000), n = new Date(now);
  const time = d.toLocaleTimeString(undefined, { hour: 'numeric', minute: '2-digit' });
  if (sameDay(d, n)) return 'Today, ' + time;
  const y = new Date(n); y.setDate(n.getDate() - 1);
  if (sameDay(d, y)) return 'Yesterday, ' + time;
  return fmtDate(secs);
}

/* `#error=<code>` → code, removing it from the address bar so a reload doesn't repeat it. */
export function takeHashError(): string | null {
  const m = /^#error=([a-z_]+)$/.exec(location.hash);
  if (!m) return null;
  history.replaceState(null, '', location.pathname + location.search);
  return m[1];
}

export function signOut(): Promise<ApiResult<null>> {
  return api('POST', '/auth/logout');
}
