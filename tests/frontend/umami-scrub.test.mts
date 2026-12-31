import assert from 'node:assert/strict';
import { test } from 'node:test';

const ORIGIN = 'https://xtt.me';
Object.assign(globalThis, { location: { origin: ORIGIN } });

type Payload = { url?: unknown; referrer?: unknown; name?: string; data?: object; title?: string };
type Scrub = (type: string, payload: unknown) => Payload | false;

/** A fresh copy, as on a new page load. */
let loads = 0;
async function load(): Promise<Scrub> {
  await import(`../../frontend/src/scripts/umami-scrub.js?${loads++}`);
  return (globalThis as unknown as { xttUmamiScrub: Scrub }).xttUmamiScrub;
}

const view = (url: unknown, referrer: unknown = '') => ({ url, referrer });
async function scrubbed(url: string, referrer = '') {
  const out = (await load())('event', view(url, referrer));
  assert.ok(out, `dropped: ${url} from ${referrer}`);
  return out;
}

const PAGES: [string, string][] = [
  ['/', '/board'],
  ['/b/BOARDID123', '/board'],
  ['/i/TOKEN456', '/invite'],
  ['/login?next=/b/BOARDID123', '/login'],
  ['/login?next=/i/TOKEN456', '/login'],
  ['/login?next=%2Fb%2FBOARDID123', '/login'],
  ['/boards?q=SECRET789&filter=owned', '/boards'],
  ['/account', '/account'],
];
const SECRETS = /BOARDID123|TOKEN456|SECRET789|next/i;

test('no id, token, next or search text, in the address or the referrer', async () => {
  for (const [path, clean] of PAGES) {
    const asUrl = await scrubbed(ORIGIN + path);
    assert.deepEqual(asUrl, { url: clean, referrer: '' });
    for (const referrer of [path, ORIGIN + path]) {
      const out = await scrubbed(`${ORIGIN}/account`, referrer);
      assert.equal(out.referrer, clean, referrer);
      assert.doesNotMatch(JSON.stringify(out), SECRETS);
    }
  }
});

test('page files and trailing slashes count as their page; anything else is the board', async () => {
  const cases: [string, string][] = [
    ['/index.html', '/board'], ['/invite.html', '/invite'], ['/login/', '/login'],
    ['/login.html', '/login'], ['/i/TOKEN456/', '/invite'], ['/b/BOARDID123/', '/board'],
    ['/BOARDID123', '/board'], ['/i/TOKEN456/more', '/board'], ['/x/SECRET789?q=1', '/board'],
    ['//BOARDID123', '/board'],
  ];
  for (const [path, clean] of cases) {
    assert.equal((await scrubbed(ORIGIN + path)).url, clean, path);
    assert.equal((await scrubbed(`${ORIGIN}/account`, path)).referrer, clean, path);
  }
});

test('utm values are kept; other query values and the # part are dropped', async () => {
  const out = await scrubbed(
    `${ORIGIN}/login?utm_source=x&next=/b/BOARDID123&utm_medium=a%20b#2fa`,
    '/boards?q=SECRET789&utm_campaign=y#TOKEN456',
  );
  assert.equal(out.url, '/login?utm_source=x&utm_medium=a%20b');
  assert.equal(out.referrer, '/boards?utm_campaign=y');
  assert.equal((await scrubbed(`${ORIGIN}/b/BOARDID123#BOARDID123`)).url, '/board');
});

test('an outside referrer is cut to its origin, and an empty one stays empty', async () => {
  const at = async (referrer: string) => (await scrubbed(`${ORIGIN}/`, referrer)).referrer;
  assert.equal(await at('https://example.com/b/BOARDID123?q=SECRET789#x'), 'https://example.com');
  assert.equal(await at('https://user:pw@example.com:8443/'), 'https://example.com:8443');
  assert.equal(await at('http://xtt.me/b/BOARDID123'), 'http://xtt.me');
  assert.equal(await at('android-app://com.example/BOARDID123'), '');
  assert.equal(await at(''), '');
});

test('only events get through', async () => {
  const scrub = await load();
  for (const type of ['identify', 'performance', 'error']) {
    assert.equal(scrub(type, view(`${ORIGIN}/`)), false, type);
  }
});

test('events are cleaned like views, keeping name, data and title', async () => {
  const scrub = await load();
  const payload = {
    url: `${ORIGIN}/b/BOARDID123`, referrer: '/i/TOKEN456',
    name: 'probe', data: { from: 'board' }, title: 'xtt — whiteboard',
  };
  const expected = { ...payload, url: '/board', referrer: '/invite' };
  assert.deepEqual(scrub('event', payload), expected);
  assert.deepEqual(scrub('event', payload), expected);
  assert.equal(payload.url, `${ORIGIN}/b/BOARDID123`, 'the input is not changed');
});

test('a repeated page view is dropped, whatever its query', async () => {
  const scrub = await load();
  const sent = [
    '/?utm_source=x', '/b/BOARDID123?utm_source=x', '/b/other', '/boards?utm_source=x',
    '/boards?filter=owned', '/b/BOARDID123',
  ].map((path) => scrub('event', view(ORIGIN + path)));
  assert.deepEqual(sent.map((out) => out && out.url),
    ['/board?utm_source=x', false, false, '/boards?utm_source=x', false, '/board']);
});

test('anything wrong drops the message', async () => {
  const scrub = await load();
  for (const url of ['http://', '/b/BOARDID123', 'not an address', '', undefined, 7, null]) {
    assert.equal(scrub('event', view(url)), false, String(url));
  }
  for (const referrer of ['http://', 'b/BOARDID123', 7, {}]) {
    assert.equal(scrub('event', view(`${ORIGIN}/`, referrer)), false, String(referrer));
  }
  assert.equal(scrub('event', null), false);
  assert.equal(scrub('event', { get url(): string { throw new Error('no'); } }), false);
  // A dropped view is not remembered.
  assert.ok(scrub('event', view(`${ORIGIN}/`)));
});
