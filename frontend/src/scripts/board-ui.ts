/* The board page's presentational JS: theme, display name, dialogs, toasts, the context
 * menu's close and keys, tool variant menus, toolbar roving focus. Rust (the wasm client)
 * owns everything else, and calls back through `window.xtt` (DESIGN.md §DOM contract;
 * crates/client/src/ui/dom.rs). */
import { track } from './analytics';
import { initials } from './auth';
import { all, byId, copyText, req, stepIndex, store, toast } from './dom';

declare global {
  interface Window {
    /** Helpers the wasm client calls (`ui::dom::call_xtt`). */
    xtt: {
      toast: typeof toast;
      openDialog: (id: string) => void;
      closeDialogs: () => void;
      closeContextMenu: () => void;
      setTheme: (pref: 'light' | 'dark' | 'system') => void;
    };
    /** Shows the failure screen; the loader calls it if the wasm can't even start. */
    __xttFatal: (err: unknown) => void;
  }
}

const root = document.documentElement;

/* ---- Mod key label ---- */
const MOD = /Mac|iPhone|iPad/.test(navigator.platform || navigator.userAgent) ? '⌘' : 'Ctrl';
all('kbd.mod').forEach((k) => { k.textContent = MOD; });
all('#context-menu kbd, [title*="Mod"]').forEach((e) => {
  if (e.tagName === 'KBD') e.textContent = (e.textContent ?? '').replace('Mod ', MOD === '⌘' ? '⌘' : 'Ctrl+');
  else e.title = e.title.replace(/Mod\+?\s?/g, MOD === '⌘' ? '⌘' : 'Ctrl+');
});

/* ---- Theme ---- */
const mq = matchMedia('(prefers-color-scheme: dark)');
function applyTheme(pref: string | null) {
  const t = pref === 'light' || pref === 'dark' ? pref : (mq.matches ? 'dark' : 'light');
  if (root.getAttribute('data-theme') !== t) {
    root.setAttribute('data-theme', t);
    window.dispatchEvent(new CustomEvent('xtt:theme', { detail: { theme: t } }));
  }
}
function setTheme(pref: 'light' | 'dark' | 'system') {
  if (pref === 'system') store.remove('xtt:theme');
  else store.set('xtt:theme', pref);
  applyTheme(pref);
}
mq.addEventListener('change', () => applyTheme(store.get('xtt:theme')));

/* ---- Names ---- */
const ADJ = ['Curious', 'Brave', 'Sunny', 'Mellow', 'Witty', 'Zesty', 'Cosmic', 'Gentle', 'Nimble', 'Plucky', 'Jolly', 'Quiet', 'Swift', 'Dapper', 'Fuzzy', 'Lucky', 'Breezy', 'Clever', 'Merry', 'Bold'];
const ANI = ['Otter', 'Panda', 'Fox', 'Heron', 'Koala', 'Lynx', 'Narwhal', 'Owl', 'Puffin', 'Quokka', 'Raccoon', 'Seal', 'Tapir', 'Walrus', 'Yak', 'Badger', 'Capybara', 'Dolphin', 'Gecko', 'Ibis'];
const pick = (a: string[]) => a[Math.floor(Math.random() * a.length)];
const randomName = () => pick(ADJ) + ' ' + pick(ANI);
let firstVisit = false;
let name = (store.get('xtt:name') || '').trim();
if (!name) { name = randomName(); store.set('xtt:name', name); firstVisit = true; }
function renderName() {
  const a = byId('self-avatar');
  req('.avatar-initials', a).textContent = initials(name);
  a.title = name + ' (you) — click to rename';
  a.setAttribute('aria-label', 'You are ' + name + '. Click to rename.');
  all('.js-self-name').forEach((e) => { e.textContent = name; });
}
function setName(n: string) {
  n = (n || '').trim().slice(0, 32);
  if (!n || n === name) return;
  name = n; store.set('xtt:name', n); renderName();
  window.dispatchEvent(new CustomEvent('xtt:rename', { detail: { name: n } }));
}
renderName();

/* ---- Dialogs ---- */
const board = () => document.getElementById('board');
const shareUrl = byId<HTMLInputElement>('share-url');
const nameInput = byId<HTMLInputElement>('name-input');
function openDialog(id: string) {
  const d = document.getElementById(id) as HTMLDialogElement | null;
  if (!d || d.open) return;
  closeDialogs(); closeContextMenu();
  if (id === 'share-dialog') shareUrl.value = location.origin + location.pathname;
  if (id === 'name-dialog') nameInput.value = name;
  d.showModal();
  if (id === 'share-dialog') track('share-open', { from: 'board' });
  if (id === 'name-dialog' || id === 'share-dialog') {
    const i = req<HTMLInputElement>('input', d); i.focus(); i.select();
  } else { d.focus(); }
}
function closeDialogs() { all<HTMLDialogElement>('dialog[open]').forEach((d) => d.close()); }
all<HTMLDialogElement>('dialog').forEach((d) => {
  d.addEventListener('click', (e) => { if (e.target === d) d.close(); }); /* backdrop click */
  d.addEventListener('close', () => board()?.focus({ preventScroll: true }));
});
byId('name-form').addEventListener('submit', () => setName(nameInput.value));

/* ---- Context menu (Rust opens; JS closes) ---- */
const contextMenu = byId('context-menu');
function closeContextMenu() { if (!contextMenu.hidden) contextMenu.hidden = true; }
document.addEventListener('pointerdown', (e) => {
  if (!contextMenu.hidden && !contextMenu.contains(e.target as Node)) contextMenu.hidden = true;
}, true);

/* ---- Clipboard ---- */
function copyLink() {
  copyText(shareUrl.value || location.href, () => {
    toast('Link copied', 'success');
    track('link-copy', { from: 'board', kind: 'board' });
  }, shareUrl);
}

/* ---- JS-owned actions ---- */
const JS_ACTIONS: Record<string, (b: HTMLElement, e: MouseEvent) => void> = {
  'help': () => openDialog('help-dialog'),
  'share': () => openDialog('share-dialog'),
  'edit-name': () => openDialog('name-dialog'),
  'random-name': () => { nameInput.value = randomName(); nameInput.focus(); nameInput.select(); },
  'close-dialog': closeDialogs,
  'copy-link': copyLink,
  'toggle-theme': () => setTheme(root.getAttribute('data-theme') === 'dark' ? 'light' : 'dark'),
  'dismiss-notice': (b) => { const n = b.closest<HTMLElement>('.notice'); if (n) n.hidden = true; },
  'reload': () => location.reload(),
  'toggle-style-panel': (b) => {
    const open = b.getAttribute('aria-expanded') !== 'true';
    b.setAttribute('aria-expanded', String(open));
    byId('style-panel').toggleAttribute('data-collapsed', !open);
  },
};
document.addEventListener('click', (e) => {
  const t = e.target as Element;
  const b = t.closest<HTMLElement>('[data-action]');
  const action = b?.dataset.action;
  if (b && action && JS_ACTIONS[action]) JS_ACTIONS[action](b, e);
  if (t.closest('#context-menu [role=menuitem]')) closeContextMenu();
});

/* `/b/{id}#share` (from the boards page) opens the share dialog. On DOMContentLoaded,
 * after the other modules ran, so share-owner.ts sees the dialog open. */
if (location.hash === '#share') {
  history.replaceState(null, '', location.pathname + location.search);
  document.addEventListener('DOMContentLoaded', () => {
    if (!document.body.hasAttribute('data-gate')) openDialog('share-dialog');
  });
}

/* ---- Keys: ? opens help, Escape closes menu. Rust owns the rest. ---- */
document.addEventListener('keydown', (e) => {
  const t = e.target as HTMLElement | null;
  const typing = t && (t.tagName === 'INPUT' || t.tagName === 'TEXTAREA' || t.isContentEditable);
  if (e.key === 'Escape') closeContextMenu();
  if (typing || e.ctrlKey || e.metaKey || e.altKey) return;
  if (e.key === '?') { e.preventDefault(); openDialog('help-dialog'); }
});

/* ---- Context menu: arrow-key focus movement (presentational) ---- */
contextMenu.addEventListener('keydown', (e) => {
  if (!['ArrowDown', 'ArrowUp', 'Home', 'End'].includes(e.key)) return;
  const bs = all('[role=menuitem]:not([disabled]):not([hidden])', contextMenu);
  if (!bs.length) return;
  bs[stepIndex(e.key, bs.indexOf(document.activeElement as HTMLElement), bs.length)].focus();
  e.preventDefault(); e.stopPropagation();
});

/* ---- Tool variant menus (#rect-menu, #arrow-menu): open on hover of the shared tool
   button (Rust picks the tool) ---- */
const toolbar = byId('toolbar');
for (const group of ['rect', 'arrow']) {
  const btn = toolbar.querySelector<HTMLElement>('[data-tool-group="' + group + '"]');
  const menu = document.getElementById(group + '-menu');
  if (!btn || !menu) continue;
  let closeTimer = 0;
  const items = () => all('[role^=menuitem]', menu);
  const setOpen = (open: boolean, focus = false) => {
    clearTimeout(closeTimer);
    const place = open && menu.hidden;
    menu.hidden = !open;
    if (place) {
      const r = btn.getBoundingClientRect(), w = menu.offsetWidth;
      menu.style.left = Math.max(8, Math.min(r.left + r.width / 2 - w / 2, innerWidth - w - 8)) + 'px';
      menu.style.top = (r.bottom + 6) + 'px';
    }
    btn.setAttribute('aria-expanded', String(open));
    if (open && focus) (menu.querySelector<HTMLElement>('[aria-checked=true]') || items()[0]).focus();
  };
  /* Close a moment after the pointer leaves both, so it can cross the gap into the menu. */
  const closeSoon = () => { clearTimeout(closeTimer); closeTimer = window.setTimeout(() => setOpen(false), 200); };
  const isMouse = (e: PointerEvent) => e.pointerType === 'mouse' || e.pointerType === 'pen';
  btn.addEventListener('pointerenter', (e) => { if (isMouse(e)) setOpen(true); });
  btn.addEventListener('pointerleave', (e) => { if (isMouse(e)) closeSoon(); });
  menu.addEventListener('pointerenter', () => clearTimeout(closeTimer));
  menu.addEventListener('pointerleave', (e) => { if (isMouse(e)) closeSoon(); });
  menu.addEventListener('click', (e) => {
    if ((e.target as Element).closest('[data-tool]')) { setOpen(false); board()?.focus({ preventScroll: true }); }
  });
  document.addEventListener('pointerdown', (e) => {
    if (!menu.hidden && !menu.contains(e.target as Node) && !btn.contains(e.target as Node)) setOpen(false);
  }, true);
  toolbar.addEventListener('scroll', () => setOpen(false));
  addEventListener('resize', () => setOpen(false));
  /* Keyboard: ArrowDown on the focused tool opens it. Keys stay out of the canvas shortcuts
     while the menu has focus. */
  btn.addEventListener('keydown', (e) => {
    if (e.key === 'ArrowDown') { e.preventDefault(); e.stopPropagation(); setOpen(true, true); }
  });
  menu.addEventListener('keydown', (e) => {
    if (e.key === 'Escape' || e.key === 'Tab') {
      setOpen(false);
      if (e.key === 'Escape') { btn.focus(); e.preventDefault(); }
      e.stopPropagation();
      return;
    }
    if (!['ArrowDown', 'ArrowUp', 'Home', 'End'].includes(e.key)) { e.stopPropagation(); return; }
    const bs = items();
    bs[stepIndex(e.key, bs.indexOf(document.activeElement as HTMLElement), bs.length)].focus();
    e.preventDefault(); e.stopPropagation();
  });
  document.addEventListener('keydown', (e) => { if (e.key === 'Escape' && !menu.hidden) setOpen(false); });
}

/* ---- Arrowhead pickers: the Start and End buttons open #head-menu-* (Rust applies the
   pick and shows the current head) ---- */
for (const menu of all('.head-menu')) {
  const btn = document.querySelector<HTMLElement>('[popovertarget="' + menu.id + '"]');
  if (!btn) continue;
  const items = () => all('button', menu);
  const isOpen = () => menu.matches(':popover-open');
  const close = () => { if (isOpen()) menu.hidePopover(); btn.focus(); };
  menu.addEventListener('toggle', () => {
    const open = isOpen();
    btn.setAttribute('aria-expanded', String(open));
    if (!open) return;
    /* Beside the panel, or above the button where there's no room for that (bottom sheet). */
    const b = btn.getBoundingClientRect(), panel = byId('style-panel').getBoundingClientRect();
    const w = menu.offsetWidth, h = menu.offsetHeight;
    const beside = panel.right + 8 + w <= innerWidth - 8;
    const left = beside ? panel.right + 8 : b.left + b.width / 2 - w / 2;
    const top = beside ? b.top : b.top - h - 6;
    menu.style.left = Math.max(8, Math.min(left, innerWidth - w - 8)) + 'px';
    menu.style.top = Math.max(8, Math.min(top, innerHeight - h - 8)) + 'px';
    (menu.querySelector<HTMLElement>('[aria-pressed="true"]') || items()[0]).focus({ preventScroll: true });
  });
  menu.addEventListener('click', (e) => { if ((e.target as Element).closest('button')) close(); });
  /* Keys stay out of the canvas shortcuts while the grid has focus. */
  menu.addEventListener('keydown', (e) => {
    e.stopPropagation();
    const step = ({ ArrowLeft: -1, ArrowRight: 1, ArrowUp: -4, ArrowDown: 4 } as Record<string, number>)[e.key];
    const bs = items(), i = bs.indexOf(document.activeElement as HTMLElement);
    if (step !== undefined) bs[i + step]?.focus();
    else if (e.key === 'Home') bs[0].focus();
    else if (e.key === 'End') bs[bs.length - 1].focus();
    else return;
    e.preventDefault();
  });
  /* Escape closes only the grid: caught before the canvas's handler, which would also
     drop the selection (and cancel the popover's own closing). Tab closes it from anywhere,
     focus going to the button first so that it moves on from there. */
  document.addEventListener('keydown', (e) => {
    if ((e.key !== 'Escape' && e.key !== 'Tab') || !isOpen()) return;
    if (e.key === 'Escape') { e.preventDefault(); e.stopPropagation(); }
    close();
  }, true);
  /* The group goes when the selection has no arrow. */
  new MutationObserver(() => { if (isOpen()) menu.hidePopover(); })
    .observe(btn.closest('[data-group]')!, { attributes: true, attributeFilter: ['hidden'] });
}

/* ---- Toolbar roving focus (arrow keys move focus only) ---- */
toolbar.addEventListener('keydown', (e) => {
  if (!['ArrowRight', 'ArrowLeft', 'Home', 'End'].includes(e.key)) return;
  const bs = all('button', toolbar);
  const i = bs.indexOf(document.activeElement as HTMLElement); if (i < 0) return;
  bs[stepIndex(e.key, i, bs.length, 'ArrowRight')].focus();
  e.preventDefault(); e.stopPropagation();
});

/* ---- Mobile: style panel starts collapsed ---- */
if (matchMedia('(max-width: 720px)').matches) {
  byId('style-panel').setAttribute('data-collapsed', '');
  byId('style-panel-toggle').setAttribute('aria-expanded', 'false');
}

/* ---- Public helper API for Rust (DESIGN.md §DOM contract) ---- */
window.xtt = { toast, openDialog, closeDialogs, closeContextMenu, setTheme };

if (firstVisit) setTimeout(() => { if (!document.querySelector('dialog[open]')) openDialog('name-dialog'); }, 400);

/* ---- Fatal: show failure screen if the wasm can't even load ---- */
window.__xttFatal = (err) => {
  document.body.setAttribute('data-boot', 'failed');
  const e = err as { stack?: string; message?: string } | null;
  byId('fatal-detail').textContent = String((e && (e.stack || e.message)) || err);
  byId('fatal').hidden = false;
};
