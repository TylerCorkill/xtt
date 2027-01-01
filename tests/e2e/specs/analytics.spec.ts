// The Umami tracker tag: what it looks like, what would be sent, and life without it.
import { test, expect, boardId, prepContext, waitForBoard } from './fixtures';
import { STATS, stubUmami } from './umami-stub';

test('every page defines the cleaning function before the tracker tag', async ({ context }) => {
  await stubUmami(context);
  for (const path of ['/', '/b/x', '/i/x', '/login', '/account', '/boards']) {
    const html = await (await context.request.get(path)).text();
    const tags = html.match(/<script[^>]*id="umami-tracker"[^>]*>/g) ?? [];
    expect(tags, path).toHaveLength(1);
    const tag = tags[0]!;
    for (const attribute of [
      ' async', 'src="https://stats.corkill.io/c.js"', 'data-website-id="', 'data-domains="xtt.me"',
      'data-do-not-track="true"', 'data-before-send="xttUmamiScrub"',
    ]) expect(tag, path).toContain(attribute);
    expect(tag, path).not.toMatch(/data-(errors|performance)/);
    const scrub = html.indexOf('globalThis.xttUmamiScrub =');
    expect(scrub, path).toBeGreaterThan(-1);
    expect(scrub, path).toBeLessThan(html.indexOf(tag));
  }
});

test('page views carry no board id or invite token', async ({ context, page }, info) => {
  await prepContext(context, 'Stats', info);
  const umami = await stubUmami(context);
  const paths = () => umami.views().map((v) => v.url);

  await page.goto('/');
  await page.waitForURL(/\/b\//);
  await expect.poll(paths).toEqual(['/board']);
  // The move to /b/{id} is not a second view.
  await page.waitForTimeout(500);
  expect(paths()).toEqual(['/board']);
  const origin = new URL(page.url()).origin;

  await page.goto('/b/BOARDID123', { referer: page.url() });
  await expect.poll(paths).toEqual(['/board', '/board']);
  expect(umami.views()[1].referrer).toBe('/board');

  // Signed out, the invite page leaves for /login: hold that until its view is in.
  let release!: () => void;
  const held = new Promise<void>((resolve) => { release = resolve; });
  await page.route('**/api/auth/config', async (route) => {
    await held;
    await route.continue();
  });
  await page.goto('/i/TOKEN456', { referer: `${origin}/b/BOARDID123` });
  await expect.poll(paths).toEqual(['/board', '/board', '/invite']);
  release();
  await page.waitForURL(/\/login\?next=/);
  await expect.poll(paths).toEqual(['/board', '/board', '/invite', '/login']);

  await page.goto('/login?next=/b/BOARDID123', { referer: `${origin}/i/TOKEN456` });
  await expect.poll(paths).toEqual(['/board', '/board', '/invite', '/login', '/login']);
  expect(umami.views()[4].referrer).toBe('/invite');

  expect(JSON.stringify(umami.messages)).not.toMatch(/BOARDID123|TOKEN456|next/i);
});

test('an event sent just before leaving the page is recorded', async ({ context, page }) => {
  const umami = await stubUmami(context);
  await page.goto('/login');
  await expect.poll(() => umami.views()).toHaveLength(1);
  await page.evaluate(() => {
    (window as any).umami.track('probe', { n: 1 });
    location.assign('/login?next=/b/BOARDID123');
  });
  await expect.poll(() => umami.views()).toHaveLength(2);
  expect(umami.events('probe')).toEqual([{ url: '/login', referrer: '', name: 'probe', data: { n: 1 } }]);
});

test('the board starts with the tracker blocked', async ({ context, page }, info) => {
  await prepContext(context, 'Stats', info);
  await stubUmami(context);
  let blocked = 0;
  await page.route(STATS, (route) => {
    blocked++;
    return route.abort('blockedbyclient');
  });
  const errors: string[] = [];
  page.on('pageerror', (e) => errors.push(String(e)));
  page.on('console', (m) => {
    // Chrome's own "Failed to load resource" names the blocked file.
    if (m.type() === 'error' && !m.location().url.endsWith('/c.js')) errors.push(m.text());
  });
  await page.goto(`/b/${boardId(info)}`);
  await waitForBoard(page, errors);
  expect(blocked).toBe(1);
  expect(errors).toEqual([]);
});
