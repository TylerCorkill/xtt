import assert from 'node:assert/strict';
import { test } from 'node:test';

type Data = Record<string, string | number | boolean>;
type Track = (name: string, data?: Data) => void;
const page = globalThis as unknown as { document?: unknown; umami?: unknown };

/** A page with or without the tracker tag, and a fresh copy of the module. */
let loads = 0;
async function load(tagged = true) {
  const tag = new EventTarget();
  const state = { tagged };
  page.document = { getElementById: (id: string) => (state.tagged && id === 'umami-tracker' ? tag : null) };
  delete page.umami;
  const { track } = (await import(`../../frontend/src/scripts/analytics.ts?${loads++}`)) as { track: Track };
  const sent: [string, Data?][] = [];
  /** The tracker script runs, then the tag's `load` fires. */
  const arrive = () => {
    page.umami = { track: (name: string, data?: Data) => { sent.push([name, data]); } };
    tag.dispatchEvent(new Event('load'));
  };
  return { track, sent, arrive, state };
}

test('without a tag it does nothing and keeps nothing', async () => {
  const { track, sent, arrive, state } = await load(false);
  track('early');
  arrive();
  track('late');
  assert.deepEqual(sent, []);
  state.tagged = true;
  track('tagged');
  assert.deepEqual(sent, [['tagged', undefined]]);
});

test('early calls are sent in order after load, later ones at once', async () => {
  const { track, sent, arrive } = await load();
  track('a', { n: 1 });
  track('b');
  assert.deepEqual(sent, []);
  arrive();
  assert.deepEqual(sent, [['a', { n: 1 }], ['b', undefined]]);
  track('c', { ok: true });
  assert.deepEqual(sent.at(-1), ['c', { ok: true }]);
  assert.equal(sent.length, 3);
});

test('a call between the tracker running and `load` does not overtake the waiting ones', async () => {
  const { track, sent, arrive } = await load();
  track('a');
  page.umami = { track: (name: string) => { sent.push([name]); } };
  track('b');
  arrive();
  assert.deepEqual(sent.map(([name]) => name), ['a', 'b']);
});

test('at most 20 calls wait', async () => {
  const { track, sent, arrive } = await load();
  for (let i = 0; i < 25; i++) track(`e${i}`);
  arrive();
  assert.deepEqual(sent.map(([name]) => name), Array.from({ length: 20 }, (_, i) => `e${i}`));
});

test('never throws or leaves a rejected promise', async () => {
  const { track, arrive } = await load();
  track('waiting');
  arrive();
  page.umami = { track: () => { throw new Error('broken'); } };
  assert.equal(track('throws'), undefined);
  // node:test fails the test on an unhandled rejection.
  page.umami = { track: () => Promise.reject(new Error('offline')) };
  assert.equal(track('rejects'), undefined);
  await new Promise((done) => setTimeout(done, 10));
  delete page.document;
  assert.equal(track('no document'), undefined);
});
