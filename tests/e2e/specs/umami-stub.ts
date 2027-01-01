// The browser tests never contact the stats server. Every context gets an empty script for
// the tracker (`keepStatsOffline`, called by playwright.config.ts); a test that wants to see
// what would be sent calls `stubUmami` before the context's first page opens.
import { chromium, test, type BrowserContext } from '@playwright/test';

export const STATS = 'https://stats.corkill.io/**';

export type UmamiMessage = {
  url: string;
  referrer: string;
  name?: string;
  data?: Record<string, string | number | boolean>;
};

export type UmamiStub = {
  messages: UmamiMessage[];
  views(): UmamiMessage[];
  events(name?: string): UmamiMessage[];
};

const script = (body: string) => ({ status: 200, contentType: 'application/javascript', body });

/**
 * Patches `launch` rather than a fixture, so it also covers `browser.newContext()` and specs
 * that take `test` from `@playwright/test`. A test can override it with its own route.
 */
export function keepStatsOffline() {
  const browserType = Object.getPrototypeOf(chromium);
  const launch = browserType.launch;
  browserType.launch = async function (this: unknown, ...args: unknown[]) {
    const browser = await launch.apply(this, args);
    const newContext = browser.newContext.bind(browser);
    browser.newContext = async (options: unknown) => {
      const ctx: BrowserContext = await newContext(options);
      await ctx.route(STATS, (route) => route.fulfill(script('')));
      return ctx;
    };
    return browser;
  };
}

/**
 * Runs in the page in place of the tracker: builds each message as the real one does and
 * records what the cleaning function returns. Ignores `data-domains` and Do Not Track.
 */
function stubTracker() {
  const w = window as any;
  const tag = document.currentScript!;
  const origin = location.origin;
  let url = location.href;
  let referrer = document.referrer;

  function send(event?: { name: string; data?: unknown }) {
    const clean = w[tag.getAttribute('data-before-send')!];
    if (typeof clean !== 'function') return;
    const ownSite = referrer === origin || referrer.startsWith(origin + '/');
    const out = clean('event', {
      website: tag.getAttribute('data-website-id'),
      hostname: location.hostname,
      title: document.title,
      url,
      referrer: ownSite ? referrer.slice(origin.length) : referrer,
      ...event,
    });
    if (out) w.__xttUmami(JSON.stringify({ url: out.url, referrer: out.referrer, name: out.name, data: out.data }));
  }

  function moved(to: string) {
    if (to === url) return;
    referrer = url;
    url = to;
    setTimeout(() => send(), 300);
  }

  function start() {
    if (document.readyState !== 'complete') return;
    document.removeEventListener('readystatechange', start);
    send();
    for (const method of ['pushState', 'replaceState'] as const) {
      const original = history[method];
      history[method] = (state: unknown, title: string, to?: string | URL | null) => {
        original.call(history, state, title, to);
        if (to) moved(new URL(to, location.href).toString());
      };
    }
    addEventListener('popstate', () => {
      if (location.href.split('#')[0] !== url.split('#')[0]) moved(location.href);
    });
  }

  w.umami = { track: async (name: string, data?: unknown) => send({ name, data }) };
  if (document.readyState === 'complete') start();
  else document.addEventListener('readystatechange', start);
}

export async function stubUmami(ctx: BrowserContext): Promise<UmamiStub> {
  const page = await ctx.request.get('/login');
  if (!(await page.text()).includes('id="umami-tracker"')) {
    test.skip(!!process.env.XTT_E2E_URL, 'the server at XTT_E2E_URL has no tracker tag');
    throw new Error('web/ has no tracker tag: build it with PUBLIC_UMAMI_WEBSITE_ID set (make e2e does)');
  }
  const messages: UmamiMessage[] = [];
  await ctx.exposeFunction('__xttUmami', (json: string) => { messages.push(JSON.parse(json)); });
  await ctx.route(STATS, (route) => route.fulfill(script(`(${stubTracker})();`)));
  return {
    messages,
    views: () => messages.filter((m) => m.name === undefined),
    events: (name) => messages.filter((m) => m.name !== undefined && (name === undefined || m.name === name)),
  };
}
