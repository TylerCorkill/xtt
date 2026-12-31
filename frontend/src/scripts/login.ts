/* /login: provider buttons, dev sign-in, and the #2fa code step. `next` (a board, an
 * invite or /account) is passed through every path back to where the user started. */
import { track } from './analytics';
import { api, errorCode, errorText, isKnownError, safeNext, signOut, takeHashError, type AuthConfig } from './auth';
import { all, byId, req } from './dom';
import { finishSignin, forgetSignin, startSignin } from './signin-stats';

const params = new URLSearchParams(location.search);
const next = safeNext(params.get('next'));
type Step = 'providers' | '2fa' | 'done';

const loginError = byId('login-error');
const twoFaError = byId('login-2fa-error');
const dev = byId<HTMLFormElement>('login-dev');
const devName = byId<HTMLInputElement>('login-dev-name');
const code = byId<HTMLInputElement>('login-2fa-code');

function show(step: Step) {
  document.body.dataset.step = step;
  (['providers', '2fa', 'done'] as const).forEach((s) => { byId('login-' + s).hidden = s !== step; });
  if (step === '2fa') code.focus();
}

function showError(el: HTMLElement, msg: string | null) {
  el.textContent = msg || '';
  el.hidden = !msg;
}

function go() { location.replace(next); }

/* Only codes the app knows: anyone can put any text after `#error=`. */
function countError(code: string | null | undefined) {
  if (isKnownError(code)) track('signin-error', { code });
}

function withNext(url: string) {
  return next === '/' ? url : url + (url.includes('?') ? '&' : '?') + 'next=' + encodeURIComponent(next);
}

function showProviders(cfg: AuthConfig | null, error: string | null) {
  const enabled: string[] = cfg?.enabled_providers ?? [];
  let any = false;
  all<HTMLAnchorElement>('#login-buttons [data-provider]').forEach((a) => {
    const p = a.dataset.provider ?? '';
    const on = enabled.includes(p);
    a.hidden = !on;
    a.href = withNext('/auth/' + p + '/start');
    any = any || on;
  });
  const devOn = enabled.includes('dev');
  dev.hidden = !devOn;
  dev.classList.toggle('auth-dev--alone', !any);
  byId('login-none').hidden = any || devOn || !cfg;
  showError(loginError, error ? errorText(error) : '');
  show('providers');
  if (devOn && !any) devName.focus();
}

let cfg: AuthConfig | null = null;

function start() {
  /* A sign-in that ended in an error is over, whatever the code and whoever is signed in. */
  const failed = location.hash.startsWith('#error=');
  const error = takeHashError();
  countError(error);
  if (failed) forgetSignin();
  const wants2fa = location.hash === '#2fa';
  api<AuthConfig>('GET', '/api/auth/config').then((res) => {
    cfg = res.ok ? res.data : null;
    if (!cfg) return showProviders(null, 'unknown');
    if (cfg.mfa_pending && !error) return show('2fa');
    if (wants2fa && !cfg.mfa_pending) forgetSignin();
    if (wants2fa) history.replaceState(null, '', location.pathname + location.search);
    if (cfg.user && !error) {
      /* Already signed in: carry on to where the user was going, if anywhere. */
      if (params.has('next')) return go();
      finishSignin();
      byId('login-done-name').textContent = cfg.user.display_name;
      byId<HTMLAnchorElement>('login-done-continue').href = next;
      return show('done');
    }
    /* `#2fa` without a pending session: it expired, or was used up. */
    showProviders(cfg, error || (wants2fa ? 'not_signed_in' : null));
  }, () => {
    showProviders(null, 'unknown');
    showError(loginError, 'We couldn’t reach the server. Reload to try again.');
  });
}

all<HTMLAnchorElement>('#login-buttons [data-provider]').forEach((a) => {
  a.addEventListener('click', () => startSignin(a.dataset.provider ?? ''));
});

/* ---- Dev sign-in ---- */
dev.addEventListener('submit', (e) => {
  e.preventDefault();
  const btn = req<HTMLButtonElement>('button', dev), name = devName.value.trim();
  if (!name) return;
  btn.disabled = true;
  startSignin('dev');
  api<{ mfa_required: boolean } | null>('POST', '/auth/dev', { name }).then((res) => {
    btn.disabled = false;
    if (res.status === 204) return go();
    if (res.ok && res.data?.mfa_required) {
      history.replaceState(null, '', location.pathname + location.search + '#2fa');
      return show('2fa');
    }
    /* Refused. A server error keeps the start, like an unreachable server. */
    if (res.status >= 400 && res.status < 500) forgetSignin();
    showError(loginError, errorText(errorCode(res)));
  }, () => {
    btn.disabled = false;
    showError(loginError, 'We couldn’t reach the server. Try again.');
  });
});

/* ---- Second factor ---- */
const twoFaForm = byId<HTMLFormElement>('login-2fa-form');
twoFaForm.addEventListener('submit', (e) => {
  e.preventDefault();
  const btn = req<HTMLButtonElement>('button', twoFaForm);
  const value = code.value.trim();
  if (!value) return;
  btn.disabled = true;
  api('POST', '/auth/2fa', { code: value }).then((res) => {
    btn.disabled = false;
    if (res.ok || res.status === 409 /* not_pending: already fully signed in */) return go();
    const err = errorCode(res);
    countError(err);
    if (res.status === 401) {
      /* Locked out, or the pending session expired: back to the first factor. */
      forgetSignin();
      history.replaceState(null, '', location.pathname + location.search);
      return showProviders(cfg, err || 'not_signed_in');
    }
    showError(twoFaError, errorText(err));
    code.select();
  }, () => {
    btn.disabled = false;
    showError(twoFaError, 'We couldn’t reach the server. Try again.');
  });
});

byId('login-2fa-cancel').addEventListener('click', () => {
  forgetSignin();
  signOut().then(() => {
    history.replaceState(null, '', location.pathname + location.search);
    showError(twoFaError, '');
    showProviders(cfg, null);
  });
});

byId('login-done-signout').addEventListener('click', () => {
  signOut().then(() => { if (cfg) cfg.user = null; showProviders(cfg, null); });
});

start();
