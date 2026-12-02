/* /boards: the signed-in user's boards (owned and shared), a page at a time, last edited
 * first, as a grid of thumbnails or a list. Owners can rename, share (visibility) and
 * delete from each card's ⋯ menu; invites and members stay in the board's own share
 * dialog (/b/{id}#share). Plain JS over the JSON API in crates/server/src/accounts/
 * boards.rs; helpers in auth.js.
 *
 * State lives in the query string (?page=&filter=&q=), so reload and back work; the
 * grid/list choice is remembered in localStorage. */
(function () {
  'use strict';
  var A = window.xttAuth;
  var $ = function (id) { return document.getElementById(id); };
  var body = document.body;
  var PAGE_SIZE = 12;
  var VIEW_KEY = 'xtt:boards-view';
  var store = {
    get: function (k) { try { return localStorage.getItem(k); } catch (e) { return null; } },
    set: function (k, v) { try { localStorage.setItem(k, v); } catch (e) {} }
  };

  var params = new URLSearchParams(location.search);
  var state = {
    page: Math.max(1, parseInt(params.get('page'), 10) || 1),
    filter: ['all', 'owned', 'shared'].indexOf(params.get('filter')) >= 0 ? params.get('filter') : 'all',
    q: (params.get('q') || '').slice(0, 100),
    view: store.get(VIEW_KEY) === 'list' ? 'list' : 'grid'
  };
  var boards = [];        /* the page shown */
  var total = 0;
  var loadSeq = 0;        /* drops answers to superseded loads */

  function toast(msg, kind) {
    var t = document.createElement('div');
    t.className = 'toast';
    t.setAttribute('data-kind', kind || 'info');
    t.textContent = msg;
    var box = $('toasts');
    box.appendChild(t);
    while (box.children.length > 3) box.firstElementChild.remove();
    setTimeout(function () { t.setAttribute('data-leaving', ''); setTimeout(function () { t.remove(); }, 250); }, 2500);
  }

  function toLogin() { location.replace('/login?next=' + encodeURIComponent('/boards')); }

  function failed(what, res) {
    if (res && res.status === 401) return toLogin();
    var why = res && res.data && res.data.error ? ' (' + res.data.error.replace(/_/g, ' ') + ')' : '';
    toast('Couldn’t ' + what + why, 'error');
  }

  function boardUrl(b) { return '/b/' + encodeURIComponent(b.id); }
  function api(b) { return '/api/boards/' + encodeURIComponent(b.id); }

  function el(tag, cls, text) {
    var e = document.createElement(tag);
    if (cls) e.className = cls;
    if (text != null) e.textContent = text;
    return e;
  }

  function icon(id, cls) {
    var s = document.createElementNS('http://www.w3.org/2000/svg', 'svg');
    s.setAttribute('class', 'icon' + (cls ? ' ' + cls : ''));
    s.setAttribute('aria-hidden', 'true');
    var u = document.createElementNS('http://www.w3.org/2000/svg', 'use');
    u.setAttribute('href', '#' + id);
    s.appendChild(u);
    return s;
  }

  /* ---- Thumbnails: the server's SVG, or "No preview yet" (204, 404 or an error) ---- */
  function thumb(b, small) {
    var box = el('span', 'board-thumb' + (small ? ' board-thumb--small' : ''));
    var none = el('span', 'board-thumb-none');
    var sq = document.createElementNS('http://www.w3.org/2000/svg', 'svg');
    sq.setAttribute('viewBox', '0 0 32 32');
    sq.setAttribute('aria-hidden', 'true');
    var u = document.createElementNS('http://www.w3.org/2000/svg', 'use');
    u.setAttribute('href', '#i-squiggle');
    sq.appendChild(u);
    none.appendChild(sq);
    if (!small) none.appendChild(el('span', null, 'No preview yet'));
    box.appendChild(none);
    var img = new Image();
    img.alt = '';
    img.decoding = 'async';
    img.loading = 'lazy';
    img.addEventListener('load', function () { box.dataset.thumb = 'ready'; });
    img.addEventListener('error', function () { box.dataset.thumb = 'none'; img.remove(); });
    /* `v` changes with each edit, so a list loaded later never shows an older preview. */
    img.src = api(b) + '/thumbnail?v=' + b.edited_at;
    box.appendChild(img);
    return box;
  }

  function visIcon(b) { return icon(b.visibility === 'private' ? 'i-lock' : 'i-link', 'board-vis-icon'); }

  function moreButton(b) {
    var btn = el('button', 'icon-btn board-more');
    btn.type = 'button';
    btn.setAttribute('aria-haspopup', 'menu');
    btn.setAttribute('aria-expanded', 'false');
    btn.setAttribute('aria-label', 'Actions for ' + A.boardTitle(b));
    btn.appendChild(icon('i-more'));
    btn.addEventListener('click', function (e) { toggleMenu(b, btn, e.detail === 0); });
    return btn;
  }

  function card(b) {
    var li = el('li', 'board-card');
    li.dataset.boardId = b.id;
    li.dataset.role = b.role;
    var a = el('a', 'board-card-thumb');
    a.href = boardUrl(b);
    a.setAttribute('aria-label', 'Open ' + A.boardTitle(b));
    a.appendChild(thumb(b, false));
    li.appendChild(a);
    var row = el('div', 'board-card-row');
    var text = el('div', 'board-card-text');
    var t = el('a', 'board-card-title', A.boardTitle(b));
    t.href = boardUrl(b);
    t.title = A.boardTitle(b);
    text.appendChild(t);
    var meta = el('div', 'board-meta');
    var vis = el('span', 'board-vis');
    vis.appendChild(visIcon(b));
    vis.appendChild(document.createTextNode(A.visLabel(b.visibility)));
    meta.appendChild(vis);
    meta.appendChild(el('span', 'board-dot', '·')).setAttribute('aria-hidden', 'true');
    meta.appendChild(el('span', null, b.role === 'owner' ? 'Owner' : 'Member'));
    meta.appendChild(el('span', 'board-dot', '·')).setAttribute('aria-hidden', 'true');
    var when = el('span', 'board-edited', A.fmtAgo(b.edited_at));
    when.title = 'Last edited ' + A.fmtWhen(b.edited_at);
    meta.appendChild(when);
    text.appendChild(meta);
    row.appendChild(text);
    row.appendChild(moreButton(b));
    li.appendChild(row);
    return li;
  }

  function tableRow(b) {
    var tr = el('tr', 'board-row');
    tr.dataset.boardId = b.id;
    tr.dataset.role = b.role;
    var name = el('td');
    var a = el('a', 'board-row-link');
    a.href = boardUrl(b);
    a.appendChild(thumb(b, true));
    var text = el('span', 'board-row-text');
    text.appendChild(el('span', 'board-row-title', A.boardTitle(b)));
    text.appendChild(el('span', 'board-row-sub show-sm',
      A.visLabel(b.visibility) + ' · ' + A.roleLabel(b.role) + ' · ' + A.fmtAgo(b.edited_at)));
    a.appendChild(text);
    name.appendChild(a);
    tr.appendChild(name);
    var access = el('td', 'hide-sm col-access');
    var vis = el('span', 'board-vis');
    vis.appendChild(visIcon(b));
    vis.appendChild(document.createTextNode(A.visLabel(b.visibility)));
    access.appendChild(vis);
    tr.appendChild(access);
    tr.appendChild(el('td', 'hide-sm col-role', A.roleLabel(b.role)));
    tr.appendChild(el('td', 'hide-sm col-edited', A.fmtWhen(b.edited_at)));
    var act = el('td', 'col-actions');
    act.appendChild(moreButton(b));
    tr.appendChild(act);
    return tr;
  }

  /* 1 … 4 5 6 … 20: the first, the last, and two around the current page. */
  function pageList(cur, count) {
    var out = [];
    for (var n = 1; n <= count; n++) {
      if (n === 1 || n === count || Math.abs(n - cur) <= 1 || (count <= 7)) out.push(n);
      else if (out[out.length - 1] !== '…') out.push('…');
    }
    return out;
  }

  function renderPager() {
    var count = Math.max(1, Math.ceil(total / PAGE_SIZE));
    var pager = $('boards-pager');
    pager.hidden = total <= PAGE_SIZE;
    if (pager.hidden) return;
    var from = (state.page - 1) * PAGE_SIZE + 1, to = Math.min(state.page * PAGE_SIZE, total);
    $('boards-range').textContent = from + '–' + to + ' of ' + total + ' boards';
    $('boards-page-of').textContent = 'Page ' + state.page + ' of ' + count;
    $('boards-prev').disabled = state.page <= 1;
    $('boards-next').disabled = state.page >= count;
    var pages = $('boards-pages');
    pages.textContent = '';
    pageList(state.page, count).forEach(function (n) {
      if (n === '…') { pages.appendChild(el('span', 'boards-gap', '…')).setAttribute('aria-hidden', 'true'); return; }
      var b = el('button', 'icon-btn boards-pg', String(n));
      b.type = 'button';
      b.setAttribute('aria-label', 'Page ' + n);
      if (n === state.page) b.setAttribute('aria-current', 'page');
      b.addEventListener('click', function () { go({ page: n }); });
      pages.appendChild(b);
    });
  }

  function render() {
    closeMenu();
    var grid = $('boards-grid'), rows = $('boards-rows');
    grid.textContent = '';
    rows.textContent = '';
    boards.forEach(function (b) {
      grid.appendChild(card(b));
      rows.appendChild(tableRow(b));
    });
    var filtered = state.filter !== 'all' || state.q;
    $('boards-empty-h').textContent = filtered ? 'No boards found' : 'No boards yet';
    $('boards-empty-msg').textContent = filtered
      ? 'No boards match your search and filters.'
      : 'Boards you create, and boards you join through an invite link, show up here.';
    $('boards-empty-clear').hidden = !filtered;
    $('boards-empty-new').hidden = !!filtered;
    renderPager();
  }

  function setStatus(s) { body.dataset.status = s; }

  function syncControls() {
    body.dataset.view = state.view;
    document.querySelectorAll('#boards-filter [data-filter]').forEach(function (b) {
      b.setAttribute('aria-checked', String(b.dataset.filter === state.filter));
    });
    document.querySelectorAll('#boards-view [data-view]').forEach(function (b) {
      b.setAttribute('aria-checked', String(b.dataset.view === state.view));
    });
    var s = $('boards-search');
    if (s.value !== state.q && document.activeElement !== s) s.value = state.q;
  }

  function writeUrl() {
    var p = new URLSearchParams();
    if (state.page > 1) p.set('page', state.page);
    if (state.filter !== 'all') p.set('filter', state.filter);
    if (state.q) p.set('q', state.q);
    var qs = p.toString();
    history.replaceState(null, '', '/boards' + (qs ? '?' + qs : ''));
  }

  function load(opts) {
    opts = opts || {};
    var seq = ++loadSeq;
    /* Keep the current page on screen while a page change loads; show the skeleton only
     * on first load or after an error. */
    if (!boards.length || body.dataset.status === 'error' || body.dataset.status === 'loading') setStatus('loading');
    var p = new URLSearchParams({ page: state.page, limit: PAGE_SIZE });
    if (state.filter !== 'all') p.set('filter', state.filter);
    if (state.q) p.set('q', state.q);
    return A.api('GET', '/api/boards?' + p).then(function (res) {
      if (seq !== loadSeq) return;
      if (res.status === 401) return toLogin();
      if (!res.ok) { setStatus('error'); return; }
      total = res.data.total;
      var count = Math.max(1, Math.ceil(total / PAGE_SIZE));
      if (state.page > count) { state.page = count; writeUrl(); return load(opts); }
      boards = res.data.boards;
      render();
      setStatus(boards.length ? 'ready' : 'empty');
      if (opts.scroll) window.scrollTo({ top: 0 });
    }, function () {
      if (seq === loadSeq) setStatus('error');
    });
  }

  function go(change) {
    Object.keys(change).forEach(function (k) { state[k] = change[k]; });
    syncControls();
    writeUrl();
    load({ scroll: 'page' in change });
  }

  /* ---- Controls ---- */
  function radioKeys(group, pick) {
    group.addEventListener('keydown', function (e) {
      var keys = { ArrowLeft: -1, ArrowUp: -1, ArrowRight: 1, ArrowDown: 1 };
      if (!(e.key in keys)) return;
      var bs = Array.prototype.slice.call(group.querySelectorAll('[role=radio]'));
      var i = bs.indexOf(document.activeElement);
      var n = bs[(i + keys[e.key] + bs.length) % bs.length];
      n.focus(); pick(n); e.preventDefault();
    });
  }

  function pickFilter(b) { if (b.dataset.filter !== state.filter) go({ filter: b.dataset.filter, page: 1 }); }
  document.querySelectorAll('#boards-filter [data-filter]').forEach(function (b) {
    b.addEventListener('click', function () { pickFilter(b); });
  });
  radioKeys($('boards-filter'), pickFilter);

  function pickView(b) {
    if (b.dataset.view === state.view) return;
    state.view = b.dataset.view;
    store.set(VIEW_KEY, state.view);
    closeMenu();
    syncControls();
  }
  document.querySelectorAll('#boards-view [data-view]').forEach(function (b) {
    b.addEventListener('click', function () { pickView(b); });
  });
  radioKeys($('boards-view'), pickView);

  var searchTimer = 0;
  $('boards-search').addEventListener('input', function () {
    var v = this.value.trim().slice(0, 100);
    clearTimeout(searchTimer);
    searchTimer = setTimeout(function () { if (v !== state.q) go({ q: v, page: 1 }); }, 250);
  });

  $('boards-prev').addEventListener('click', function () { if (state.page > 1) go({ page: state.page - 1 }); });
  $('boards-next').addEventListener('click', function () { go({ page: state.page + 1 }); });
  $('boards-retry').addEventListener('click', function () { load(); });
  $('boards-empty-clear').addEventListener('click', function () {
    $('boards-search').value = '';
    go({ q: '', filter: 'all', page: 1 });
  });

  /* ---- Card menu: one element, placed under the ⋯ button that opened it ---- */
  var menu = $('board-menu');
  var menuBoard = null, menuBtn = null;

  function menuItems() {
    return Array.prototype.slice.call(menu.querySelectorAll('[role=menuitem]')).filter(function (i) { return !i.hidden; });
  }

  function closeMenu(focusBtn) {
    if (menu.hidden) return;
    menu.hidden = true;
    if (menuBtn) {
      menuBtn.setAttribute('aria-expanded', 'false');
      if (focusBtn) menuBtn.focus();
    }
    menuBoard = menuBtn = null;
  }

  function toggleMenu(b, btn, keyboard) {
    if (!menu.hidden && menuBtn === btn) { closeMenu(); return; }
    closeMenu();
    menuBoard = b;
    menuBtn = btn;
    var owner = b.role === 'owner';
    menu.querySelectorAll('[data-owner-only]').forEach(function (i) { i.hidden = !owner; });
    menu.querySelector('[data-member-only]').hidden = owner;
    menu.querySelector('.menu-sep').hidden = false;
    menu.querySelector('[data-board-action="open-tab"]').href = boardUrl(b);
    menu.setAttribute('aria-label', 'Actions for ' + A.boardTitle(b));
    menu.hidden = false;
    btn.setAttribute('aria-expanded', 'true');
    place(btn);
    if (keyboard) menuItems()[0].focus();
  }

  /* Below the button, right-aligned; above it if it would run off the bottom. */
  function place(btn) {
    var r = btn.getBoundingClientRect();
    var w = menu.offsetWidth, h = menu.offsetHeight;
    var left = Math.min(Math.max(8, r.right - w + 6), document.documentElement.clientWidth - w - 8);
    var top = r.bottom + 4;
    if (top + h > window.innerHeight - 8 && r.top - h - 4 > 8) top = r.top - h - 4;
    menu.style.left = (left + window.scrollX) + 'px';
    menu.style.top = (top + window.scrollY) + 'px';
  }

  document.addEventListener('pointerdown', function (e) {
    if (!menu.hidden && !menu.contains(e.target) && !(menuBtn && menuBtn.contains(e.target))) closeMenu();
  }, true);
  window.addEventListener('resize', function () { closeMenu(); });

  menu.addEventListener('keydown', function (e) {
    if (e.key === 'Escape') { closeMenu(true); e.preventDefault(); return; }
    if (e.key === 'Tab') { closeMenu(); return; }
    if (['ArrowDown', 'ArrowUp', 'Home', 'End'].indexOf(e.key) < 0) return;
    var bs = menuItems(), i = bs.indexOf(document.activeElement);
    var n = e.key === 'Home' ? 0 : e.key === 'End' ? bs.length - 1 : (i + (e.key === 'ArrowDown' ? 1 : -1) + bs.length) % bs.length;
    bs[n].focus(); e.preventDefault();
  });
  document.addEventListener('keydown', function (e) {
    if (e.key === 'Escape' && !menu.hidden) closeMenu(true);
  });

  menu.addEventListener('click', function (e) {
    var item = e.target.closest('[data-board-action]');
    if (!item || !menuBoard) return;
    var b = menuBoard, action = item.dataset.boardAction;
    if (action === 'open-tab') { closeMenu(); return; /* the link opens it */ }
    var btn = menuBtn;
    closeMenu();
    if (action === 'copy-link') copy(location.origin + boardUrl(b));
    if (action === 'rename') openRename(b, btn);
    if (action === 'share') openShare(b, btn);
    if (action === 'delete') openDelete(b, btn);
  });

  function copy(text, input) {
    var done = function () { toast('Link copied', 'success'); };
    var fallback = function () {
      if (!input) { toast('Couldn’t copy the link', 'error'); return; }
      input.focus(); input.select();
      try { document.execCommand('copy'); done(); } catch (e) { toast('Press Ctrl+C to copy', 'info'); }
    };
    if (navigator.clipboard && window.isSecureContext) navigator.clipboard.writeText(text).then(done, fallback);
    else fallback();
  }

  /* ---- Dialogs ---- */
  var returnFocus = null;
  function openDialog(d, from) {
    returnFocus = from || null;
    d.showModal();
  }
  document.querySelectorAll('dialog').forEach(function (d) {
    d.addEventListener('click', function (e) {
      if (e.target === d || e.target.closest('[data-close]')) d.close();
    });
    d.addEventListener('close', function () {
      if (returnFocus && document.contains(returnFocus)) returnFocus.focus();
      returnFocus = null;
    });
  });

  /* Replace `b` in the page's list with `next` and re-render (keeps the menu target fresh). */
  function update(b, change) {
    Object.keys(change).forEach(function (k) { b[k] = change[k]; });
    render();
  }

  /* Rename */
  var renaming = null;
  function openRename(b, from) {
    renaming = b;
    var input = $('rename-input');
    input.value = b.title || '';
    openDialog($('rename-dialog'), from);
    input.focus(); input.select();
  }
  $('rename-form').addEventListener('submit', function (e) {
    e.preventDefault();
    var b = renaming, input = $('rename-input'), save = this.querySelector('[type=submit]');
    if (!b) return;
    var title = input.value.trim();
    if ((b.title || '') === title) { $('rename-dialog').close(); return; }
    save.disabled = true;
    A.api('PATCH', api(b), { title: title }).then(function (res) {
      save.disabled = false;
      if (!res.ok) return failed('rename the board', res);
      $('rename-dialog').close();
      update(b, { title: res.data.title });
      toast('Board renamed', 'success');
    }, function () { save.disabled = false; failed('rename the board'); });
  });

  /* Share: link, visibility, and a pointer to the board's own dialog for the rest */
  var sharing = null;
  function setVisibility(v) {
    document.querySelectorAll('#share-access [data-visibility]').forEach(function (b) {
      b.setAttribute('aria-checked', String(b.dataset.visibility === v));
    });
  }
  function openShare(b, from) {
    sharing = b;
    $('share-title').textContent = 'Share “' + A.boardTitle(b) + '”';
    $('share-url').value = location.origin + boardUrl(b);
    $('share-manage').href = boardUrl(b) + '#share';
    $('share-counts').textContent = '';
    setVisibility(b.visibility);
    openDialog($('boards-share-dialog'), from);
    $('share-url').select();
    Promise.all([A.api('GET', api(b) + '/members'), A.api('GET', api(b) + '/invites')]).then(function (r) {
      if (sharing !== b || !r[0].ok || !r[1].ok) return;
      var m = r[0].data.members.length, i = r[1].data.invites.length;
      $('share-counts').textContent = m + (m === 1 ? ' member' : ' members') + ' · ' +
        i + (i === 1 ? ' active invite link.' : ' active invite links.');
    }, function () {});
  }
  $('share-copy').addEventListener('click', function () { copy($('share-url').value, $('share-url')); });
  function pickVisibility(btn) {
    var b = sharing, v = btn.dataset.visibility;
    if (!b || v === b.visibility) return;
    var prev = b.visibility;
    setVisibility(v);
    A.api('PATCH', api(b), { visibility: v }).then(function (res) {
      if (!res.ok) { setVisibility(prev); return failed('change access', res); }
      update(b, { visibility: res.data.visibility });
      toast(v === 'private' ? 'Board is now private' : 'Anyone with the link can open this board', 'success');
    }, function () { setVisibility(prev); failed('change access'); });
  }
  document.querySelectorAll('#share-access [data-visibility]').forEach(function (btn) {
    btn.addEventListener('click', function () { pickVisibility(btn); });
  });
  radioKeys($('share-access'), pickVisibility);
  $('boards-share-dialog').addEventListener('close', function () { sharing = null; });

  /* Delete */
  var deleting = null;
  function openDelete(b, from) {
    deleting = b;
    $('delete-title').textContent = 'Delete “' + A.boardTitle(b) + '”?';
    openDialog($('delete-dialog'), from);
    $('delete-dialog').querySelector('[data-close].btn').focus();
  }
  $('delete-confirm').addEventListener('click', function () {
    var b = deleting, btn = this;
    if (!b) return;
    btn.disabled = true;
    A.api('DELETE', api(b)).then(function (res) {
      btn.disabled = false;
      if (!res.ok) return failed('delete the board', res);
      returnFocus = null;
      $('delete-dialog').close();
      toast('“' + A.boardTitle(b) + '” deleted', 'success');
      load().then(function () { $('boards-search').focus({ preventScroll: true }); });
    }, function () { btn.disabled = false; failed('delete the board'); });
  });
  $('delete-dialog').addEventListener('close', function () { deleting = null; });

  /* ---- Start ---- */
  syncControls();
  load();
})();
