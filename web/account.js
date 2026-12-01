/* Board page account UI: the top-right account chip, and board management in
 * #share-dialog (owner only): visibility, invite links, members, delete. Plain JS over the
 * JSON API in crates/server/src/accounts/ (helpers in web/auth.js); it never touches canvas
 * state, so it stays out of the wasm client. Non-owners see the share dialog unchanged
 * apart from the description line. */

/* ---- Account chip: "Sign in" when signed out, else an avatar menu ---- */
(function () {
  'use strict';
  var A = window.xttAuth;
  var $ = function (id) { return document.getElementById(id); };
  var root = $('account'), btn = $('account-btn'), menu = $('account-menu');
  if (!root || !A) return;

  function items() { return Array.prototype.slice.call(menu.querySelectorAll('[role=menuitem]')); }

  function setOpen(open, focusFirst) {
    menu.hidden = !open;
    btn.setAttribute('aria-expanded', String(open));
    if (open && focusFirst) items()[0].focus();
  }

  function render(user) {
    root.dataset.state = user ? 'signed-in' : 'signed-out';
    $('account-signin').hidden = !!user;
    btn.hidden = !user;
    if (!user) { setOpen(false); return; }
    $('account-initials').textContent = A.initials(user.display_name);
    $('account-name').textContent = user.display_name;
    $('account-email').textContent = user.email || '';
    $('account-email').hidden = !user.email;
    btn.title = user.display_name + ' — account';
    btn.setAttribute('aria-label', 'Account: ' + user.display_name);
  }

  /* Sign-in comes back to this board. */
  var signin = $('account-signin');
  if (/^\/b\/[^/]+$/.test(location.pathname)) {
    signin.href = '/login?next=' + encodeURIComponent(location.pathname);
  }

  A.api('GET', '/api/auth/config').then(function (res) {
    render(res.ok && res.data ? res.data.user : null);
  }, function () { render(null); });

  btn.addEventListener('click', function (e) {
    setOpen(menu.hidden, e.detail === 0 /* keyboard */);
  });
  document.addEventListener('pointerdown', function (e) {
    if (!menu.hidden && !root.contains(e.target)) setOpen(false);
  }, true);

  /* Arrow keys move between items; Escape closes. Keys stay out of the canvas shortcuts. */
  root.addEventListener('keydown', function (e) {
    if (menu.hidden) {
      if (e.target === btn && (e.key === 'ArrowDown' || e.key === 'Enter' || e.key === ' ')) {
        e.preventDefault(); e.stopPropagation(); setOpen(true, true);
      }
      return;
    }
    if (e.key === 'Escape') { setOpen(false); btn.focus(); e.preventDefault(); e.stopPropagation(); return; }
    if (e.key === 'Tab') { setOpen(false); return; }
    if (['ArrowDown', 'ArrowUp', 'Home', 'End'].indexOf(e.key) < 0) return;
    var bs = items(), i = bs.indexOf(document.activeElement);
    var n = e.key === 'Home' ? 0 : e.key === 'End' ? bs.length - 1 : (i + (e.key === 'ArrowDown' ? 1 : -1) + bs.length) % bs.length;
    bs[n].focus(); e.preventDefault(); e.stopPropagation();
  });

  menu.querySelector('[data-account-item="sign-out"]').addEventListener('click', function () {
    setOpen(false);
    /* Reload: the board's access (and this tab's socket) depends on who is signed in. */
    A.signOut().then(function () { location.reload(); }, function () {
      if (window.xtt && window.xtt.toast) window.xtt.toast('Couldn’t sign out. Try again.', 'error');
    });
  });
})();

/* ---- Share dialog: owner controls ---- */
(function () {
  'use strict';
  var $ = function (s, r) { return (r || document).querySelector(s); };
  var dialog = $('#share-dialog');
  var owner = $('#share-owner');
  if (!dialog || !owner || !window.xttAuth) return;
  var api = window.xttAuth.api;

  var DESC_PUBLIC = 'Anyone with the link can view and edit. Changes sync live.';
  var DESC_PRIVATE = 'Only the owner and members can open this board. Changes sync live.';

  function toast(msg, kind) { if (window.xtt && window.xtt.toast) window.xtt.toast(msg, kind); }

  function boardId() {
    var m = /^\/b\/([^/]+)$/.exec(location.pathname);
    return m ? decodeURIComponent(m[1]) : null;
  }

  function failed(what, res) {
    var why = res && res.data && res.data.error ? ' (' + res.data.error.replace(/_/g, ' ') + ')' : '';
    toast('Couldn’t ' + what + why, 'error');
  }

  function base(id) { return '/api/boards/' + encodeURIComponent(id); }

  function fmtDate(secs) {
    return new Date(secs * 1000).toLocaleDateString(undefined, { month: 'short', day: 'numeric' });
  }

  function copy(text, input) {
    var done = function () { toast('Link copied', 'success'); };
    var fallback = function () {
      input.focus(); input.select();
      try { document.execCommand('copy'); done(); } catch (e) { toast('Press Ctrl+C to copy', 'info'); }
    };
    if (navigator.clipboard && window.isSecureContext) navigator.clipboard.writeText(text).then(done, fallback);
    else fallback();
  }

  /* ---- Rendering ---- */
  var current = null; /* board id the owner section was loaded for */

  function setVisibility(v) {
    owner.querySelectorAll('[data-visibility]').forEach(function (b) {
      b.setAttribute('aria-checked', String(b.dataset.visibility === v));
    });
    $('#share-desc').textContent = v === 'private' ? DESC_PRIVATE : DESC_PUBLIC;
  }

  function iconButton(icon, label) {
    var b = document.createElement('button');
    b.type = 'button';
    b.className = 'icon-btn';
    b.setAttribute('aria-label', label);
    b.title = label;
    b.innerHTML = '<svg class="icon"><use href="#' + icon + '"/></svg>';
    return b;
  }

  function row(main, sub, button) {
    var li = document.createElement('li');
    li.className = 'share-item';
    var text = document.createElement('div');
    text.className = 'share-item-text';
    var m = document.createElement('span');
    m.className = 'share-item-main';
    m.textContent = main;
    text.appendChild(m);
    if (sub) {
      var s = document.createElement('span');
      s.className = 'share-item-sub';
      s.textContent = sub;
      text.appendChild(s);
    }
    li.appendChild(text);
    if (button) li.appendChild(button);
    return li;
  }

  function renderMembers(id, data) {
    var list = $('#share-members');
    list.textContent = '';
    list.appendChild(row(data.owner.display_name, 'Owner (you)', null));
    data.members.forEach(function (m) {
      var b = iconButton('i-close', 'Remove ' + m.display_name);
      b.addEventListener('click', function () {
        b.disabled = true;
        api('DELETE', base(id) + '/members/' + m.id).then(function (res) {
          if (res.ok || res.status === 404) { toast(m.display_name + ' removed', 'success'); loadMembers(id); }
          else { b.disabled = false; failed('remove ' + m.display_name, res); }
        }, function () { b.disabled = false; failed('remove ' + m.display_name); });
      });
      list.appendChild(row(m.display_name, 'Member since ' + fmtDate(m.added_at), b));
    });
    if (!data.members.length) {
      var li = document.createElement('li');
      li.className = 'share-empty';
      li.textContent = 'No members yet. Send someone an invite link.';
      list.appendChild(li);
    }
  }

  function renderInvites(id, invites) {
    var list = $('#share-invites');
    list.textContent = '';
    invites.forEach(function (inv) {
      var b = iconButton('i-close', 'Revoke invite link');
      b.addEventListener('click', function () {
        b.disabled = true;
        api('DELETE', base(id) + '/invites/' + inv.id).then(function (res) {
          if (res.ok || res.status === 404) {
            if ($('#share-invite-new').dataset.invite === inv.id) $('#share-invite-new').hidden = true;
            toast('Invite link revoked', 'success');
            loadInvites(id);
          } else { b.disabled = false; failed('revoke the link', res); }
        }, function () { b.disabled = false; failed('revoke the link'); });
      });
      list.appendChild(row('Invite link', 'Created ' + fmtDate(inv.created_at) + ' · expires ' + fmtDate(inv.expires_at), b));
    });
  }

  function loadMembers(id) {
    return api('GET', base(id) + '/members').then(function (res) {
      if (res.ok && current === id) renderMembers(id, res.data);
    });
  }

  function loadInvites(id) {
    return api('GET', base(id) + '/invites').then(function (res) {
      if (res.ok && current === id) renderInvites(id, res.data.invites);
    });
  }

  /* Called whenever the dialog opens: owners get the management section. */
  function refresh() {
    var id = boardId();
    owner.hidden = true;
    current = null;
    $('#share-invite-new').hidden = true;
    $('#share-desc').textContent = DESC_PUBLIC;
    if (!id) return;
    api('GET', base(id)).then(function (res) {
      if (!res.ok || !dialog.open || boardId() !== id) return;
      setVisibility(res.data.visibility);
      if (res.data.role !== 'owner') return;
      current = id;
      owner.hidden = false;
      loadMembers(id);
      loadInvites(id);
    }, function () { /* offline: leave the plain dialog */ });
  }

  new MutationObserver(function () { if (dialog.open) refresh(); })
    .observe(dialog, { attributes: true, attributeFilter: ['open'] });

  /* ---- Owner actions ---- */
  owner.querySelectorAll('[data-visibility]').forEach(function (b) {
    b.addEventListener('click', function () {
      var id = current, v = b.dataset.visibility;
      if (!id || b.getAttribute('aria-checked') === 'true') return;
      var prev = v === 'private' ? 'public' : 'private';
      setVisibility(v);
      api('PATCH', base(id), { visibility: v }).then(function (res) {
        if (res.ok) toast(v === 'private' ? 'Board is now private' : 'Anyone with the link can open this board', 'success');
        else { setVisibility(prev); failed('change access', res); }
      }, function () { setVisibility(prev); failed('change access'); });
    });
  });

  /* Arrow keys move between the two radios (radiogroup pattern). */
  $('.segmented', owner).addEventListener('keydown', function (e) {
    if (['ArrowLeft', 'ArrowRight', 'ArrowUp', 'ArrowDown'].indexOf(e.key) < 0) return;
    var bs = Array.prototype.slice.call(this.querySelectorAll('[role=radio]'));
    var i = bs.indexOf(document.activeElement);
    var n = bs[(i + 1) % bs.length];
    n.focus(); n.click(); e.preventDefault();
  });

  $('#share-invite-create').addEventListener('click', function () {
    var id = current, btn = this;
    if (!id) return;
    btn.disabled = true;
    api('POST', base(id) + '/invites').then(function (res) {
      btn.disabled = false;
      if (!res.ok) return failed('create an invite link', res);
      var box = $('#share-invite-new'), input = $('#share-invite-url');
      input.value = location.origin + res.data.url;
      box.dataset.invite = res.data.id;
      box.hidden = false;
      input.focus(); input.select();
      loadInvites(id);
    }, function () { btn.disabled = false; failed('create an invite link'); });
  });

  $('#share-invite-copy').addEventListener('click', function () {
    var input = $('#share-invite-url');
    copy(input.value, input);
  });

  $('#share-delete').addEventListener('click', function () {
    var id = current, btn = this;
    if (!id) return;
    if (!confirm('Delete this board for everyone? Its drawings, members and invite links are removed. This can’t be undone.')) return;
    btn.disabled = true;
    api('DELETE', base(id)).then(function (res) {
      if (res.ok) { location.href = '/'; return; }
      btn.disabled = false;
      failed('delete the board', res);
    }, function () { btn.disabled = false; failed('delete the board'); });
  });
})();
