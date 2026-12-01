/* /login: provider buttons, dev sign-in, and the #2fa code step. `next` (a board, an
 * invite or /account) is passed through every path back to where the user started. */
(function () {
  'use strict';
  var A = window.xttAuth;
  var $ = function (id) { return document.getElementById(id); };
  var params = new URLSearchParams(location.search);
  var next = A.safeNext(params.get('next'));

  function show(step) {
    document.body.dataset.step = step;
    ['providers', '2fa', 'done'].forEach(function (s) { $('login-' + s).hidden = s !== step; });
    var focus = step === '2fa' ? $('login-2fa-code') : null;
    if (focus) focus.focus();
  }

  function showError(el, msg) {
    el.textContent = msg || '';
    el.hidden = !msg;
  }

  function go() { location.replace(next); }

  function withNext(url) {
    return next === '/' ? url : url + (url.indexOf('?') < 0 ? '?' : '&') + 'next=' + encodeURIComponent(next);
  }

  function showProviders(cfg, error) {
    var enabled = (cfg && cfg.enabled_providers) || [];
    var any = false;
    document.querySelectorAll('#login-buttons [data-provider]').forEach(function (a) {
      var on = enabled.indexOf(a.dataset.provider) >= 0;
      a.hidden = !on;
      a.href = withNext('/auth/' + a.dataset.provider + '/start');
      any = any || on;
    });
    var dev = enabled.indexOf('dev') >= 0;
    $('login-dev').hidden = !dev;
    $('login-dev').classList.toggle('auth-dev--alone', !any);
    $('login-none').hidden = any || dev || !cfg;
    showError($('login-error'), error ? A.errorText(error) : '');
    show('providers');
    if (dev && !any) $('login-dev-name').focus();
  }

  var cfg = null;

  function start() {
    var error = A.takeHashError();
    var wants2fa = location.hash === '#2fa';
    A.api('GET', '/api/auth/config').then(function (res) {
      cfg = res.ok ? res.data : null;
      if (!cfg) return showProviders(null, 'unknown');
      if (cfg.mfa_pending && !error) return show('2fa');
      if (wants2fa) history.replaceState(null, '', location.pathname + location.search);
      if (cfg.user && !error) {
        /* Already signed in: carry on to where the user was going, if anywhere. */
        if (params.has('next')) return go();
        $('login-done-name').textContent = cfg.user.display_name;
        $('login-done-continue').href = next;
        return show('done');
      }
      /* `#2fa` without a pending session: it expired, or was used up. */
      showProviders(cfg, error || (wants2fa ? 'not_signed_in' : null));
    }, function () {
      showProviders(null, 'unknown');
      showError($('login-error'), 'We couldn’t reach the server. Reload to try again.');
    });
  }

  /* ---- Dev sign-in ---- */
  $('login-dev').addEventListener('submit', function (e) {
    e.preventDefault();
    var btn = this.querySelector('button'), name = $('login-dev-name').value.trim();
    if (!name) return;
    btn.disabled = true;
    A.api('POST', '/auth/dev', { name: name }).then(function (res) {
      btn.disabled = false;
      if (res.status === 204) return go();
      if (res.ok && res.data && res.data.mfa_required) {
        history.replaceState(null, '', location.pathname + location.search + '#2fa');
        return show('2fa');
      }
      showError($('login-error'), A.errorText(res.data && res.data.error));
    }, function () {
      btn.disabled = false;
      showError($('login-error'), 'We couldn’t reach the server. Try again.');
    });
  });

  /* ---- Second factor ---- */
  $('login-2fa-form').addEventListener('submit', function (e) {
    e.preventDefault();
    var btn = this.querySelector('button'), input = $('login-2fa-code');
    var code = input.value.trim();
    if (!code) return;
    btn.disabled = true;
    A.api('POST', '/auth/2fa', { code: code }).then(function (res) {
      btn.disabled = false;
      if (res.ok || res.status === 409 /* not_pending: already fully signed in */) return go();
      var err = res.data && res.data.error;
      if (res.status === 401) {
        /* Locked out, or the pending session expired: back to the first factor. */
        history.replaceState(null, '', location.pathname + location.search);
        return showProviders(cfg, err || 'not_signed_in');
      }
      showError($('login-2fa-error'), A.errorText(err));
      input.select();
    }, function () {
      btn.disabled = false;
      showError($('login-2fa-error'), 'We couldn’t reach the server. Try again.');
    });
  });

  $('login-2fa-cancel').addEventListener('click', function () {
    A.signOut().then(function () {
      history.replaceState(null, '', location.pathname + location.search);
      showError($('login-2fa-error'), '');
      showProviders(cfg, null);
    });
  });

  $('login-done-signout').addEventListener('click', function () {
    A.signOut().then(function () { cfg && (cfg.user = null); showProviders(cfg, null); });
  });

  start();
})();
