import { test as base, expect, type Page, type BrowserContext, type APIRequestContext, type TestInfo } from '@playwright/test';
import { PNG } from 'pngjs';

export type ExportedElement = {
  id: unknown;
  kind: string;
  deleted: boolean;
  text?: string;
  transform?: { x: number; y: number; w: number; h: number; rotation: number };
  [k: string]: unknown;
};

/** Set in CI: a renderer that can't start (or a webgpu project without an adapter) fails instead of skipping. */
export const requireGpu = !!process.env.XTT_E2E_REQUIRE_GPU;

/** Unique board id per test. */
export function boardId(info: TestInfo): string {
  const slug = info.title.replace(/[^a-z0-9]+/gi, '-').toLowerCase().slice(0, 24);
  return `e2e-${info.project.name}-${slug}-${Date.now().toString(36)}${Math.random().toString(36).slice(2, 6)}`;
}

export async function prepContext(ctx: BrowserContext, name: string, info: TestInfo) {
  await ctx.addInitScript((n) => {
    try { localStorage.setItem('xtt:name', n); } catch {}
  }, name);
  if (info.project.name === 'webgl2') {
    // Belt and braces: make sure the client sees no WebGPU at all.
    await ctx.addInitScript(() => {
      try { Object.defineProperty(Navigator.prototype, 'gpu', { get: () => undefined, configurable: true }); } catch {}
    });
  }
}

/** Open /b/<id> and wait until the client reports boot ready (skips if no GPU backend in this env). */
export async function openBoard(page: Page, id: string) {
  const errors: string[] = [];
  page.on('pageerror', (e) => errors.push(String(e)));
  page.on('console', (m) => { if (m.type() === 'error') errors.push(m.text()); });
  await page.goto(`/b/${id}`);
  await waitForBoard(page, errors);
  (page as any).__errors = errors;
}

/** Wait until the board page already loaded in `page` is ready and online (skips if no GPU backend). */
export async function waitForBoard(page: Page, errors: string[] = []) {
  await page.waitForFunction(() => {
    const s = document.body?.dataset.boot;
    return s === 'ready' || s === 'failed';
  }, null, { timeout: 30_000 });
  const boot = await page.evaluate(() => document.body.dataset.boot);
  if (boot === 'failed') {
    const detail = await page.locator('#fatal-detail').textContent().catch(() => '');
    const why = `renderer could not start in this environment: ${detail} ${errors.join(' | ')}`;
    // CI sets XTT_E2E_REQUIRE_GPU so a broken GPU setup fails the run instead of skipping it.
    if (requireGpu) throw new Error(why);
    base.skip(true, why);
  }
  await expect(page.locator('#conn-status')).toHaveAttribute('data-state', 'online', { timeout: 15_000 });
}

export async function selectTool(page: Page, tool: string) {
  await page.locator(`#toolbar button[data-tool="${tool}"]`).click();
  await expect(page.locator(`#toolbar button[data-tool="${tool}"]`)).toHaveAttribute('aria-pressed', 'true');
}

export async function drag(page: Page, x1: number, y1: number, x2: number, y2: number, steps = 8) {
  await page.mouse.move(x1, y1);
  await page.mouse.down();
  await page.mouse.move(x2, y2, { steps });
  await page.mouse.up();
}

export async function drawRect(page: Page, x1: number, y1: number, x2: number, y2: number) {
  await selectTool(page, 'rectangle');
  await drag(page, x1, y1, x2, y2);
}

export async function exportBoard(request: APIRequestContext, id: string): Promise<ExportedElement[]> {
  const r = await request.get(`/api/boards/${id}/export`, { headers: { accept: 'application/json' } });
  expect(r.status(), 'export status').toBe(200);
  const body = await r.json();
  return (Array.isArray(body) ? body : body.elements) as ExportedElement[];
}

export const live = (els: ExportedElement[]) => els.filter((e) => !e.deleted);

/** Wait until the server export satisfies `pred`. */
export async function expectExport(request: APIRequestContext, id: string, pred: (els: ExportedElement[]) => boolean, msg: string) {
  await expect.poll(async () => pred(await exportBoard(request, id)), { message: msg, timeout: 10_000 }).toBe(true);
}

/** Count canvas pixels in a CSS-px rect that differ from the board background. */
export async function inkPixels(page: Page, x: number, y: number, w: number, h: number): Promise<number> {
  const buf = await page.screenshot({ clip: { x, y, width: w, height: h } });
  const png = PNG.sync.read(buf);
  // Background is the most common pixel in the clip's border row.
  const at = (i: number) => [png.data[i], png.data[i + 1], png.data[i + 2]];
  const bg = at(0);
  let n = 0;
  for (let i = 0; i < png.data.length; i += 4) {
    const p = at(i);
    if (Math.abs(p[0] - bg[0]) + Math.abs(p[1] - bg[1]) + Math.abs(p[2] - bg[2]) > 40) n++;
  }
  return n;
}

type Fixtures = {
  /** Two independent users (separate contexts = separate sessionStorage client ids). */
  alice: Page;
  bob: Page;
  aliceCtx: BrowserContext;
  bobCtx: BrowserContext;
  board: string;
};

export const test = base.extend<Fixtures>({
  board: async ({}, use, info) => { await use(boardId(info)); },
  aliceCtx: async ({ browser }, use, info) => {
    const ctx = await browser.newContext({ viewport: { width: 1280, height: 800 } });
    await prepContext(ctx, 'Alice', info);
    await use(ctx);
    await ctx.close();
  },
  bobCtx: async ({ browser, playwright, launchOptions, channel, headless }, use, info) => {
    // XTT_E2E_BROWSER_PER_USER: Bob gets his own browser (and GPU process) instead of a
    // second context in Alice's.
    const own = process.env.XTT_E2E_BROWSER_PER_USER ? await playwright.chromium.launch({ ...launchOptions, channel, headless }) : null;
    const ctx = await (own ?? browser).newContext({ viewport: { width: 1280, height: 800 } });
    await prepContext(ctx, 'Bob', info);
    await use(ctx);
    await ctx.close();
    await own?.close();
  },
  alice: async ({ aliceCtx }, use) => { await use(await aliceCtx.newPage()); },
  bob: async ({ bobCtx }, use) => { await use(await bobCtx.newPage()); },
});

export { expect };

export const TOOLS: Array<[tool: string, key: string]> = [
  ['select', 'v'], ['hand', 'h'], ['rectangle', 'r'], ['ellipse', 'o'], ['diamond', 'd'],
  ['line', 'l'], ['arrow', 'a'], ['pen', 'p'], ['text', 't'], ['sticky', 's'], ['eraser', 'e'],
];

// ======================================================================================
// Accounts and board access helpers (#75: access, login, invite and boards specs).
// `accountsTest` adds a worker-scoped `xttServer(env)` that spawns a second xtt-server
// with its own temp DB and the given env overrides, for settings the shared server
// doesn't have (XTT_ALLOW_SIGNUP=0, XTT_ALLOW_UNOWNED_BOARDS=0).
// ======================================================================================
import { spawn, type ChildProcess } from 'node:child_process';
import * as acctFs from 'node:fs';
import * as acctNet from 'node:net';
import * as acctOs from 'node:os';
import * as acctPath from 'node:path';
import type { APIResponse } from '@playwright/test';

/** The base URL of the shared server the config started (or `XTT_E2E_URL`). */
export function mainBase(info: TestInfo): string {
  return String(info.project.use.baseURL);
}

/** A unique user name (dev login creates it on first use). */
export function userName(info: TestInfo, who: string): string {
  return `${who} ${info.project.name} ${Date.now().toString(36)}${Math.random().toString(36).slice(2, 6)}`;
}

/** A JSON API call with the same-site `Origin` that non-GET `/api` and `/auth` need. */
export function call(request: APIRequestContext, base: string, method: string, path: string, data?: unknown): Promise<APIResponse> {
  return request.fetch(new URL(path, base).toString(), {
    method,
    headers: { origin: new URL(base).origin, accept: 'application/json' },
    data,
  });
}

/** Sign in with `POST /auth/dev`; the session cookie lands in the request's context. */
export function devSignIn(request: APIRequestContext, base: string, name: string): Promise<APIResponse> {
  return call(request, base, 'POST', '/auth/dev', { name });
}

/** Sign in through /login's dev form and land on `next`. */
export async function signInUi(page: Page, name: string, next: string) {
  await page.goto(`/login?next=${encodeURIComponent(next)}`);
  await expect(page.locator('#login-providers')).toBeVisible();
  await page.locator('#login-dev-name').fill(name);
  await page.locator('#login-dev button[type=submit]').click();
  await page.waitForURL((u) => u.pathname === next);
}

/** Skip unless the shared server has dev login on. */
export async function requireDevLogin(request: APIRequestContext) {
  const cfg = await (await request.get('/api/auth/config')).json();
  base.skip(!cfg.enabled_providers.includes('dev'), 'server was started without XTT_DEV_LOGIN=1');
}

/**
 * Join board `id` over a raw WebSocket from `page` (with its cookies), without the wasm
 * client: a hand-encoded postcard `ClientMsg::Hello`. Resolves to `'welcome'` once admitted
 * (then closes), or to the close code (4401, 4403) when refused. A signed-in user joining
 * an empty, unowned board claims it, so this creates boards quickly. `page` is moved to
 * `base` first if it's on another origin.
 */
export async function joinWs(page: Page, base: string, id: string): Promise<'welcome' | number> {
  if (!page.url().startsWith(new URL(base).origin)) await page.goto(new URL('/healthz', base).toString());
  return page.evaluate((boardId) => new Promise<'welcome' | number>((resolve) => {
    const PROTOCOL_VERSION = 4; // xtt_protocol::PROTOCOL_VERSION
    const varint = (n: number) => {
      const out: number[] = [];
      while (n >= 0x80) { out.push((n % 0x80) | 0x80); n = Math.floor(n / 0x80); }
      out.push(n);
      return out;
    };
    const str = (s: string) => { const b = [...new TextEncoder().encode(s)]; return [...varint(b.length), ...b]; };
    const clientId = 1 + Math.floor(Math.random() * 0x0fff_ffff);
    // ClientMsg::Hello { version, board_id, client_id, name, last_seq: None }
    const hello = new Uint8Array([0, ...varint(PROTOCOL_VERSION), ...str(boardId), ...varint(clientId), ...str('e2e'), 0]);
    const ws = new WebSocket(location.origin.replace(/^http/, 'ws') + '/ws/' + encodeURIComponent(boardId));
    ws.binaryType = 'arraybuffer';
    ws.onopen = () => ws.send(hello);
    ws.onmessage = (e) => {
      // ServerMsg::Welcome is variant 0; a refusal is an Error followed by the close.
      if (new Uint8Array(e.data as ArrayBuffer)[0] === 0) { resolve('welcome'); ws.close(); }
    };
    ws.onclose = (e) => resolve(e.code);
  }), id);
}

/** Create a board owned by the signed-in user of `page` (claimed through a raw join). */
export async function claimBoard(page: Page, base: string, id: string) {
  expect(await joinWs(page, base, id), `claim ${id}`).toBe('welcome');
  const info = await (await call(page.request, base, 'GET', `/api/boards/${id}`)).json();
  expect(info, `${id} claimed`).toMatchObject({ owned: true, role: 'owner', visibility: 'private' });
}

/** Make an invite link for `id` (the owner's request) → `{id, url: "/i/<token>"}`. */
export async function createInvite(request: APIRequestContext, base: string, id: string): Promise<{ id: string; url: string }> {
  const r = await call(request, base, 'POST', `/api/boards/${id}/invites`);
  expect(r.status(), 'create invite').toBe(201);
  return r.json();
}

/** `POST /api/invites/{token}/accept` for an invite's `/i/<token>` path. */
export function acceptInvite(request: APIRequestContext, base: string, inviteUrl: string): Promise<APIResponse> {
  const token = inviteUrl.replace(/^.*\/i\//, '');
  return call(request, base, 'POST', `/api/invites/${token}/accept`);
}

export type XttServer = { url: string; db: string; stop: () => Promise<void> };
/** `fresh`: not shared with other tests (one you'll stop); `db`: reuse that database. */
type ServerOpts = { db?: string; fresh?: boolean };

const repoRoot = acctPath.resolve(__dirname, '../../..');
const serverBin = process.env.XTT_SERVER_BIN ?? acctPath.join(repoRoot, 'target/debug/xtt-server');

function freePort(): Promise<number> {
  return new Promise((resolve, reject) => {
    const s = acctNet.createServer();
    s.once('error', reject);
    s.listen(0, '127.0.0.1', () => {
      const port = (s.address() as acctNet.AddressInfo).port;
      s.close(() => resolve(port));
    });
  });
}

function stopChild(child: ChildProcess): Promise<void> {
  if (child.exitCode !== null || child.signalCode !== null) return Promise.resolve();
  return new Promise((resolve) => {
    const kill = setTimeout(() => child.kill('SIGKILL'), 5_000);
    child.once('exit', () => { clearTimeout(kill); resolve(); });
    child.kill('SIGTERM');
  });
}

type SpawnedServer = XttServer & { dir?: string };

/** Spawn xtt-server on a free port with dev login, a secret key and `env`; wait for /healthz. */
async function spawnServer(env: Record<string, string>, opts: ServerOpts): Promise<SpawnedServer> {
  if (!acctFs.existsSync(serverBin)) throw new Error(`server binary not built (${serverBin}): cargo build -p xtt-server`);
  const dir = opts.db ? undefined : acctFs.mkdtempSync(acctPath.join(acctOs.tmpdir(), 'xtt-e2e-2nd-'));
  const db = opts.db ?? acctPath.join(dir!, 'xtt.db');
  const port = await freePort();
  const url = `http://127.0.0.1:${port}`;
  let log = '';
  const child = spawn(serverBin, [], {
    cwd: repoRoot,
    env: {
      ...process.env,
      XTT_ADDR: `127.0.0.1:${port}`,
      XTT_DB: db,
      XTT_WEB_DIR: acctPath.join(repoRoot, 'web'),
      XTT_DEV_LOGIN: '1',
      XTT_SECRET_KEY: Buffer.alloc(32, 9).toString('base64'),
      RUST_LOG: 'warn',
      ...env,
    },
    stdio: ['ignore', 'pipe', 'pipe'],
  });
  child.stdout?.on('data', (d) => { log += d; });
  child.stderr?.on('data', (d) => { log += d; });
  const deadline = Date.now() + 30_000;
  for (;;) {
    if (child.exitCode !== null) throw new Error(`xtt-server exited (${child.exitCode}) before /healthz:\n${log}`);
    try {
      if ((await fetch(`${url}/healthz`)).ok) break;
    } catch { /* not listening yet */ }
    if (Date.now() > deadline) { await stopChild(child); throw new Error(`xtt-server not healthy in 30 s:\n${log}`); }
    await new Promise((r) => setTimeout(r, 100));
  }
  return { url, db, dir, stop: () => stopChild(child) };
}

type AccountsWorkerFixtures = {
  /**
   * A second server with `env` overrides, shared by the worker's tests with the same env
   * unless `fresh`. With `{db}`, a new one on that database (stop the one that had it first).
   */
  xttServer: (env: Record<string, string>, opts?: ServerOpts) => Promise<XttServer>;
};

type AccountsFixtures = {
  /** A new browser context (closed after the test), on `baseURL` (default: the shared server). */
  newContext: (baseURL?: string, name?: string) => Promise<BrowserContext>;
};

export const accountsTest = test.extend<AccountsFixtures, AccountsWorkerFixtures>({
  newContext: async ({ browser }, use, info) => {
    const ctxs: BrowserContext[] = [];
    await use(async (baseURL, name = 'Visitor') => {
      const ctx = await browser.newContext({ viewport: { width: 1280, height: 800 }, ...(baseURL ? { baseURL } : {}) });
      await prepContext(ctx, name, info);
      ctxs.push(ctx);
      return ctx;
    });
    for (const c of ctxs) await c.close();
  },
  xttServer: [async ({}, use) => {
    const cache = new Map<string, Promise<SpawnedServer>>();
    const started: Array<Promise<SpawnedServer>> = [];
    await use((env, opts = {}) => {
      const key = JSON.stringify(Object.entries(env).sort());
      const shared = !opts.db && !opts.fresh;
      const hit = shared ? cache.get(key) : undefined;
      if (hit) return hit;
      const s = spawnServer(env, opts);
      started.push(s);
      if (shared) cache.set(key, s);
      return s;
    });
    for (const p of started) {
      const s = await p.catch(() => null);
      if (!s) continue;
      await s.stop();
      if (s.dir) acctFs.rmSync(s.dir, { recursive: true, force: true });
    }
  }, { scope: 'worker' }],
});
// ==== end of #75 helpers =============================================================
