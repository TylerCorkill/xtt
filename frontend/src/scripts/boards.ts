/* /boards: the signed-in user's boards (owned and shared), a page at a time, last edited
 * first, as a grid of thumbnails or a list. Owners can rename, share (visibility) and
 * delete from each card's ⋯ menu; invites and members stay in the board's own share
 * dialog (/b/{id}#share). Plain DOM over the JSON API in crates/server/src/accounts/
 * boards.rs; helpers in auth.ts.
 *
 * State lives in the query string (?page=&filter=&q=), so reload and back work; the
 * grid/list choice is remembered in localStorage. */
import { track } from './analytics';
import {
  api as call, boardTitle, errorCode, fmtAgo, fmtWhen, roleLabel, visLabel,
  type ApiResult, type BoardPage, type BoardPatch, type BoardSummary, type Invite, type Members, type Visibility,
} from './auth';
import { all, byId, copyText, req, store, toast } from './dom';

type Filter = 'all' | 'owned' | 'shared';
type View = 'grid' | 'list';
interface State { page: number; filter: Filter; q: string; view: View }

const body = document.body;
const PAGE_SIZE = 12;
const VIEW_KEY = 'xtt:boards-view';
const FILTERS: readonly string[] = ['all', 'owned', 'shared'];

const params = new URLSearchParams(location.search);
const state: State = {
  page: Math.max(1, parseInt(params.get('page') ?? '', 10) || 1),
  filter: FILTERS.includes(params.get('filter') ?? '') ? params.get('filter') as Filter : 'all',
  q: (params.get('q') || '').slice(0, 100),
  view: store.get(VIEW_KEY) === 'list' ? 'list' : 'grid',
};
let boards: BoardSummary[] = []; /* the page shown */
let total = 0;
let loadSeq = 0; /* drops answers to superseded loads */

function toLogin() { location.replace('/login?next=' + encodeURIComponent('/boards')); }

function failed(what: string, res?: ApiResult<unknown>) {
  if (res && res.status === 401) return toLogin();
  const code = errorCode(res);
  toast('Couldn’t ' + what + (code ? ' (' + code.replace(/_/g, ' ') + ')' : ''), 'error');
}

const boardUrl = (b: BoardSummary) => '/b/' + encodeURIComponent(b.id);
const api = (b: BoardSummary) => '/api/boards/' + encodeURIComponent(b.id);

function el<K extends keyof HTMLElementTagNameMap>(tag: K, cls?: string | null, text?: string | null): HTMLElementTagNameMap[K] {
  const e = document.createElement(tag);
  if (cls) e.className = cls;
  if (text != null) e.textContent = text;
  return e;
}

const SVG = 'http://www.w3.org/2000/svg';
function icon(id: string, cls?: string) {
  const s = document.createElementNS(SVG, 'svg');
  s.setAttribute('class', 'icon' + (cls ? ' ' + cls : ''));
  s.setAttribute('aria-hidden', 'true');
  const u = document.createElementNS(SVG, 'use');
  u.setAttribute('href', '#' + id);
  s.appendChild(u);
  return s;
}

/* ---- Thumbnails: the server's SVG, or "No preview yet" (204, 404 or an error) ---- */
function thumb(b: BoardSummary, small: boolean) {
  const box = el('span', 'board-thumb' + (small ? ' board-thumb--small' : ''));
  const none = el('span', 'board-thumb-none');
  const sq = document.createElementNS(SVG, 'svg');
  sq.setAttribute('viewBox', '0 0 32 32');
  sq.setAttribute('aria-hidden', 'true');
  const u = document.createElementNS(SVG, 'use');
  u.setAttribute('href', '#i-squiggle');
  sq.appendChild(u);
  none.appendChild(sq);
  if (!small) none.appendChild(el('span', null, 'No preview yet'));
  box.appendChild(none);
  const img = new Image();
  img.alt = '';
  img.decoding = 'async';
  img.loading = 'lazy';
  img.addEventListener('load', () => { box.dataset.thumb = 'ready'; });
  img.addEventListener('error', () => { box.dataset.thumb = 'none'; img.remove(); });
  /* `v` changes with each edit, so a list loaded later never shows an older preview. */
  img.src = api(b) + '/thumbnail?v=' + b.edited_at;
  box.appendChild(img);
  return box;
}

const visIcon = (b: BoardSummary) => icon(b.visibility === 'private' ? 'i-lock' : 'i-link', 'board-vis-icon');

function moreButton(b: BoardSummary) {
  const btn = el('button', 'icon-btn board-more');
  btn.type = 'button';
  btn.setAttribute('aria-haspopup', 'menu');
  btn.setAttribute('aria-expanded', 'false');
  btn.setAttribute('aria-label', 'Actions for ' + boardTitle(b));
  btn.appendChild(icon('i-more'));
  btn.addEventListener('click', (e) => toggleMenu(b, btn, e.detail === 0));
  return btn;
}

function dot() {
  const d = el('span', 'board-dot', '·');
  d.setAttribute('aria-hidden', 'true');
  return d;
}

function card(b: BoardSummary) {
  const li = el('li', 'board-card');
  li.dataset.boardId = b.id;
  li.dataset.role = b.role;
  const a = el('a', 'board-card-thumb');
  a.href = boardUrl(b);
  a.setAttribute('aria-label', 'Open ' + boardTitle(b));
  a.appendChild(thumb(b, false));
  li.appendChild(a);
  const row = el('div', 'board-card-row');
  const text = el('div', 'board-card-text');
  const t = el('a', 'board-card-title', boardTitle(b));
  t.href = boardUrl(b);
  t.title = boardTitle(b);
  text.appendChild(t);
  const meta = el('div', 'board-meta');
  const vis = el('span', 'board-vis');
  vis.appendChild(visIcon(b));
  vis.appendChild(document.createTextNode(visLabel(b.visibility)));
  meta.appendChild(vis);
  meta.appendChild(dot());
  meta.appendChild(el('span', null, b.role === 'owner' ? 'Owner' : 'Member'));
  meta.appendChild(dot());
  const when = el('span', 'board-edited', fmtAgo(b.edited_at));
  when.title = 'Last edited ' + fmtWhen(b.edited_at);
  meta.appendChild(when);
  text.appendChild(meta);
  row.appendChild(text);
  row.appendChild(moreButton(b));
  li.appendChild(row);
  return li;
}

function tableRow(b: BoardSummary) {
  const tr = el('tr', 'board-row');
  tr.dataset.boardId = b.id;
  tr.dataset.role = b.role;
  const name = el('td');
  const a = el('a', 'board-row-link');
  a.href = boardUrl(b);
  a.appendChild(thumb(b, true));
  const text = el('span', 'board-row-text');
  text.appendChild(el('span', 'board-row-title', boardTitle(b)));
  text.appendChild(el('span', 'board-row-sub show-sm',
    visLabel(b.visibility) + ' · ' + roleLabel(b.role) + ' · ' + fmtAgo(b.edited_at)));
  a.appendChild(text);
  name.appendChild(a);
  tr.appendChild(name);
  const access = el('td', 'hide-sm col-access');
  const vis = el('span', 'board-vis');
  vis.appendChild(visIcon(b));
  vis.appendChild(document.createTextNode(visLabel(b.visibility)));
  access.appendChild(vis);
  tr.appendChild(access);
  tr.appendChild(el('td', 'hide-sm col-role', roleLabel(b.role)));
  tr.appendChild(el('td', 'hide-sm col-edited', fmtWhen(b.edited_at)));
  const act = el('td', 'col-actions');
  act.appendChild(moreButton(b));
  tr.appendChild(act);
  return tr;
}

/* 1 … 4 5 6 … 20: the first, the last, and two around the current page. */
function pageList(cur: number, count: number): (number | '…')[] {
  const out: (number | '…')[] = [];
  for (let n = 1; n <= count; n++) {
    if (n === 1 || n === count || Math.abs(n - cur) <= 1 || count <= 7) out.push(n);
    else if (out[out.length - 1] !== '…') out.push('…');
  }
  return out;
}

function renderPager() {
  const count = Math.max(1, Math.ceil(total / PAGE_SIZE));
  const pager = byId('boards-pager');
  pager.hidden = total <= PAGE_SIZE;
  if (pager.hidden) return;
  const from = (state.page - 1) * PAGE_SIZE + 1, to = Math.min(state.page * PAGE_SIZE, total);
  byId('boards-range').textContent = from + '–' + to + ' of ' + total + ' boards';
  byId('boards-page-of').textContent = 'Page ' + state.page + ' of ' + count;
  byId<HTMLButtonElement>('boards-prev').disabled = state.page <= 1;
  byId<HTMLButtonElement>('boards-next').disabled = state.page >= count;
  const pages = byId('boards-pages');
  pages.textContent = '';
  pageList(state.page, count).forEach((n) => {
    if (n === '…') { pages.appendChild(el('span', 'boards-gap', '…')).setAttribute('aria-hidden', 'true'); return; }
    const b = el('button', 'icon-btn boards-pg', String(n));
    b.type = 'button';
    b.setAttribute('aria-label', 'Page ' + n);
    if (n === state.page) b.setAttribute('aria-current', 'page');
    b.addEventListener('click', () => go({ page: n }));
    pages.appendChild(b);
  });
}

function render() {
  closeMenu();
  const grid = byId('boards-grid'), rows = byId('boards-rows');
  grid.textContent = '';
  rows.textContent = '';
  boards.forEach((b) => {
    grid.appendChild(card(b));
    rows.appendChild(tableRow(b));
  });
  const filtered = state.filter !== 'all' || !!state.q;
  byId('boards-empty-h').textContent = filtered ? 'No boards found' : 'No boards yet';
  byId('boards-empty-msg').textContent = filtered
    ? 'No boards match your search and filters.'
    : 'Boards you create, and boards you join through an invite link, show up here.';
  byId('boards-empty-clear').hidden = !filtered;
  byId('boards-empty-new').hidden = filtered;
  renderPager();
}

function setStatus(s: 'loading' | 'ready' | 'empty' | 'error') { body.dataset.status = s; }

const search = byId<HTMLInputElement>('boards-search');

function syncControls() {
  body.dataset.view = state.view;
  all('#boards-filter [data-filter]').forEach((b) => b.setAttribute('aria-checked', String(b.dataset.filter === state.filter)));
  all('#boards-view [data-view]').forEach((b) => b.setAttribute('aria-checked', String(b.dataset.view === state.view)));
  if (search.value !== state.q && document.activeElement !== search) search.value = state.q;
}

function writeUrl() {
  const p = new URLSearchParams();
  if (state.page > 1) p.set('page', String(state.page));
  if (state.filter !== 'all') p.set('filter', state.filter);
  if (state.q) p.set('q', state.q);
  const qs = p.toString();
  history.replaceState(null, '', '/boards' + (qs ? '?' + qs : ''));
}

function load(opts: { scroll?: boolean } = {}): Promise<void> {
  const seq = ++loadSeq;
  /* Keep the current page on screen while a page change loads; show the skeleton only on
   * first load or after an error. */
  if (!boards.length || body.dataset.status === 'error' || body.dataset.status === 'loading') setStatus('loading');
  const p = new URLSearchParams({ page: String(state.page), limit: String(PAGE_SIZE) });
  if (state.filter !== 'all') p.set('filter', state.filter);
  if (state.q) p.set('q', state.q);
  return call<BoardPage>('GET', '/api/boards?' + p).then((res) => {
    if (seq !== loadSeq) return;
    if (res.status === 401) return toLogin();
    if (!res.ok) { setStatus('error'); return; }
    total = res.data.total;
    const count = Math.max(1, Math.ceil(total / PAGE_SIZE));
    if (state.page > count) { state.page = count; writeUrl(); return load(opts); }
    boards = res.data.boards;
    render();
    setStatus(boards.length ? 'ready' : 'empty');
    if (opts.scroll) window.scrollTo({ top: 0 });
  }, () => {
    if (seq === loadSeq) setStatus('error');
  });
}

function go(change: Partial<State>) {
  Object.assign(state, change);
  syncControls();
  writeUrl();
  load({ scroll: 'page' in change });
}

/* ---- Controls ---- */
function radioKeys(group: HTMLElement, pick: (b: HTMLElement) => void) {
  const keys: Record<string, number> = { ArrowLeft: -1, ArrowUp: -1, ArrowRight: 1, ArrowDown: 1 };
  group.addEventListener('keydown', (e) => {
    if (!(e.key in keys)) return;
    const bs = all('[role=radio]', group);
    const i = bs.indexOf(document.activeElement as HTMLElement);
    const n = bs[(i + keys[e.key] + bs.length) % bs.length];
    n.focus(); pick(n); e.preventDefault();
  });
}

function pickFilter(b: HTMLElement) {
  const f = b.dataset.filter as Filter;
  if (f !== state.filter) go({ filter: f, page: 1 });
}
all('#boards-filter [data-filter]').forEach((b) => b.addEventListener('click', () => pickFilter(b)));
radioKeys(byId('boards-filter'), pickFilter);

function pickView(b: HTMLElement) {
  const v = b.dataset.view as View;
  if (v === state.view) return;
  state.view = v;
  store.set(VIEW_KEY, v);
  closeMenu();
  syncControls();
}
all('#boards-view [data-view]').forEach((b) => b.addEventListener('click', () => pickView(b)));
radioKeys(byId('boards-view'), pickView);

let searchTimer = 0;
search.addEventListener('input', () => {
  const v = search.value.trim().slice(0, 100);
  clearTimeout(searchTimer);
  searchTimer = window.setTimeout(() => { if (v !== state.q) go({ q: v, page: 1 }); }, 250);
});

byId('boards-prev').addEventListener('click', () => { if (state.page > 1) go({ page: state.page - 1 }); });
byId('boards-next').addEventListener('click', () => go({ page: state.page + 1 }));
byId('boards-retry').addEventListener('click', () => { load(); });
byId('boards-empty-clear').addEventListener('click', () => {
  search.value = '';
  go({ q: '', filter: 'all', page: 1 });
});

/* ---- Card menu: one element, placed under the ⋯ button that opened it ---- */
const menu = byId('board-menu');
let menuBoard: BoardSummary | null = null, menuBtn: HTMLElement | null = null;

const menuItems = () => all('[role=menuitem]', menu).filter((i) => !i.hidden);

function closeMenu(focusBtn = false) {
  if (menu.hidden) return;
  menu.hidden = true;
  if (menuBtn) {
    menuBtn.setAttribute('aria-expanded', 'false');
    if (focusBtn) menuBtn.focus();
  }
  menuBoard = menuBtn = null;
}

function toggleMenu(b: BoardSummary, btn: HTMLElement, keyboard: boolean) {
  if (!menu.hidden && menuBtn === btn) { closeMenu(); return; }
  closeMenu();
  menuBoard = b;
  menuBtn = btn;
  const owner = b.role === 'owner';
  all('[data-owner-only]', menu).forEach((i) => { i.hidden = !owner; });
  req('[data-member-only]', menu).hidden = owner;
  req('.menu-sep', menu).hidden = false;
  req<HTMLAnchorElement>('[data-board-action="open-tab"]', menu).href = boardUrl(b);
  menu.setAttribute('aria-label', 'Actions for ' + boardTitle(b));
  menu.hidden = false;
  btn.setAttribute('aria-expanded', 'true');
  place(btn);
  if (keyboard) menuItems()[0]?.focus();
}

/* Below the button, right-aligned; above it if it would run off the bottom. */
function place(btn: HTMLElement) {
  const r = btn.getBoundingClientRect();
  const w = menu.offsetWidth, h = menu.offsetHeight;
  const left = Math.min(Math.max(8, r.right - w + 6), document.documentElement.clientWidth - w - 8);
  let top = r.bottom + 4;
  if (top + h > window.innerHeight - 8 && r.top - h - 4 > 8) top = r.top - h - 4;
  menu.style.left = (left + window.scrollX) + 'px';
  menu.style.top = (top + window.scrollY) + 'px';
}

document.addEventListener('pointerdown', (e) => {
  const t = e.target as Node;
  if (!menu.hidden && !menu.contains(t) && !(menuBtn && menuBtn.contains(t))) closeMenu();
}, true);
window.addEventListener('resize', () => closeMenu());

menu.addEventListener('keydown', (e) => {
  if (e.key === 'Escape') { closeMenu(true); e.preventDefault(); return; }
  if (e.key === 'Tab') { closeMenu(); return; }
  if (!['ArrowDown', 'ArrowUp', 'Home', 'End'].includes(e.key)) return;
  const bs = menuItems(), i = bs.indexOf(document.activeElement as HTMLElement);
  const n = e.key === 'Home' ? 0 : e.key === 'End' ? bs.length - 1 : (i + (e.key === 'ArrowDown' ? 1 : -1) + bs.length) % bs.length;
  bs[n].focus(); e.preventDefault();
});
document.addEventListener('keydown', (e) => {
  if (e.key === 'Escape' && !menu.hidden) closeMenu(true);
});

menu.addEventListener('click', (e) => {
  const item = (e.target as Element).closest<HTMLElement>('[data-board-action]');
  if (!item || !menuBoard) return;
  const b = menuBoard, action = item.dataset.boardAction;
  if (action === 'open-tab') { closeMenu(); return; /* the link opens it */ }
  const btn = menuBtn;
  closeMenu();
  if (action === 'copy-link') copy(location.origin + boardUrl(b));
  if (action === 'rename') openRename(b, btn);
  if (action === 'share') openShare(b, btn);
  if (action === 'delete') openDelete(b, btn);
});

function copy(text: string, input?: HTMLInputElement) {
  copyText(text, () => {
    toast('Link copied', 'success');
    track('link-copy', { from: 'boards', kind: 'board' });
  }, input, () => toast('Couldn’t copy the link', 'error'));
}

/* ---- Dialogs ---- */
let returnFocus: HTMLElement | null = null;
function openDialog(d: HTMLDialogElement, from: HTMLElement | null) {
  returnFocus = from;
  d.showModal();
}
all<HTMLDialogElement>('dialog').forEach((d) => {
  d.addEventListener('click', (e) => {
    if (e.target === d || (e.target as Element).closest('[data-close]')) d.close();
  });
  d.addEventListener('close', () => {
    if (returnFocus && document.contains(returnFocus)) returnFocus.focus();
    returnFocus = null;
  });
});

/* Update `b` in the page's list and re-render (keeps the menu target fresh). */
function update(b: BoardSummary, change: Partial<BoardSummary>) {
  Object.assign(b, change);
  render();
}

/* Rename */
const renameDialog = byId<HTMLDialogElement>('rename-dialog');
const renameInput = byId<HTMLInputElement>('rename-input');
const renameForm = byId<HTMLFormElement>('rename-form');
let renaming: BoardSummary | null = null;
function openRename(b: BoardSummary, from: HTMLElement | null) {
  renaming = b;
  renameInput.value = b.title || '';
  openDialog(renameDialog, from);
  renameInput.focus(); renameInput.select();
}
renameForm.addEventListener('submit', (e) => {
  e.preventDefault();
  const b = renaming, save = req<HTMLButtonElement>('[type=submit]', renameForm);
  if (!b) return;
  const title = renameInput.value.trim();
  if ((b.title || '') === title) { renameDialog.close(); return; }
  save.disabled = true;
  call<BoardPatch>('PATCH', api(b), { title }).then((res) => {
    save.disabled = false;
    if (!res.ok) return failed('rename the board', res);
    renameDialog.close();
    update(b, { title: res.data.title });
    toast('Board renamed', 'success');
  }, () => { save.disabled = false; failed('rename the board'); });
});

/* Share: link, visibility, and a pointer to the board's own dialog for the rest */
const shareDialog = byId<HTMLDialogElement>('boards-share-dialog');
const shareUrl = byId<HTMLInputElement>('share-url');
let sharing: BoardSummary | null = null;
function setVisibility(v: Visibility) {
  all('#share-access [data-visibility]').forEach((b) => b.setAttribute('aria-checked', String(b.dataset.visibility === v)));
}
function openShare(b: BoardSummary, from: HTMLElement | null) {
  if (shareDialog.open) return;
  sharing = b;
  byId('share-title').textContent = 'Share “' + boardTitle(b) + '”';
  shareUrl.value = location.origin + boardUrl(b);
  byId<HTMLAnchorElement>('share-manage').href = boardUrl(b) + '#share';
  byId('share-counts').textContent = '';
  setVisibility(b.visibility);
  openDialog(shareDialog, from);
  track('share-open', { from: 'boards' });
  shareUrl.select();
  Promise.all([call<Members>('GET', api(b) + '/members'), call<{ invites: Invite[] }>('GET', api(b) + '/invites')]).then(([mr, ir]) => {
    if (sharing !== b || !mr.ok || !ir.ok) return;
    const m = mr.data.members.length, i = ir.data.invites.length;
    byId('share-counts').textContent = m + (m === 1 ? ' member' : ' members') + ' · ' +
      i + (i === 1 ? ' active invite link.' : ' active invite links.');
  }, () => {});
}
byId('share-copy').addEventListener('click', () => copy(shareUrl.value, shareUrl));
function pickVisibility(btn: HTMLElement) {
  const b = sharing, v = btn.dataset.visibility as Visibility;
  /* The option shown as chosen, which may still be waiting for the server. */
  if (!b || btn.getAttribute('aria-checked') === 'true') return;
  setVisibility(v);
  const revert = () => { if (sharing === b) setVisibility(b.visibility); };
  call<BoardPatch>('PATCH', api(b), { visibility: v }).then((res) => {
    if (!res.ok) { revert(); return failed('change access', res); }
    track('visibility-change', { to: v });
    update(b, { visibility: res.data.visibility });
    toast(v === 'private' ? 'Board is now private' : 'Anyone with the link can open this board', 'success');
  }, () => { revert(); failed('change access'); });
}
all('#share-access [data-visibility]').forEach((btn) => btn.addEventListener('click', () => pickVisibility(btn)));
radioKeys(byId('share-access'), pickVisibility);
shareDialog.addEventListener('close', () => { sharing = null; });

/* Delete */
const deleteDialog = byId<HTMLDialogElement>('delete-dialog');
const deleteConfirm = byId<HTMLButtonElement>('delete-confirm');
let deleting: BoardSummary | null = null;
function openDelete(b: BoardSummary, from: HTMLElement | null) {
  deleting = b;
  byId('delete-title').textContent = 'Delete “' + boardTitle(b) + '”?';
  openDialog(deleteDialog, from);
  req('[data-close].btn', deleteDialog).focus();
}
deleteConfirm.addEventListener('click', () => {
  const b = deleting;
  if (!b) return;
  deleteConfirm.disabled = true;
  call('DELETE', api(b)).then((res) => {
    deleteConfirm.disabled = false;
    if (!res.ok) return failed('delete the board', res);
    returnFocus = null;
    deleteDialog.close();
    toast('“' + boardTitle(b) + '” deleted', 'success');
    load().then(() => search.focus({ preventScroll: true }));
  }, () => { deleteConfirm.disabled = false; failed('delete the board'); });
});
deleteDialog.addEventListener('close', () => { deleting = null; });

/* ---- Start ---- */
syncControls();
load();
