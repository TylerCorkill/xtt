/* Small DOM helpers shared by the page scripts. */

/** The element with this id, which the page's markup must have. */
export function byId<T extends HTMLElement = HTMLElement>(id: string): T {
  const e = document.getElementById(id);
  if (!e) throw new Error(`#${id} missing from the page`);
  return e as T;
}

/** The first match under `root`, which the markup must have. */
export function req<T extends Element = HTMLElement>(sel: string, root: ParentNode = document): T {
  const e = root.querySelector<T>(sel);
  if (!e) throw new Error(`${sel} missing from the page`);
  return e;
}

export function all<T extends Element = HTMLElement>(sel: string, root: ParentNode = document): T[] {
  return Array.from(root.querySelectorAll<T>(sel));
}

/** `localStorage`, ignoring the errors private modes throw. */
export const store = {
  get(k: string): string | null { try { return localStorage.getItem(k); } catch { return null; } },
  set(k: string, v: string): void { try { localStorage.setItem(k, v); } catch { /* ignore */ } },
  remove(k: string): void { try { localStorage.removeItem(k); } catch { /* ignore */ } },
};

export type ToastKind = 'info' | 'success' | 'error';

/** A toast in #toasts; at most three are shown. The wasm client calls it too (as
 * `window.xtt.toast`), so a missing or empty kind/ms falls back to the defaults. */
export function toast(msg: string, kind?: ToastKind, ms?: number): void {
  const t = document.createElement('div');
  t.className = 'toast';
  t.setAttribute('data-kind', kind || 'info');
  t.textContent = msg;
  const box = byId('toasts');
  box.appendChild(t);
  while (box.children.length > 3) box.firstElementChild?.remove();
  setTimeout(() => { t.setAttribute('data-leaving', ''); setTimeout(() => t.remove(), 250); }, ms || 2500);
}

/** Index of the item a menu/list key moves focus to (Home, End, or one step, wrapping). */
export function stepIndex(key: string, i: number, n: number, next = 'ArrowDown'): number {
  if (key === 'Home') return 0;
  if (key === 'End') return n - 1;
  return (i + (key === next ? 1 : -1) + n) % n;
}

/** Copies `text`; when the Clipboard API isn't there (or refuses), selects `input` and
 * tries execCommand, or calls `fallback`. */
export function copyText(text: string, done: () => void, input?: HTMLInputElement | null, fallback?: () => void): void {
  const viaInput = () => {
    if (!input) { fallback?.(); return; }
    input.focus(); input.select();
    let copied = false;
    try { copied = document.execCommand('copy'); } catch { /* reported below */ }
    if (copied) done(); else toast('Press Ctrl+C to copy', 'info');
  };
  if (navigator.clipboard && window.isSecureContext) navigator.clipboard.writeText(text).then(done, viaInput);
  else viaInput();
}
