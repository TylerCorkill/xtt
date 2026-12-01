/* Shared helpers for the account pages (login.html, account.html) and the board page's
 * account chip (account.js). Plain JS over the JSON API in crates/server/src/accounts/;
 * nothing here touches canvas state. Exposes window.xttAuth. */
(function () {
  'use strict';

  /* fetch → {ok, status, data}. Same-origin requests carry the session cookie, and
   * non-GET ones an Origin header, which the server's CSRF check requires. Rejects only
   * when the server can't be reached. */
  function api(method, path, body) {
    var init = { method: method, credentials: 'same-origin', headers: { 'Accept': 'application/json' } };
    if (body !== undefined) {
      init.headers['Content-Type'] = 'application/json';
      init.body = JSON.stringify(body);
    }
    return fetch(path, init).then(function (r) {
      if (r.status === 204) return { ok: true, status: 204, data: null };
      return r.json().catch(function () { return null; }).then(function (d) {
        return { ok: r.ok, status: r.status, data: d };
      });
    });
  }

  var LABELS = { github: 'GitHub', google: 'Google', apple: 'Apple', dev: 'Dev sign-in' };
  function providerLabel(p) { return LABELS[p] || p; }

  /* Mirrors the server's `oauth::safe_next`: a board, an invite or the account page;
   * anything else (or anything that could leave the site) is "/". */
  function safeNext(n) {
    if (!n) return '/';
    if (n === '/account') return n;
    if (!/^\/[bi]\/./.test(n) || n.length > 512) return '/';
    if (!/^[\x21-\x7e]+$/.test(n) || n.indexOf('\\') >= 0 || n.indexOf('//') >= 0) return '/';
    if (n.split(/[/?#]/).indexOf('..') >= 0) return '/';
    return n;
  }

  /* Messages for the `#error=<code>` the OAuth callback redirects with, and API errors. */
  var ERRORS = {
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
    invalid_code: 'That code didn’t work. Check it and try again.'
  };
  function errorText(code) { return ERRORS[code] || 'Something went wrong. Please try again.'; }

  function initials(n) {
    var p = (n || '').trim().split(/\s+/).filter(Boolean);
    if (!p.length) return '?';
    return (p.length > 1 ? p[0][0] + p[p.length - 1][0] : p[0].slice(0, 2)).toUpperCase();
  }

  function fmtDate(secs) {
    return new Date(secs * 1000).toLocaleDateString(undefined, { year: 'numeric', month: 'short', day: 'numeric' });
  }

  /* `#error=<code>` → code, removing it from the address bar so a reload doesn't repeat it. */
  function takeHashError() {
    var m = /^#error=([a-z_]+)$/.exec(location.hash);
    if (!m) return null;
    history.replaceState(null, '', location.pathname + location.search);
    return m[1];
  }

  function signOut() {
    return api('POST', '/auth/logout');
  }

  window.xttAuth = {
    api: api,
    providerLabel: providerLabel,
    safeNext: safeNext,
    errorText: errorText,
    initials: initials,
    fmtDate: fmtDate,
    takeHashError: takeHashError,
    signOut: signOut
  };
})();
