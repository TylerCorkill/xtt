import assert from 'node:assert/strict';
import { test } from 'node:test';
import { addRecent, readRecent } from '../../frontend/src/scripts/recent-shapes.ts';

const known = new Set(['a', 'b', 'c', 'd', 'e', 'f']);
const read = (saved: unknown) => readRecent(JSON.stringify(saved), known);

test('newest first, without repeats', () => {
  assert.deepEqual(addRecent(['a', 'b'], 'c'), ['c', 'a', 'b']);
  assert.deepEqual(addRecent(['a', 'b', 'c'], 'c'), ['c', 'a', 'b']);
  assert.deepEqual(read(['a', 'b', 'a']), ['a', 'b']);
});

test('at most five', () => {
  assert.deepEqual(addRecent(['a', 'b', 'c', 'd', 'e'], 'f'), ['f', 'a', 'b', 'c', 'd']);
  assert.deepEqual(read(['a', 'b', 'c', 'd', 'e', 'f']), ['a', 'b', 'c', 'd', 'e']);
});

test('unknown and non-string ids are skipped before the limit, and dropped on write', () => {
  const list = read(['x', 'a', 7, null, 'b', 'c', 'd', 'y', 'e']);
  assert.deepEqual(list, ['a', 'b', 'c', 'd', 'e']);
  assert.deepEqual(addRecent(read(['x', 'a']), 'b'), ['b', 'a']);
});

test('anything but a JSON array is empty', () => {
  for (const raw of [null, '', 'nonsense', '{"a":1}', '"a"', '3', 'null']) {
    assert.deepEqual(readRecent(raw, known), []);
  }
});
