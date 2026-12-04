import { describe, expect, it } from 'vitest';
import { listUrl, PAGE_SIZE, pageCount, pageList, pageUrl, rangeText, readState } from '../src/scripts/boards-state';

describe('readState', () => {
  it('defaults', () => {
    expect(readState('', null)).toEqual({ page: 1, filter: 'all', q: '', view: 'grid' });
  });
  it('reads the query and the stored view', () => {
    expect(readState('?page=3&filter=owned&q=plan', 'list')).toEqual({ page: 3, filter: 'owned', q: 'plan', view: 'list' });
    expect(readState('?filter=shared', 'grid').filter).toBe('shared');
  });
  it('falls back on malformed values', () => {
    expect(readState('?page=0&filter=mine', 'tiles')).toEqual({ page: 1, filter: 'all', q: '', view: 'grid' });
    expect(readState('?page=-4', null).page).toBe(1);
    expect(readState('?page=abc', null).page).toBe(1);
    expect(readState('?page=2.9', null).page).toBe(2);
    expect(readState('?q=' + 'x'.repeat(150), null).q).toHaveLength(100);
  });
});

describe('urls', () => {
  it('pageUrl leaves defaults out', () => {
    expect(pageUrl({ page: 1, filter: 'all', q: '' })).toBe('/boards');
    expect(pageUrl({ page: 2, filter: 'shared', q: 'a b' })).toBe('/boards?page=2&filter=shared&q=a+b');
    expect(pageUrl({ page: 1, filter: 'all', q: 'x' })).toBe('/boards?q=x');
  });
  it('listUrl always has page and limit', () => {
    expect(listUrl({ page: 1, filter: 'all', q: '' })).toBe('/api/boards?page=1&limit=' + PAGE_SIZE);
    expect(listUrl({ page: 4, filter: 'owned', q: 'z' })).toBe('/api/boards?page=4&limit=12&filter=owned&q=z');
  });
});

describe('paging', () => {
  it('pageCount', () => {
    expect(pageCount(0)).toBe(1);
    expect(pageCount(12)).toBe(1);
    expect(pageCount(13)).toBe(2);
    expect(pageCount(240)).toBe(20);
  });
  it('rangeText', () => {
    expect(rangeText(1, 30)).toBe('1–12 of 30 boards');
    expect(rangeText(3, 30)).toBe('25–30 of 30 boards');
  });
  it('pageList', () => {
    expect(pageList(1, 1)).toEqual([1]);
    expect(pageList(4, 7)).toEqual([1, 2, 3, 4, 5, 6, 7]);
    expect(pageList(1, 20)).toEqual([1, 2, '…', 20]);
    expect(pageList(5, 20)).toEqual([1, '…', 4, 5, 6, '…', 20]);
    expect(pageList(20, 20)).toEqual([1, '…', 19, 20]);
    expect(pageList(3, 8)).toEqual([1, 2, 3, 4, '…', 8]);
  });
});
