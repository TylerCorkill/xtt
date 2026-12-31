// What the board page reports about its own health: starts and failures to start.
// Nothing here uses openBoard/waitForBoard, which skip when the board doesn't start.
import { test, expect, boardId, prepContext, type Page } from './fixtures';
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
