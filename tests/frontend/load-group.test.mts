import assert from 'node:assert/strict';
import { test } from 'node:test';
import { loadGroup } from '../../frontend/src/scripts/load-group.ts';

test('each load group includes its lower bound', () => {
  assert.deepEqual([0, 1999, 2000, 4999, 5000, 14999, 15000].map(loadGroup), [
    '<2s', '<2s', '2–5s', '2–5s', '5–15s', '5–15s', '>15s',
  ]);
});
