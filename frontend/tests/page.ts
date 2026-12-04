// Helpers for testing a page module (which runs on import) against its page's own markup.
import * as fs from 'node:fs';
import * as path from 'node:path';
import { vi } from 'vitest';

/** The body markup of src/pages/<name>.astro: frontmatter, layout tags and scripts
 * dropped, `<Icon name="x" …/>` drawn as `<svg …><use href="#i-x"/></svg>` like Icon.astro. */
export function pageMarkup(name: string): string {
  const src = fs.readFileSync(path.join(import.meta.dirname, '../src/pages', name + '.astro'), 'utf8');
  return src
    .replace(/^---[\s\S]*?\n---\n/, '')
    .replace(/<script[\s\S]*?<\/script>/g, '')
    .replace(/<\/?[A-Z][A-Za-z]*Layout\b[^>]*>/g, '')
    .replace(/<Icon\s+name="([^"]+)"([^>]*?)\s*\/>/g, '<svg$2><use href="#i-$1"></use></svg>');
}

export type Answer = { status: number; body?: unknown } | 'offline';

/** Stubs `fetch` with answers in order; past the last one (or at 'offline') it rejects. */
export function stubFetch(answers: Answer[]) {
  const queue = [...answers];
  const fetch = vi.fn(async (_url: string, _init: RequestInit) => {
    const a = queue.shift();
    if (!a || a === 'offline') throw new TypeError('offline');
    return { status: a.status, ok: a.status >= 200 && a.status < 300, json: async () => a.body };
  });
  vi.stubGlobal('fetch', fetch);
  return fetch;
}

/** Lets pending promise callbacks and timers at 0 run. */
export const flush = () => new Promise((r) => setTimeout(r, 0));

/** Opens `url` with the page's markup and runs its module afresh. */
export async function openPage(name: string, url: string, mod: () => Promise<unknown>) {
  history.replaceState(null, '', url);
  document.body.innerHTML = pageMarkup(name);
  vi.resetModules();
  await mod();
  await flush();
}
