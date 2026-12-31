/* The shapes panel (#shapes-panel), opened by "/" or #btn-insert: open, close and position,
 * the pack groups, search, the Recent row, keys, dragging onto the board and the phone sheet.
 * The wasm client fills the packs from the shape catalogue (and then enables the button),
 * searches it, and places shapes; this tells it what and where with `xtt:*` events
 * (DESIGN.md §DOM contract; crates/client/src/app.rs). */
import { search_shapes } from '../pkg/xtt_client.js';
import { all, byId, req, store } from './dom';
import { addRecent, readRecent, RECENT_KEY } from './recent-shapes';

type Point = { x: number; y: number };
/** How the panel was opened; only `touch` leaves the search box (and keyboard) alone. */
type Source = 'slash' | 'mouse' | 'touch' | 'keyboard';

const btn = byId<HTMLButtonElement>('btn-insert');
const panel = byId('shapes-panel');
const input = byId<HTMLInputElement>('shapes-search');
const clearBtn = byId('shapes-clear');
const closeBtn = byId('shapes-close');
const scroller = byId('shapes-scroll');
const browse = byId('shapes-browse');
const recentBox = byId('shapes-recent');
const recentGrid = byId('shapes-recent-grid');
const packs = byId('shapes-packs');
const found = byId('shapes-found');
const foundCount = byId('shapes-count');
const results = byId('shapes-results');
const none = byId('shapes-none');
const hintLine = byId('shapes-hint');
const board = byId('board');
const styleToggle = byId('style-panel-toggle');
const stylePanel = byId('style-panel');

const phone = matchMedia('(max-width: 720px)');
const coarse = matchMedia('(pointer: coarse)');
/** How far the pointer moves before a press on a shape is a drag (CSS px). */
const DRAG_PX = 4;

const isOpen = () => !panel.hidden;
const send = (type: string, detail: object = {}) => window.dispatchEvent(new CustomEvent(type, { detail }));
const focusBoard = () => board.focus({ preventScroll: true });
const dialogOpen = () => document.querySelector('dialog[open]') !== null;

/* ---- Where the pointer is on the board ---- */
let pointer: Point | null = null;
let boardPressed = false;
const track = (e: PointerEvent) => { pointer = e.pointerType === 'touch' ? null : { x: e.clientX, y: e.clientY }; };
board.addEventListener('pointerenter', track);
board.addEventListener('pointermove', track);
board.addEventListener('pointerleave', () => { pointer = null; });
board.addEventListener('pointerdown', () => { boardPressed = true; });
for (const type of ['pointerup', 'pointercancel', 'blur']) {
  addEventListener(type, () => { boardPressed = false; }, true);
}

/* ---- Position of the panel and the button ---- */
/** The panel's desktop anchor: the pointer it opened at, or (null) the button. */
let anchor: Point | null = null;
let flipUp = false;

const clamp = (v: number, size: number, room: number) => Math.max(8, Math.min(v, room - size - 8));

function placePanel() {
  if (!isOpen()) return;
  if (phone.matches) {
    panel.style.left = panel.style.top = '';
    liftAboveKeyboard();
    return;
  }
  panel.style.bottom = panel.style.height = panel.style.maxHeight = '';
  const w = panel.offsetWidth, h = panel.offsetHeight;
  let left: number, top: number;
  if (anchor) {
    left = anchor.x + 24 + w > innerWidth - 8 ? anchor.x - 24 - w : anchor.x + 24;
    top = flipUp ? anchor.y - 22 - h : anchor.y + 22;
  } else {
    const r = btn.getBoundingClientRect();
    left = r.left + r.width / 2 - w / 2;
    top = r.top - 8 - h;
  }
  panel.style.left = `${clamp(left, w, innerWidth)}px`;
  panel.style.top = `${clamp(top, h, innerHeight)}px`;
}

/* iOS doesn't resize the page for its keyboard: keep the sheet above it. */
function liftAboveKeyboard() {
  const vv = window.visualViewport;
  const covered = vv ? innerHeight - vv.height - vv.offsetTop : 0;
  const up = vv !== null && covered > 100;
  panel.style.bottom = up ? `${covered + 8}px` : '';
  panel.style.height = panel.style.maxHeight = up ? `${Math.min(400, vv.height - 16)}px` : '';
}

/** The button sits bottom centre, moved up or right to clear what is there. */
function placeButton() {
  const rect = (sel: string) => req(sel).getBoundingClientRect();
  const w = btn.offsetWidth, h = btn.offsetHeight;
  const edge = parseFloat(getComputedStyle(btn.parentElement!).paddingBottom) || 12;
  let center = innerWidth / 2;
  let bottom = edge;
  const zoomTop = () => Math.min(rect('.bottomleft').top, rect('.bottomright').top);
  if (phone.matches) {
    bottom = innerHeight - zoomTop() + 8;
    const sheet = stylePanel.getBoundingClientRect();
    if (sheet.height > 0 && !stylePanel.hasAttribute('data-collapsed')) {
      bottom = innerHeight - sheet.top + 8;
    } else if (sheet.height > 0) {
      center = Math.max(center, Math.min(sheet.right + 8 + w / 2, innerWidth - 8 - w / 2));
    }
  } else {
    const hit = [rect('.bottomleft'), rect('.bottomright')].some((r) => center - w / 2 - 8 < r.right && center + w / 2 + 8 > r.left);
    if (hit) bottom = innerHeight - zoomTop() + 8;
  }
  btn.style.left = `${center}px`;
  btn.style.bottom = `${bottom}px`;
  /* Toasts and notices go above the button, or above the sheet that replaces it. */
  const top = isOpen() && phone.matches ? innerHeight - panel.getBoundingClientRect().top : bottom + h;
  btn.parentElement!.style.setProperty('--insert-top', `${top}px`);
}

function reflow() {
  placeButton();
  placePanel();
}
const watcher = new ResizeObserver(reflow);
for (const el of [panel, stylePanel, btn, req('.bottomleft'), req('.bottomright'), document.body]) watcher.observe(el);
new MutationObserver(reflow).observe(stylePanel, { attributes: true, attributeFilter: ['data-collapsed', 'hidden'] });
addEventListener('resize', reflow);
window.visualViewport?.addEventListener('resize', () => { if (phone.matches) placePanel(); });
window.visualViewport?.addEventListener('scroll', () => { if (phone.matches) placePanel(); });
phone.addEventListener('change', () => {
  /* The desktop form, after a sheet, goes above the button; focus and search text stay. */
  anchor = null;
  reflow();
});

/* ---- Open and close ---- */
function open(source: Source) {
  if (isOpen() || btn.disabled) return;
  window.xtt.closeContextMenu();
  anchor = source === 'slash' ? pointer : null;
  send('xtt:shapes-open', anchor ?? {});
  if (phone.matches && !stylePanel.hasAttribute('data-collapsed')) {
    stylePanel.setAttribute('data-collapsed', '');
    styleToggle.setAttribute('aria-expanded', 'false');
  }
  input.value = '';
  renderRecent();
  for (const grid of all('.shapes-grid', panel)) rove(grid, tilesOf(grid)[0]);
  render();
  panel.hidden = false;
  btn.setAttribute('aria-expanded', 'true');
  document.body.setAttribute('data-shapes-open', '');
  if (anchor) flipUp = anchor.y + 22 + Math.min(364, innerHeight - 16) > innerHeight - 8;
  reflow();
  scroller.scrollTop = 0;
  (source === 'touch' ? panel : input).focus({ preventScroll: true });
}

function close(toBoard: boolean) {
  if (!isOpen()) return;
  cancelDrag();
  clearTimeout(countTimer);
  panel.hidden = true;
  btn.setAttribute('aria-expanded', 'false');
  document.body.removeAttribute('data-shapes-open');
  placeButton();
  if (toBoard) focusBoard();
}

let buttonPointer = '';
btn.addEventListener('pointerdown', (e) => { buttonPointer = e.pointerType; });
btn.addEventListener('click', (e) => {
  if (isOpen()) close(true);
  else open(e.detail === 0 ? 'keyboard' : buttonPointer === 'touch' ? 'touch' : 'mouse');
});
closeBtn.addEventListener('click', () => close(true));

/* "/" opens it; not while typing, in a dialog, or during a drag on the board. */
document.addEventListener('keydown', (e) => {
  if (e.key !== '/' || e.ctrlKey || e.metaKey || e.altKey) return;
  const t = e.target as HTMLElement;
  if (t.closest('input, textarea, select, [contenteditable]') || dialogOpen() || document.body.hasAttribute('data-gate')) return;
  e.preventDefault(); /* Firefox's quick find */
  if (!boardPressed && !e.repeat) open('slash');
});

/* Escape clears a search, then closes, wherever focus is. */
document.addEventListener('keydown', (e) => {
  if (e.key !== 'Escape' || e.isComposing || !isOpen() || dialogOpen()) return;
  e.preventDefault();
  e.stopPropagation();
  if (input.value) {
    clearSearch();
  } else {
    close(true);
  }
}, true);

/* A press outside closes it, and still does what it does. */
document.addEventListener('pointerdown', (e) => {
  const t = e.target as Node;
  if (isOpen() && !panel.contains(t) && !btn.contains(t)) close(false);
}, true);

/* ---- Recent ---- */
const tile = (id: string) => packs.querySelector<HTMLElement>(`[data-shape="${CSS.escape(id)}"]`);
const knownIds = () => new Set(all('[data-shape]', packs).map((t) => t.dataset.shape!));
const recentIds = () => readRecent(store.get(RECENT_KEY), knownIds());

function renderRecent() {
  const ids = recentIds();
  recentBox.hidden = !ids.length;
  const row = document.createElement('div');
  row.setAttribute('role', 'row');
  row.className = 'shapes-row';
  for (const id of ids) {
    const cell = document.createElement('div');
    cell.setAttribute('role', 'gridcell');
    cell.appendChild(tile(id)!.cloneNode(true));
    row.appendChild(cell);
  }
  recentGrid.replaceChildren(...(ids.length ? [row] : []));
  const first = tilesOf(recentGrid)[0];
  if (first) rove(recentGrid, first);
}

/* ---- Placing ---- */
/** On a phone, the middle of the board still visible above the sheet. */
function visibleMiddle(): Point {
  const top = req('.toolbar-wrap').getBoundingClientRect().bottom;
  const bottom = panel.getBoundingClientRect().top;
  return { x: innerWidth / 2, y: bottom > top ? (top + bottom) / 2 : innerHeight / 2 };
}

/** Place `id` at `drop` (a drag), else at the insert point (on a phone, the visible middle). */
function place(id: string, drop?: Point) {
  const at = drop ?? (phone.matches ? visibleMiddle() : undefined);
  send('xtt:place-shape', { id, ...at, exact: drop !== undefined });
  store.set(RECENT_KEY, JSON.stringify(addRecent(recentIds(), id)));
  close(true);
}

panel.addEventListener('click', (e) => {
  const t = e.target as Element;
  /* The click that ends a drag, wherever it ended. */
  if (suppressClick && e.detail > 0) { suppressClick = false; return; }
  const shape = t.closest<HTMLElement>('[data-shape]');
  if (shape) { place(shape.dataset.shape!); return; }
  const head = t.closest<HTMLElement>('.shapes-head');
  if (head) {
    const expanded = head.getAttribute('aria-expanded') !== 'true';
    head.setAttribute('aria-expanded', String(expanded));
    byId(head.getAttribute('aria-controls')!).hidden = !expanded;
    return;
  }
  if (t.closest('#shapes-clear, #shapes-none-clear')) clearSearch();
});

/* ---- Search ---- */
let active = 0;
let options: HTMLElement[] = [];
let countTimer = 0;
let spoken = '';

const searching = () => input.value.trim() !== '';

function result(id: string, i: number): HTMLElement {
  const source = tile(id)!;
  const item = document.createElement('div');
  item.id = `shapes-option-${i}`;
  item.className = 'shape-result';
  item.setAttribute('role', 'option');
  item.dataset.shape = id;
  item.dataset.w = source.dataset.w;
  item.dataset.h = source.dataset.h;
  const name = document.createElement('span');
  name.className = 'shape-result-name';
  const label = document.createElement('span');
  label.textContent = source.getAttribute('aria-label');
  const pack = document.createElement('span');
  pack.className = 'shape-result-pack';
  pack.textContent = source.closest('.shapes-grid')!.getAttribute('aria-label');
  name.append(label, pack);
  item.append(source.querySelector('svg')!.cloneNode(true), name);
  return item;
}

/** Highlight option `i` and keep it in view. */
function highlight(i: number) {
  active = Math.max(0, Math.min(i, options.length - 1));
  options.forEach((o, n) => o.setAttribute('aria-selected', String(n === active)));
  if (options[active]) {
    input.setAttribute('aria-activedescendant', options[active].id);
    options[active].scrollIntoView({ block: 'nearest' });
  } else {
    input.removeAttribute('aria-activedescendant');
  }
}

/** Show the groups, or what the box finds. */
function render() {
  const on = searching();
  const ids = on ? search_shapes(input.value).filter((id) => tile(id)) : [];
  options = ids.map(result);
  results.replaceChildren(...options);
  browse.hidden = on;
  found.hidden = !options.length;
  none.hidden = !on || options.length > 0;
  clearBtn.hidden = input.value === '';
  input.setAttribute('aria-expanded', String(options.length > 0));
  const count = !options.length ? 'No shapes found' : options.length === 1 ? '1 shape' : `${options.length} shapes`;
  foundCount.textContent = count;
  highlight(0);
  scroller.scrollTop = 0;
  showHint();
  /* Spoken once typing pauses, and only when it changes. */
  clearTimeout(countTimer);
  if (!on) { spoken = ''; return; }
  countTimer = window.setTimeout(() => {
    if (count !== spoken) byId('sr-status').textContent = spoken = count;
  }, 500);
}

function clearSearch() {
  input.value = '';
  render();
  input.focus({ preventScroll: true });
}

input.addEventListener('input', render);
/* A press on a result leaves focus in the box. */
results.addEventListener('mousedown', (e) => e.preventDefault());

/* ---- The line at the bottom ---- */
function showHint(name?: string | null) {
  let text = name;
  if (!text) {
    if (searching()) text = options.length ? 'Enter places it. Esc clears the search.' : '';
    else if (coarse.matches) text = 'Tap a shape to place it on the board';
    else text = 'Click a shape to place it, or drag it onto the board. Esc closes.';
  }
  hintLine.textContent = text;
}
const nameAt = (t: EventTarget | null) => (t as Element | null)?.closest('.shape-tile')?.getAttribute('aria-label');
panel.addEventListener('pointerover', (e) => { if (e.pointerType !== 'touch') showHint(nameAt(e.target)); });
panel.addEventListener('pointerleave', () => showHint());

/* ---- Keyboard: arrows through the grids, one Tab stop each ---- */
const tilesOf = (grid: Element) => all('.shape-tile', grid);
/** Make `to` the grid's one Tab stop. */
function rove(grid: Element, to: HTMLElement | undefined) {
  if (!to) return;
  for (const t of tilesOf(grid)) t.tabIndex = t === to ? 0 : -1;
}

/** The column Up and Down keep. */
let column = 0;

/** What Up and Down move between: the rows of shapes and the pack headings, top to bottom. */
function rows(): HTMLElement[][] {
  return all('.shapes-row, .shapes-head', browse)
    .filter((el) => el.closest('[hidden]') === null)
    .map((el) => (el.matches('.shapes-head') ? [el] : tilesOf(el)));
}

function focusItem(el: HTMLElement) {
  el.focus({ preventScroll: true });
  el.scrollIntoView({ block: 'nearest' });
}

panel.addEventListener('focusin', (e) => {
  const t = e.target as HTMLElement;
  const grid = t.closest('.shapes-grid');
  if (grid && t.matches('.shape-tile')) rove(grid, t);
  showHint(nameAt(t));
});

function gridKey(e: KeyboardEvent, t: HTMLElement) {
  const list = rows();
  const r = list.findIndex((row) => row.includes(t));
  if (r < 0) return;
  const isTile = t.matches('.shape-tile');
  if (e.key === 'ArrowUp' || e.key === 'ArrowDown') {
    const next = r + (e.key === 'ArrowDown' ? 1 : -1);
    if (next < 0) input.focus({ preventScroll: true });
    else if (list[next]) focusItem(list[next][Math.min(column, list[next].length - 1)]);
  } else if (isTile && (e.key === 'ArrowLeft' || e.key === 'ArrowRight')) {
    const tiles = tilesOf(t.closest('.shapes-grid')!);
    const to = tiles[tiles.indexOf(t) + (e.key === 'ArrowRight' ? 1 : -1)];
    if (to) {
      column = tilesOf(to.closest('.shapes-row')!).indexOf(to);
      focusItem(to);
    }
  } else if (isTile && (e.key === 'Home' || e.key === 'End')) {
    column = e.key === 'Home' ? 0 : list[r].length - 1;
    focusItem(list[r][column]);
  } else if (!['ArrowLeft', 'ArrowRight', 'Home', 'End'].includes(e.key)) {
    return;
  }
  e.preventDefault();
}

function searchKey(e: KeyboardEvent) {
  const composing = e.isComposing || e.keyCode === 229;
  if (e.key === 'Enter') {
    e.preventDefault();
    if (!composing && options[active] && searching()) place(options[active].dataset.shape!);
  } else if (e.key === 'ArrowDown' || e.key === 'ArrowUp') {
    if (composing) return;
    if (searching()) {
      highlight(active + (e.key === 'ArrowDown' ? 1 : -1));
    } else if (e.key === 'ArrowDown') {
      const list = rows();
      const first = list.find((row) => row[0]?.matches('.shape-tile')) ?? list[0];
      column = 0;
      if (first) focusItem(first[0]);
    }
    e.preventDefault();
  }
}

/** The panel's Tab stops, in order. */
const stops = () => all('button, input', panel).filter((el) => el.tabIndex >= 0 && el.getClientRects().length > 0);

/* No key and no clipboard action reaches the board from the panel. */
panel.addEventListener('keydown', (e) => {
  e.stopPropagation();
  const t = e.target as HTMLElement;
  if (e.key === 'Tab') {
    const list = stops();
    const i = list.indexOf(t);
    /* Past either end closes it. */
    if (e.shiftKey ? i <= 0 : i === list.length - 1) {
      e.preventDefault();
      close(true);
    }
    return;
  }
  if (e.ctrlKey || e.metaKey || e.altKey) return;
  if (t === input) searchKey(e);
  else if (t.matches('.shape-tile, .shapes-head')) gridKey(e, t);
});
for (const type of ['copy', 'cut', 'paste']) panel.addEventListener(type, (e) => e.stopPropagation());

/* ---- Dragging a shape onto the board (mouse and pen; on touch a swipe scrolls) ---- */
type Drag = { id: string; source: HTMLElement; pointerId: number; start: Point; at: Point; ghost: SVGElement | null };
let drag: Drag | null = null;
let suppressClick = false;

/** Whether a release at `p` drops the shape on the board. */
const overBoard = (p: Point) => !dialogOpen() && document.elementFromPoint(p.x, p.y) === board;

/** The shape's outline, at the size it will have on the board. */
function showGhost(d: Drag) {
  const over = overBoard(d.at);
  document.body.setAttribute('data-shape-drag', over ? 'over' : 'invalid');
  send('xtt:shape-drag', over ? d.at : {});
  if (!d.ghost) return;
  const zoom = Number(byId('zoom-level').dataset.zoom) || 1;
  /* The preview's viewBox has 4 units of room around the shape. */
  const w = (Number(d.source.dataset.w) + 8) * zoom, h = (Number(d.source.dataset.h) + 8) * zoom;
  d.ghost.setAttribute('width', String(w));
  d.ghost.setAttribute('height', String(h));
  d.ghost.style.transform = `translate(${d.at.x - w / 2}px, ${d.at.y - h / 2}px)`;
  d.ghost.style.display = over ? '' : 'none';
}
new MutationObserver(() => { if (drag?.ghost) showGhost(drag); })
  .observe(byId('zoom-level'), { attributes: true, attributeFilter: ['data-zoom'] });

function endDrag(): Drag | null {
  const d = drag;
  drag = null;
  if (!d) return null;
  if (d.source.hasPointerCapture(d.pointerId)) d.source.releasePointerCapture(d.pointerId);
  if (d.ghost) {
    d.ghost.remove();
    document.body.removeAttribute('data-shape-drag');
    send('xtt:shape-drag');
  }
  return d;
}
function cancelDrag() { endDrag(); }

panel.addEventListener('pointerdown', (e) => {
  suppressClick = false;
  const source = (e.target as Element).closest<HTMLElement>('[data-shape]');
  if (!source || e.button !== 0 || e.pointerType === 'touch') return;
  const at = { x: e.clientX, y: e.clientY };
  drag = { id: source.dataset.shape!, source, pointerId: e.pointerId, start: at, at, ghost: null };
  source.setPointerCapture(e.pointerId);
});
panel.addEventListener('pointermove', (e) => {
  if (!drag || e.pointerId !== drag.pointerId) return;
  drag.at = { x: e.clientX, y: e.clientY };
  if (!drag.ghost) {
    if (Math.hypot(drag.at.x - drag.start.x, drag.at.y - drag.start.y) <= DRAG_PX) return;
    const ghost = drag.source.querySelector('svg')!.cloneNode(true) as SVGElement;
    ghost.id = 'shapes-ghost';
    document.body.appendChild(ghost);
    drag.ghost = ghost;
    suppressClick = true;
  }
  e.preventDefault();
  showGhost(drag);
});
panel.addEventListener('pointerup', (e) => {
  if (!drag || e.pointerId !== drag.pointerId) return;
  const at = { x: e.clientX, y: e.clientY };
  const d = endDrag()!;
  if (d.ghost && overBoard(at)) place(d.id, at);
});
panel.addEventListener('pointercancel', cancelDrag);
addEventListener('blur', cancelDrag);
/* While dragging, Escape is the only key that acts: before every other listener. */
addEventListener('keydown', (e) => {
  if (!drag?.ghost) return;
  e.preventDefault();
  e.stopImmediatePropagation();
  if (e.key === 'Escape') cancelDrag();
}, true);
