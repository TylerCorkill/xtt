/* Board management in #share-dialog (owner only): visibility, invite links, members,
 * delete. Plain JS over the JSON API in crates/server/src/accounts/boards.rs; it never
 * touches canvas state, so it stays out of the wasm client. Non-owners see the dialog
 * unchanged apart from the description line. */
(function () {
  'use strict';
  var $ = function (s, r) { return (r || document).querySelector(s); };
  var dialog = $('#share-dialog');
  var owner = $('#share-owner');
  if (!dialog || !owner) return;

  var DESC_PUBLIC = 'Anyone with the link can view and edit. Changes sync live.';
  var DESC_PRIVATE = 'Only the owner and members can open this board. Changes sync live.';

  function toast(msg, kind) { if (window.xtt && window.xtt.toast) window.xtt.toast(msg, kind); }

  function boardId() {
    var m = /^\/b\/([^/]+)$/.exec(location.pathname);
    return m ? decodeURIComponent(m[1]) : null;
  }

  /* fetch → {ok, status, data}. Same-origin requests carry the session cookie, and
   * non-GET ones an Origin header, which the server's CSRF check requires. */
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
