/* The Shapes menu (#shape-menu): open, close and keys. The wasm client fills it from the
 * shape catalogue, enables the button and acts on the chosen item: a click arms the shape,
 * a keyboard activation places it (DESIGN.md §DOM contract). A stopgap until the shapes
 * panel. */
import { all, byId } from './dom';

const btn = byId('btn-shapes');
const menu = byId('shape-menu');
const COLUMNS = 3;

const items = () => all('[role=menuitemradio]', menu);
const board = () => document.getElementById('board');

function setOpen(open: boolean) {
  const opening = open && menu.hidden;
  menu.hidden = !open;
  btn.setAttribute('aria-expanded', String(open));
  if (!opening) return;
  const r = btn.getBoundingClientRect();
  const top = r.bottom + 6;
  menu.style.maxHeight = `${innerHeight - top - 8}px`;
  menu.style.left = `${Math.max(8, Math.min(r.left + r.width / 2 - menu.offsetWidth / 2, innerWidth - menu.offsetWidth - 8))}px`;
  menu.style.top = `${top}px`;
  (menu.querySelector<HTMLElement>('[aria-checked=true]') ?? items()[0])?.focus();
}

btn.addEventListener('click', () => setOpen(Boolean(menu.hidden)));
btn.addEventListener('keydown', (e) => {
  if (e.key === 'ArrowDown') { e.preventDefault(); setOpen(true); }
  /* Keys stay out of the canvas shortcuts; Enter and Space still click the button. */
  if (e.key === 'ArrowDown' || e.key === 'Enter' || e.key === ' ') e.stopPropagation();
  if (e.key === 'Escape') setOpen(false);
});

menu.addEventListener('click', (e) => {
  if (!(e.target as Element).closest('[data-shape]')) return;
  setOpen(false);
  board()?.focus({ preventScroll: true });
});

menu.addEventListener('keydown', (e) => {
  e.stopPropagation();
  if (e.key === 'Escape' || e.key === 'Tab') {
    /* Tab goes on from the button. */
    btn.focus();
    setOpen(false);
    if (e.key === 'Escape') e.preventDefault();
    return;
  }
  const bs = items();
  const i = bs.indexOf(document.activeElement as HTMLElement);
  const to: Record<string, number> = {
    ArrowLeft: i - 1, ArrowRight: i + 1, ArrowUp: i - COLUMNS, ArrowDown: i + COLUMNS, Home: 0, End: bs.length - 1,
  };
  if (!(e.key in to)) return;
  e.preventDefault();
  /* Stops at the edges. */
  bs[to[e.key]]?.focus();
});

document.addEventListener('pointerdown', (e) => {
  const t = e.target as Node;
  if (!menu.hidden && !menu.contains(t) && !btn.contains(t)) setOpen(false);
}, true);
byId('toolbar').addEventListener('scroll', () => setOpen(false));
addEventListener('resize', () => setOpen(false));
