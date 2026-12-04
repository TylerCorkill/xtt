/* The /boards page's state and paging, without the DOM (boards.ts renders it). State lives
 * in the query string (?page=&filter=&q=); the grid/list choice in localStorage. */

export type Filter = 'all' | 'owned' | 'shared';
export type View = 'grid' | 'list';
export interface BoardsState { page: number; filter: Filter; q: string; view: View }

export const PAGE_SIZE = 12;
const FILTERS: readonly string[] = ['all', 'owned', 'shared'];

/** The state a `?page=&filter=&q=` query (and the stored view) asks for; anything
 * malformed falls back to the first page of all boards. */
export function readState(search: string, storedView: string | null): BoardsState {
  const params = new URLSearchParams(search);
  return {
    page: Math.max(1, parseInt(params.get('page') ?? '', 10) || 1),
    filter: FILTERS.includes(params.get('filter') ?? '') ? params.get('filter') as Filter : 'all',
    q: (params.get('q') || '').slice(0, 100),
    view: storedView === 'list' ? 'list' : 'grid',
  };
}

/** The page's own URL for `s`: defaults are left out. */
export function pageUrl(s: Pick<BoardsState, 'page' | 'filter' | 'q'>): string {
  const p = new URLSearchParams();
  if (s.page > 1) p.set('page', String(s.page));
  if (s.filter !== 'all') p.set('filter', s.filter);
  if (s.q) p.set('q', s.q);
  const qs = p.toString();
  return '/boards' + (qs ? '?' + qs : '');
}

/** `GET /api/boards?…` for `s`. */
export function listUrl(s: Pick<BoardsState, 'page' | 'filter' | 'q'>): string {
  const p = new URLSearchParams({ page: String(s.page), limit: String(PAGE_SIZE) });
  if (s.filter !== 'all') p.set('filter', s.filter);
  if (s.q) p.set('q', s.q);
  return '/api/boards?' + p;
}

/** Number of pages for `total` boards (at least one). */
export function pageCount(total: number): number {
  return Math.max(1, Math.ceil(total / PAGE_SIZE));
}

/** "13–24 of 30 boards". */
export function rangeText(page: number, total: number): string {
  const from = (page - 1) * PAGE_SIZE + 1, to = Math.min(page * PAGE_SIZE, total);
  return from + '–' + to + ' of ' + total + ' boards';
}

/* 1 … 4 5 6 … 20: the first, the last, and two around the current page. */
export function pageList(cur: number, count: number): (number | '…')[] {
  const out: (number | '…')[] = [];
  for (let n = 1; n <= count; n++) {
    if (n === 1 || n === count || Math.abs(n - cur) <= 1 || count <= 7) out.push(n);
    else if (out[out.length - 1] !== '…') out.push('…');
  }
  return out;
}
