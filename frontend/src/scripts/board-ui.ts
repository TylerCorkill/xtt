/* The board page's presentational JS: theme, display name, dialogs, toasts, the context
 * menu's close and keys, tool variant menus, toolbar roving focus. Rust (the wasm client)
 * owns everything else, and calls back through `window.xtt` (DESIGN.md §DOM contract;
 * crates/client/src/ui/dom.rs). */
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
  const ini = initials(name);
  req('.avatar-initials', a).textContent = ini;
  a.title = name + ' (you) — click to rename';
  /* The visible initials are part of the name (WCAG 2.5.3, label in name). */
  a.setAttribute('aria-label', ini + ': you are ' + name + '. Click to rename.');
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
/** The control that opened the current dialog from the keyboard: focus goes back to it on
 *  close (DESIGN.md §10). Opened with the pointer (or a shortcut), focus goes to the canvas,
 *  so Space pans rather than pressing the button again. */
let opener: HTMLElement | null = null;
function openDialog(id: string) {
  const d = document.getElementById(id) as HTMLDialogElement | null;
  if (!d || d.open) return;
  closeDialogs(); closeContextMenu();
  const a = document.activeElement;
  opener = a instanceof HTMLElement && a !== board() && a.matches(':focus-visible') ? a : null;
  if (id === 'share-dialog') shareUrl.value = location.origin + location.pathname;
  if (id === 'name-dialog') nameInput.value = name;
  d.showModal();
  if (id === 'name-dialog' || id === 'share-dialog') {
    const i = req<HTMLInputElement>('input', d); i.focus(); i.select();
  } else { d.focus(); }
}
function closeDialogs() { all<HTMLDialogElement>('dialog[open]').forEach((d) => d.close()); }
all<HTMLDialogElement>('dialog').forEach((d) => {
  d.addEventListener('click', (e) => { if (e.target === d) d.close(); }); /* backdrop click */
  d.addEventListener('close', () => {
    if (document.querySelector('dialog[open]')) return; /* another dialog replaced this one */
    const back = opener?.isConnected && !opener.closest('[hidden]') ? opener : board();
    opener = null;
    back?.focus({ preventScroll: true });
  });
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
  copyText(shareUrl.value || location.href, () => toast('Link copied', 'success'), shareUrl);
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
  const bs = all('[role=menuitem]:not([disabled])', contextMenu);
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

/* ---- Space/Enter activate the keyboard-focused control ----
 * The wasm client's window keydown takes Space (hold to pan) and prevents its default, which
 * stopped a button focused from the keyboard from clicking on Space. Those keys don't reach it
 * from such a control. A button focused by a click isn't :focus-visible, so Space still pans. */
document.addEventListener('keydown', (e) => {
  if (e.key !== ' ' && e.key !== 'Enter') return;
  const t = e.target as Element | null;
  if (t?.matches?.(':focus-visible') && t.closest('button, a[href], summary, [role=button], [role=menuitem], [role=menuitemradio], [role=radio]')) e.stopPropagation();
});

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
