// What the board page reports about its own health: starts, failures to start, refused boards
// and lost connections.
// Nothing here uses openBoard/waitForBoard, which skip when the board doesn't start.
import { test, expect, boardId, prepContext, type Page, type BrowserContext } from './fixtures';
import { stubUmami, type UmamiStub } from './umami-stub';

const count = (umami: UmamiStub, name: string) => () => umami.events(name).length;

/** After a positive signal: give a duplicate or a stray event time to arrive. */
const settle = (page: Page) => page.waitForTimeout(500);

test.beforeEach(async ({ context }, info) => {
  await prepContext(context, 'Health', info);
});

test('a board that starts sends one app-ready', async ({ context, page }, info) => {
  const umami = await stubUmami(context);
  await page.goto(`/b/${boardId(info)}`);
  await expect(page.locator('body')).toHaveAttribute('data-boot', 'ready', { timeout: 30_000 });
  await expect.poll(count(umami, 'app-ready')).toBe(1);
  await settle(page);
  expect(umami.events('app-ready').map((e) => e.data)).toEqual([
    { renderer: info.project.metadata.backend, load: expect.stringMatching(/^(<2s|2–5s|5–15s|>15s)$/) },
  ]);
  expect(umami.events('app-failed')).toEqual([]);
});

async function failsToStart(page: Page, umami: UmamiStub, id: string) {
  await page.goto(`/b/${id}`);
  await expect(page.locator('body')).toHaveAttribute('data-boot', 'failed', { timeout: 30_000 });
  await expect.poll(count(umami, 'app-failed')).toBe(1);
  await settle(page);
  expect(umami.events('app-failed').map((e) => e.data)).toEqual([undefined]);
  expect(umami.events('app-ready')).toEqual([]);
}

test('without WebGPU or WebGL2 it sends one app-failed', async ({ context, page }, info) => {
  const umami = await stubUmami(context);
  await page.addInitScript(() => {
    Object.defineProperty(Navigator.prototype, 'gpu', { get: () => undefined, configurable: true });
    const getContext = HTMLCanvasElement.prototype.getContext;
    HTMLCanvasElement.prototype.getContext = function (this: HTMLCanvasElement, type: string, options?: unknown) {
      return /^(webgl2?|webgpu)$/.test(type) ? null : getContext.call(this, type, options);
    } as typeof getContext;
  });
  await failsToStart(page, umami, boardId(info));
});

test('wasm that does not load sends one app-failed', async ({ context, page }, info) => {
  const umami = await stubUmami(context);
  let blocked = 0;
  await page.route('**/*.wasm', (route) => {
    blocked++;
    return route.abort();
  });
  await failsToStart(page, umami, boardId(info));
  expect(blocked).toBeGreaterThan(0);
});

const online = (page: Page) =>
  expect(page.locator('#conn-status')).toHaveAttribute('data-state', 'online', { timeout: 30_000 });

test('a board that opens normally reports no refusal or lost connection', async ({ context, page }, info) => {
  const umami = await stubUmami(context);
  await page.goto(`/b/${boardId(info)}`);
  await online(page);
  await expect.poll(count(umami, 'app-ready')).toBe(1);
  await settle(page);
  expect(umami.events().map((e) => e.name)).toEqual(['app-ready']);
});

test('dropping the connection several times sends one connection-lost', async ({ context, page }, info) => {
  const umami = await stubUmami(context);
  const sockets: { close(options: { code: number }): Promise<void> }[] = [];
  await page.routeWebSocket(/\/ws\//, (ws) => {
    ws.connectToServer();
    sockets.push(ws);
  });
  await page.goto(`/b/${boardId(info)}`);
  for (let drop = 0; drop < 3; drop++) {
    await expect.poll(() => sockets.length).toBe(drop + 1);
    await online(page);
    await sockets[drop]!.close({ code: 1012 });
  }
  await expect.poll(() => sockets.length).toBe(4);
  await online(page);
  await expect.poll(count(umami, 'connection-lost')).toBe(1);
  await settle(page);
  expect(umami.events('connection-lost').map((e) => e.data)).toEqual([undefined]);
});

test('a board that never connected sends no connection-lost', async ({ context, page }, info) => {
  const umami = await stubUmami(context);
  let attempts = 0;
  await page.routeWebSocket(/\/ws\//, (ws) => {
    attempts++;
    void ws.close({ code: 1012 });
  });
  await page.goto(`/b/${boardId(info)}`);
  await expect.poll(() => attempts).toBeGreaterThan(2);
  await expect.poll(count(umami, 'app-ready')).toBe(1);
  await settle(page);
  expect(umami.events('connection-lost')).toEqual([]);
});

/** One access-refused with `data`, and no connection-lost. */
async function refusedOnce(page: Page, umami: UmamiStub, data: { gate: string; from: string }) {
  await expect(page.locator('body')).toHaveAttribute('data-gate', data.gate, { timeout: 30_000 });
  await expect.poll(count(umami, 'access-refused')).toBe(1);
  await settle(page);
  expect(umami.events('access-refused').map((e) => e.data)).toEqual([data]);
  expect(umami.events('connection-lost')).toEqual([]);
}

test('being refused at / is counted as from home', async ({ context, page }) => {
  const umami = await stubUmami(context);
  await page.routeWebSocket(/\/ws\//, (ws) => void ws.close({ code: 4401 }));
  await page.goto('/');
  await refusedOnce(page, umami, { gate: 'sign-in', from: 'home' });
  expect(new URL(page.url()).pathname).toMatch(/^\/b\//);
});

test.describe('refused on a private board', () => {
  test.beforeEach(async ({ request }) => {
    const cfg = await (await request.get('/api/auth/config')).json();
    test.skip(!!process.env.XTT_E2E_URL && !cfg.enabled_providers.includes('dev'), 'the server at XTT_E2E_URL has no dev login');
  });

  // The server refuses a write without the page's own Origin.
  const headers = (baseURL: string) => ({ origin: new URL(baseURL).origin });

  async function signIn(ctx: BrowserContext, name: string, baseURL: string) {
    const res = await ctx.request.post('/auth/dev', { data: { name }, headers: headers(baseURL) });
    expect(res.ok(), 'dev login').toBe(true);
  }

  /** Alice opens a new board, which makes it hers and private. */
  async function claim(ctx: BrowserContext, page: Page, id: string, baseURL: string) {
    await signIn(ctx, 'HealthOwner', baseURL);
    await page.goto(`/b/${id}`);
    await online(page);
    const board = await (await ctx.request.get(`/api/boards/${id}`)).json();
    expect(board).toMatchObject({ owned: true, visibility: 'private' });
  }

  test('a signed-out visitor', async ({ aliceCtx, alice, bobCtx, board, baseURL }) => {
    await claim(aliceCtx, alice, board, baseURL!);
    const umami = await stubUmami(bobCtx);
    const bob = await bobCtx.newPage();
    await bob.goto(`/b/${board}`);
    await refusedOnce(bob, umami, { gate: 'sign-in', from: 'board' });
  });

  test('a signed-in user who is not a member', async ({ aliceCtx, alice, bobCtx, board, baseURL }) => {
    await claim(aliceCtx, alice, board, baseURL!);
    const umami = await stubUmami(bobCtx);
    await signIn(bobCtx, 'HealthStranger', baseURL!);
    const bob = await bobCtx.newPage();
    await bob.goto(`/b/${board}`);
    await refusedOnce(bob, umami, { gate: 'forbidden', from: 'board' });
  });

  test('a member removed while the board is open', async ({ aliceCtx, alice, bobCtx, board, baseURL }) => {
    await claim(aliceCtx, alice, board, baseURL!);
    const invite = await (await aliceCtx.request.post(`/api/boards/${board}/invites`, { data: {}, headers: headers(baseURL!) })).json();
    await signIn(bobCtx, 'HealthMember', baseURL!);
    const joined = await bobCtx.request.post(`/api${invite.url.replace('/i/', '/invites/')}/accept`, { headers: headers(baseURL!) });
    expect(joined.ok(), 'join').toBe(true);
    const { user } = await (await bobCtx.request.get('/api/me')).json();

    const umami = await stubUmami(bobCtx);
    const bob = await bobCtx.newPage();
    await bob.goto(`/b/${board}`);
    await online(bob);
    await expect.poll(count(umami, 'app-ready')).toBe(1);
    expect(umami.events('access-refused')).toEqual([]);

    const removed = await aliceCtx.request.delete(`/api/boards/${board}/members/${user.id}`, { headers: headers(baseURL!) });
    expect(removed.status(), 'remove').toBe(204);
    await refusedOnce(bob, umami, { gate: 'forbidden', from: 'board' });
  });
});
