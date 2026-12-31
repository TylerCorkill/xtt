/* The shapes panel's Recent row: the last shapes placed, newest first, kept in localStorage.
 * No imports, so `node --test` can run it (tests/frontend/). */

export const RECENT_KEY = 'xtt:recent-shapes';
export const RECENT_MAX = 5;

/** The saved ids this version can show: `raw` is a JSON array, newest first; unknown,
 * repeated and non-string entries are dropped, and anything else is empty. */
export function readRecent(raw: string | null, known: ReadonlySet<string>): string[] {
  let saved: unknown;
  try { saved = JSON.parse(raw ?? '[]'); } catch { return []; }
  if (!Array.isArray(saved)) return [];
  const ids = saved.filter((id): id is string => typeof id === 'string' && known.has(id));
  return [...new Set(ids)].slice(0, RECENT_MAX);
}

/** `list` with `id` moved (or added) to the front. */
export function addRecent(list: readonly string[], id: string): string[] {
  return [id, ...list.filter((other) => other !== id)].slice(0, RECENT_MAX);
}
