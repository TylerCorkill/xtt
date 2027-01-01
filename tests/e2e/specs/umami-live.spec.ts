// The real tracker against the local build, served as https://xtt.me (docs/RELEASE.md,
// "Tracking"). The script loads live, so run this after each Umami upgrade:
//   XTT_UMAMI_LIVE=1 npx playwright test umami-live --project=webgpu --project=webgl2
//
// The one spec that contacts stats.corkill.io, and only to GET c.js. /api/c is answered here,
// xtt.me comes from the local server, WebSockets go nowhere, and any other request is
// aborted and fails the test.
import { test as base, expect, type Page } from '@playwright/test';

const SITE = 'https://xtt.me';
const SCRIPT = 'https://stats.corkill.io/c.js';
const COLLECT = 'https://stats.corkill.io/api/c';
const PRIVATE = /BOARDID123|TOKEN456|next=/i;

/* Made-up ids, signed out. Each visit arrives from another private address. */
const VISITS = [
  { path: '/b/BOARDID123', from: '/i/TOKEN456.x', url: '/board', referrer: '/invite' },
  { path: '/login?next=/b/BOARDID123', from: '/b/BOARDID123', url: '/login', referrer: '/board' },
  { path: '/i/TOKEN456.x', from: '/login?next=/b/BOARDID123', url: '/invite', referrer: '/login' },
];

type Sent = { raw: string; body: { type: string; payload: Record<string, unknown> } };
type Site = { page: Page; sent: Sent[]; refused: string[] };

/* Fetched once per worker: stats.corkill.io answers a burst of requests with a bot challenge. */
let tracker: Buffer | undefined;

const test = base.extend<{ doNotTrack: boolean; site: Site }>({
  doNotTrack: [false, { option: true }],
  site: async ({ playwright, doNotTrack }, use, info) => {
    const local = new URL(info.project.use.baseURL!);
    // XTT_E2E_URL could name production, and then "the local build" would be the live site.
    expect(['127.0.0.1', 'localhost', '[::1]'], 'XTT_E2E_URL must be a local server').toContain(local.hostname);

    const { channel, launchOptions } = info.project.use;
    const browser = await playwright.chromium.launch({
      ...launchOptions,
      channel,
      // The browser can't resolve any name, so nothing that slips past the routes below
      // gets out. c.js is fetched by Playwright, outside the browser.
      args: [...(launchOptions?.args ?? []), '--no-proxy-server', '--host-resolver-rules=MAP * ~NOTFOUND'],
    });
    const context = await browser.newContext({ serviceWorkers: 'block' });
    const sent: Sent[] = [];
    const refused: string[] = [];

    // Added after the config's empty-script route, so this one is asked first.
    await context.route(/.*/, async (route) => {
      const request = route.request();
      const url = new URL(request.url());
      const method = request.method();
      if (url.href === SCRIPT && method === 'GET') {
        if (!tracker) {
          // A redirect would be followed without asking the routes, so none is allowed.
          const response = await route.fetch({ maxRedirects: 0 });
          if (response.status() !== 200) {
            refused.push(`GET ${SCRIPT} answered ${response.status()}`);
            return route.abort();
          }
          tracker = await response.body();
        }
        return route.fulfill({ contentType: 'application/javascript; charset=utf-8', body: tracker });
      }
      if (url.href === COLLECT && method === 'POST') {
        const body = request.postData() ?? '';
        const headers = await request.allHeaders();
        sent.push({ raw: `${url.href}\n${JSON.stringify(headers)}\n${body}`, body: JSON.parse(body) });
        return route.fulfill({ status: 200, headers: { 'access-control-allow-origin': SITE }, json: {} });
      }
      if (url.origin === SITE && method === 'GET') {
        const response = await context.request.get(new URL(url.pathname + url.search, local).href, { maxRedirects: 0 });
        if (response.status() < 300 || response.status() >= 400) return route.fulfill({ response });
      }
      refused.push(`${method} ${url.href}`);
      return route.abort('blockedbyclient');
    });
    // Never connected to a server, so the board reaches nothing.
    await context.routeWebSocket(/.*/, (ws) => {
      if (new URL(ws.url()).host !== 'xtt.me') refused.push(`WebSocket ${ws.url()}`);
    });
    if (doNotTrack) {
      await context.addInitScript(() => {
        Object.defineProperty(Navigator.prototype, 'doNotTrack', { get: () => '1', configurable: true });
      });
    }

    try {
      await use({ page: await context.newPage(), sent, refused });
      expect(refused, 'requests that were neither the local build nor the tracker').toEqual([]);
    } finally {
      await browser.close();
    }
  },
});

test.skip(process.env.XTT_UMAMI_LIVE !== '1', 'contacts stats.corkill.io: set XTT_UMAMI_LIVE=1');

/** Loads a visit and waits for the real tracker, failing early if this build has no tag. */
async function visit(page: Page, path: string, from: string) {
  await page.goto(SITE + path, { referer: SITE + from });
  // Without this the page would have nothing private to leak.
  expect(await page.evaluate(() => document.referrer)).toBe(SITE + from);
  expect(await page.locator('#umami-tracker').count(), 'web/ has no tracker tag: build it with PUBLIC_UMAMI_WEBSITE_ID set').toBe(1);
  await page.waitForFunction(() => 'umami' in window && document.readyState === 'complete', null, { timeout: 15_000 });
}

test('the real tracker sends no board id or invite token', async ({ site: { page, sent } }) => {
  // The board also sends events of its own (app-ready), whenever it gets there.
  const named = (name?: string) => sent.filter((m) => m.body.payload.name === name);
  for (const [i, v] of VISITS.entries()) {
    await visit(page, v.path, v.from);
    await expect.poll(() => named().length, { message: `no view from ${v.path}` }).toBeGreaterThan(i);
  }
  await page.evaluate(() => (window as any).umami.track('live-check'));
  await expect.poll(() => named('live-check').length, { message: 'the event never arrived' }).toBe(1);
  // Anything late, a second view or a repeat.
  await page.waitForTimeout(1000);

  for (const message of sent) expect(message.raw).not.toMatch(PRIVATE);
  const got = [...named(), ...named('live-check')].map(({ body: { type, payload } }) => ({
    type, url: payload.url, referrer: payload.referrer, name: payload.name,
  }));
  const views = VISITS.map((v) => ({ type: 'event', url: v.url, referrer: v.referrer, name: undefined }));
  const last = views[views.length - 1]!;
  expect(got).toEqual([...views, { ...last, name: 'live-check' }]);
});

test.describe('with Do Not Track on', () => {
  test.use({ doNotTrack: true });

  test('the real tracker sends nothing', async ({ site: { page, sent } }) => {
    for (const v of VISITS) {
      await visit(page, v.path, v.from);
      await page.evaluate(() => (window as any).umami.track('live-check'));
      await page.waitForTimeout(1000);
    }
    expect(sent.map((m) => m.raw)).toEqual([]);
  });
});
