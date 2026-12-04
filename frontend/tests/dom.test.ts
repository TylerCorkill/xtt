import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { all, byId, copyText, req, stepIndex, store, toast } from '../src/scripts/dom';

beforeEach(() => {
  document.body.innerHTML = '<div id="toasts"></div><ul id="list"><li class="a">1</li><li class="a">2</li></ul>';
});
afterEach(() => {
  vi.useRealTimers();
  vi.unstubAllGlobals();
  vi.restoreAllMocks();
  localStorage.clear();
});

describe('lookups', () => {
  it('byId', () => {
    expect(byId('list').tagName).toBe('UL');
    expect(() => byId('nope')).toThrow('#nope missing from the page');
  });
  it('req', () => {
    expect(req('li.a').textContent).toBe('1');
    expect(req('li', byId('list')).textContent).toBe('1');
    expect(() => req('.none')).toThrow('.none missing from the page');
  });
  it('all', () => {
    expect(all('li.a').map((e) => e.textContent)).toEqual(['1', '2']);
    expect(all('p')).toEqual([]);
  });
});

describe('store', () => {
  it('reads and writes localStorage', () => {
    store.set('k', 'v');
    expect(store.get('k')).toBe('v');
    store.remove('k');
    expect(store.get('k')).toBeNull();
  });
  it('ignores storage errors', () => {
    const boom = () => { throw new DOMException('denied', 'SecurityError'); };
    vi.spyOn(Storage.prototype, 'getItem').mockImplementation(boom);
    vi.spyOn(Storage.prototype, 'setItem').mockImplementation(boom);
    vi.spyOn(Storage.prototype, 'removeItem').mockImplementation(boom);
    expect(store.get('k')).toBeNull();
    expect(() => store.set('k', 'v')).not.toThrow();
    expect(() => store.remove('k')).not.toThrow();
  });
});

describe('toast', () => {
  it('shows at most three, then leaves', () => {
    vi.useFakeTimers();
    const box = byId('toasts');
    toast('one');
    expect(box.firstElementChild?.getAttribute('data-kind')).toBe('info');
    toast('two', 'success', 1000);
    toast('three', 'error');
    toast('four');
    expect(Array.from(box.children).map((c) => c.textContent)).toEqual(['two', 'three', 'four']);
    vi.advanceTimersByTime(1000);
    expect(box.children[0].hasAttribute('data-leaving')).toBe(true);
    vi.advanceTimersByTime(250);
    expect(Array.from(box.children).map((c) => c.textContent)).toEqual(['three', 'four']);
    vi.advanceTimersByTime(2500);
    expect(box.children).toHaveLength(0);
  });
});

describe('stepIndex', () => {
  it.each([
    ['Home', 2, 5, 0], ['End', 2, 5, 4], ['ArrowDown', 2, 5, 3], ['ArrowDown', 4, 5, 0],
    ['ArrowUp', 0, 5, 4], ['ArrowUp', 3, 5, 2], ['ArrowDown', -1, 5, 0], ['ArrowUp', -1, 5, 3],
  ])('%s from %i of %i → %i', (key, i, n, want) => { expect(stepIndex(key, i, n)).toBe(want); });
  it('takes another "next" key', () => {
    expect(stepIndex('ArrowRight', 1, 3, 'ArrowRight')).toBe(2);
    expect(stepIndex('ArrowLeft', 0, 3, 'ArrowRight')).toBe(2);
  });
});

describe('copyText', () => {
  const clipboard = (writeText: (t: string) => Promise<void>) => {
    vi.spyOn(navigator, 'clipboard', 'get').mockReturnValue({ writeText } as unknown as Clipboard);
  };

  it('uses the Clipboard API in a secure context', async () => {
    const writeText = vi.fn(async () => {});
    clipboard(writeText);
    vi.stubGlobal('isSecureContext', true);
    const done = vi.fn();
    copyText('hi', done);
    await vi.waitFor(() => expect(done).toHaveBeenCalled());
    expect(writeText).toHaveBeenCalledWith('hi');
  });

  it('falls back to the input and execCommand when the API refuses', async () => {
    clipboard(async () => { throw new Error('denied'); });
    vi.stubGlobal('isSecureContext', true);
    const input = document.createElement('input');
    input.value = 'hi';
    document.body.appendChild(input);
    const exec = vi.fn(() => true);
    (document as unknown as { execCommand: typeof exec }).execCommand = exec;
    const done = vi.fn();
    copyText('hi', done, input);
    await vi.waitFor(() => expect(done).toHaveBeenCalled());
    expect(exec).toHaveBeenCalledWith('copy');
    expect(document.activeElement).toBe(input);
  });

  it('toasts when execCommand throws', () => {
    vi.stubGlobal('isSecureContext', false);
    (document as unknown as { execCommand: () => never }).execCommand = () => { throw new Error('no'); };
    const input = document.createElement('input');
    document.body.appendChild(input);
    const done = vi.fn();
    copyText('hi', done, input);
    expect(done).not.toHaveBeenCalled();
    expect(byId('toasts').textContent).toBe('Press Ctrl+C to copy');
  });

  it('calls the fallback without an input', () => {
    vi.stubGlobal('isSecureContext', false);
    const fallback = vi.fn();
    copyText('hi', vi.fn(), null, fallback);
    expect(fallback).toHaveBeenCalled();
    expect(() => copyText('hi', vi.fn())).not.toThrow();
  });
});
