// Perf probes: seed a board, run one interaction, report rAF frame-time percentiles plus
// renderer stats (build_ms, re-tessellation and re-shape counts) from `window.__xtt_render_stats`,
// which the app publishes when `localStorage['xtt:stats']` is set.
//
// Seeds through the Rust helper `target/debug/xtt-seed` (cargo build -p xtt-integration-tests).
// Seed layout (see `seed_board` in tests/integration/src/lib.rs): cell i at world
// ((i % cols) * 130, (i / cols) * 90), 100×60, cols = ceil(sqrt(n)); kinds cycle
// rectangle, ellipse, diamond, freehand, text, sticky ("mixed") or text, sticky ("text").
// "hub" and "pairs" are shapes plus elbow arrows: 200 from the middle cell, or one per two cells.
//
// Each probe prints one line `[project] <probe> frame p50=… p95=… …`. Only the pan probe has a
// (soft) budget; the others record baselines for the perf pass.
import { test, expect, openBoard, selectTool } from './fixtures';
import type { Page, TestInfo } from '@playwright/test';
import { execFileSync } from 'node:child_process';
import * as fs from 'node:fs';
import * as path from 'node:path';

const seedBin = process.env.XTT_SEED_BIN ?? path.resolve(__dirname, '../../../target/debug/xtt-seed');

type Stats = {
  backend: string;
  build_ms: number;
  frames: number;
  elements: number;
  total_build_ms: number;
  total_cpu_ms: number;
  total_retess: number;
  total_reshaped: number;
  camera: { x: number; y: number; zoom: number };
  store_elements: number;
  selected: number;
};

async function stats(page: Page): Promise<Stats> {
  const s = await page.evaluate(() => (window as any).__xtt_render_stats as string | undefined);
  expect(s, 'window.__xtt_render_stats (is the xtt:stats flag honoured?)').toBeTruthy();
  return JSON.parse(s!);
}

/** Wait for a few animation frames so pending input is drained and rendered. */
async function settle(page: Page, frames = 5) {
  await page.evaluate((n) => new Promise<void>((done) => {
    let i = 0;
    const tick = () => (++i >= n ? done() : requestAnimationFrame(tick));
    requestAnimationFrame(tick);
  }), frames);
}

async function waitFor(page: Page, what: string, pred: (s: Stats) => boolean, timeout = 60_000) {
  await expect.poll(async () => pred(await stats(page)), { message: what, timeout }).toBe(true);
}

/** Seed `n` elements, open the board with stats on, zoom to fit. Skips on software GPUs. */
async function setup(page: Page, board: string, baseURL: string, info: TestInfo, n: number, mix: 'mixed' | 'text' | 'hub' | 'pairs' | 'bent' = 'mixed') {
  test.skip(!fs.existsSync(seedBin), `seed helper not built (${seedBin}); cargo build -p xtt-integration-tests`);
  const ws = baseURL.replace(/^http/, 'ws') + `/ws/${board}`;
  execFileSync(seedBin, [ws, board, String(n), mix], { stdio: 'inherit' });
  await page.addInitScript(() => { try { localStorage.setItem('xtt:stats', '1'); } catch {} });
  await openBoard(page, board);
  // Frame budgets are meaningless on a software rasterizer (headless Chromium's WebGL2 = SwiftShader).
  const gpu = await page.evaluate(() => {
    const gl = document.createElement('canvas').getContext('webgl2');
    const ext = gl?.getExtension('WEBGL_debug_renderer_info');
    return String((ext && gl!.getParameter(ext.UNMASKED_RENDERER_WEBGL)) ?? gl?.getParameter(gl.RENDERER) ?? '');
  });
  test.skip(info.project.name === 'webgl2' && /swiftshader|llvmpipe|software/i.test(gpu), `software GPU (${gpu})`);
  const total = n + (mix === 'hub' ? 200 : mix === 'pairs' ? n / 2 : 0);
  await waitFor(page, `store holds ${total} elements`, (s) => s.store_elements >= total);
  await page.locator('[data-action="zoom-fit"]').click();
  await settle(page);
}

const cols = (n: number) => Math.ceil(Math.sqrt(n));
/** World-space centre of seeded cell `i`. */
const cellCenter = (i: number, n: number) => ({ x: (i % cols(n)) * 130 + 50, y: Math.floor(i / cols(n)) * 90 + 30 });

/** World → page coordinates using the camera from the stats and the canvas offset. */
async function toPage(page: Page, w: { x: number; y: number }) {
  const { camera } = await stats(page);
  const r = await page.locator('#board').boundingBox();
  return { x: r!.x + (w.x - camera.x) * camera.zoom, y: r!.y + (w.y - camera.y) * camera.zoom };
}

/** Fails if a pointer at (x, y) would land on DOM chrome instead of the canvas. */
async function expectCanvasAt(page: Page, x: number, y: number) {
  const id = await page.evaluate(([px, py]) => document.elementFromPoint(px, py)?.id ?? '', [x, y]);
  expect(id, `canvas should be under (${x.toFixed(0)}, ${y.toFixed(0)})`).toBe('board');
}

const pct = (a: number[], p: number) => {
  if (!a.length) return NaN;
  const s = [...a].sort((x, y) => x - y);
  return s[Math.min(s.length - 1, Math.round((s.length - 1) * p))];
};

type ProbeResult = { frameP50: number; frameP95: number; retess: number; report: string };

/**
 * Run `action` while sampling every rAF: frame deltas, and `build_ms` of each newly rendered
 * frame. Totals (renders, re-tessellations, re-shapes, build ms) are diffed over the action.
 */
async function probe(page: Page, info: TestInfo, label: string, action: () => Promise<void>): Promise<ProbeResult> {
  const before = await stats(page);
  await page.evaluate(() => {
    const p = { frames: [] as number[], builds: [] as number[], done: false };
    (window as any).__probe = p;
    let last = performance.now();
    let seen = -1;
    const tick = (t: number) => {
      p.frames.push(t - last);
      last = t;
      const raw = (window as any).__xtt_render_stats as string | undefined;
      if (raw) {
        const s = JSON.parse(raw);
        if (s.frames !== seen) {
          if (seen >= 0) p.builds.push(s.build_ms);
          seen = s.frames;
        }
      }
      if (!p.done) requestAnimationFrame(tick);
    };
    requestAnimationFrame(tick);
  });
  const t0 = Date.now();
  await action();
  const wall = Date.now() - t0;
  await settle(page, 3);
  const { frames, builds } = await page.evaluate(() => {
    const p = (window as any).__probe;
    p.done = true;
    return { frames: p.frames.slice(1) as number[], builds: p.builds as number[] };
  });
  const after = await stats(page);
  const renders = after.frames - before.frames;
  const f = (x: number) => (Number.isFinite(x) ? x.toFixed(1) : '-');
  const report =
    `frame p50=${f(pct(frames, 0.5))}ms p95=${f(pct(frames, 0.95))}ms max=${f(pct(frames, 1))}ms frames=${frames.length} wall=${wall}ms; ` +
    `build p50=${f(pct(builds, 0.5))}ms p95=${f(pct(builds, 0.95))}ms avg=${f((after.total_build_ms - before.total_build_ms) / Math.max(1, renders))}ms; ` +
    `renders=${renders} retess=${after.total_retess - before.total_retess} reshaped=${after.total_reshaped - before.total_reshaped} ` +
    `visible=${after.elements} backend=${after.backend}`;
  console.log(`[${info.project.name}] ${label} ${report}`);
  info.annotations.push({ type: 'perf', description: `${label}: ${report}` });
  return { frameP50: pct(frames, 0.5), frameP95: pct(frames, 0.95), retess: after.total_retess - before.total_retess, report };
}

/**
 * Let go of the pointer and time the frames until the released arrows are all routed: the
 * app renders every frame that routes something, so they are done at the last rendered one.
 */
async function releaseRoutes(page: Page) {
  await page.evaluate(() => {
    const p = { frames: [] as { at: number; dt: number; rendered: boolean }[], from: 0, done: false };
    (window as any).__release = p;
    let last = performance.now();
    let seen = -1;
    const tick = (t: number) => {
      const raw = (window as any).__xtt_render_stats as string | undefined;
      const n = raw ? JSON.parse(raw).frames : -1;
      if (p.from) p.frames.push({ at: t, dt: t - last, rendered: n !== seen });
      seen = n;
      last = t;
      if (!p.done) requestAnimationFrame(tick);
    };
    requestAnimationFrame(tick);
    window.addEventListener('pointerup', () => { p.from = performance.now(); }, { once: true, capture: true });
  });
  await page.mouse.up();
  // Done when nothing has been rendered for half a second.
  await page.waitForFunction(() => {
    const f = (window as any).__release.frames as { at: number; rendered: boolean }[];
    const lastRender = f.findLast((x) => x.rendered);
    return !!lastRender && f[f.length - 1].at - lastRender.at > 500;
  }, undefined, { timeout: 60_000 });
  return page.evaluate(() => {
    const p = (window as any).__release;
    p.done = true;
    const f = p.frames as { at: number; dt: number; rendered: boolean }[];
    const end = f.findLastIndex((x) => x.rendered);
    // One more: the frame after the last render carries that render's cost.
    const span = f.slice(0, end + 2);
    return { longest: Math.max(...span.map((x) => x.dt)), total: f[end].at - p.from, frames: span.length };
  });
}

test.describe('perf', () => {
  test.setTimeout(180_000);

  test('5k elements: pan frame times', async ({ alice, board, baseURL }, info) => {
    await setup(alice, board, baseURL!, info, 5000);
    const idle = await probe(alice, info, '5k idle', () => alice.waitForTimeout(1000));
    const pan = await probe(alice, info, '5k pan', async () => {
      await alice.mouse.move(640, 400);
      // Sweep right/down and back so the content stays in view (and dirty) the whole time.
      for (let i = 0; i < 90; i++) await alice.mouse.wheel(i < 45 ? 6 : -6, i < 45 ? 4 : -4);
    });
    info.annotations.push({ type: 'perf', description: `idle p50=${idle.frameP50.toFixed(1)}ms` });
    // Target 60 fps on WebGPU (p95 < 16.7ms + jitter), 30 fps on WebGL2. Headless timing is noisy → soft.
    const budget = info.project.name === 'webgpu' ? 20 : 34;
    expect.soft(pan.frameP95, `p95 pan frame time (budget ${budget}ms)`).toBeLessThan(budget);
  });

  test('5k elements: freehand stroke of ~3k points', async ({ alice, board, baseURL }, info) => {
    await setup(alice, board, baseURL!, info, 5000);
    await selectTool(alice, 'pen');
    const r = (await alice.locator('#board').boundingBox())!;
    const cx = r.x + r.width / 2, cy = r.y + r.height / 2;
    // Lissajous path, ~4 px between samples so no point is dropped as a duplicate.
    const at = (i: number) => ({ x: cx + 300 * Math.sin(i * 0.01), y: cy + 200 * Math.sin(i * 0.013) });
    for (const p of [at(0), { x: cx - 300, y: cy - 200 }, { x: cx + 300, y: cy + 200 }]) await expectCanvasAt(alice, p.x, p.y);
    await probe(alice, info, 'freehand 3k pts', async () => {
      await alice.mouse.move(at(0).x, at(0).y);
      await alice.mouse.down();
      for (let i = 1; i <= 3000; i++) await alice.mouse.move(at(i).x, at(i).y);
      await alice.mouse.up();
    });
    await waitFor(alice, 'stroke committed', (s) => s.store_elements === 5001);
  });

  test('1k selection: drag', async ({ alice, board, baseURL }, info) => {
    const n = 1000;
    const all = n + 200; // 'bent' adds 200 arrows with saved bends between the rows
    await setup(alice, board, baseURL!, info, n, 'bent');
    await waitFor(alice, `store holds ${all} elements`, (s) => s.store_elements >= all);
    await selectTool(alice, 'select');
    await alice.keyboard.press('ControlOrMeta+a');
    await waitFor(alice, `all ${all} selected`, (s) => s.selected === all);
    // Grab the sticky (always filled, so hit anywhere inside) nearest the middle of the grid.
    const mid = Math.floor(cols(n) / 2) * cols(n) + Math.floor(cols(n) / 2);
    let i = mid;
    while (i % 6 !== 5) i++;
    const start = await toPage(alice, cellCenter(i, n));
    await expectCanvasAt(alice, start.x, start.y);
    await probe(alice, info, 'drag 1k selection', async () => {
      await alice.mouse.move(start.x, start.y);
      await alice.mouse.down();
      for (let k = 1; k <= 120; k++) await alice.mouse.move(start.x + k * 2, start.y + k);
      await alice.mouse.up();
    });
    const s = await stats(alice);
    expect(s.selected, 'selection kept after drag').toBe(all);
  });

  test('hub with 200 arrows: drag', async ({ alice, board, baseURL }, info) => {
    const n = 1000;
    await setup(alice, board, baseURL!, info, n, 'hub');
    await selectTool(alice, 'select');
    const hub = cols(n) * Math.floor(cols(n) / 2) + Math.floor(cols(n) / 2);
    const start = await toPage(alice, cellCenter(hub, n));
    await expectCanvasAt(alice, start.x, start.y);
    const drag = await probe(alice, info, 'drag hub of 200', async () => {
      await alice.mouse.move(start.x, start.y);
      await alice.mouse.down();
      for (let k = 1; k <= 120; k++) await alice.mouse.move(start.x + k, start.y + k / 2);
    });
    await waitFor(alice, 'hub selected', (s) => s.selected === 1);
    // Every attached arrow was redrawn on most frames: the hub really moved.
    expect(drag.retess, 'paths re-tessellated while dragging').toBeGreaterThan(200 * 60);
    const budget = info.project.name === 'webgpu' ? 20 : 34;
    expect.soft(drag.frameP95, `p95 drag frame time (budget ${budget}ms)`).toBeLessThan(budget);
    const release = await releaseRoutes(alice);
    const report = `release longest frame=${release.longest.toFixed(1)}ms routes done in ${release.total.toFixed(0)}ms over ${release.frames} frames`;
    console.log(`[${info.project.name}] drag hub of 200 ${report}`);
    info.annotations.push({ type: 'perf', description: report });
    expect.soft(release.longest, 'longest frame from release until all routes are done').toBeLessThanOrEqual(50);
    expect.soft(release.total, 'time to route every arrow').toBeLessThanOrEqual(2000);
  });

  test('500 joined pairs: drag', async ({ alice, board, baseURL }, info) => {
    const n = 1000;
    await setup(alice, board, baseURL!, info, n, 'pairs');
    await selectTool(alice, 'select');
    await alice.keyboard.press('ControlOrMeta+a');
    await waitFor(alice, 'all selected', (s) => s.selected === n + n / 2);
    const i = cols(n) * Math.floor(cols(n) / 2) + Math.floor(cols(n) / 2) + 3; // a sticky (i % 4 == 3)
    const start = await toPage(alice, cellCenter(i, n));
    await expectCanvasAt(alice, start.x, start.y);
    await probe(alice, info, 'drag 500 joined pairs', async () => {
      await alice.mouse.move(start.x, start.y);
      await alice.mouse.down();
      for (let k = 1; k <= 120; k++) await alice.mouse.move(start.x + k * 2, start.y + k);
      await alice.mouse.up();
    });
  });

  test('5k elements: marquee select', async ({ alice, board, baseURL }, info) => {
    const n = 5000;
    await setup(alice, board, baseURL!, info, n);
    await alice.locator('[data-action="zoom-out"]').click();
    await settle(alice);
    await selectTool(alice, 'select');
    const rows = Math.ceil(n / cols(n));
    // Start bottom-right, clear of the content by more than the hit-test tolerance (screen px,
    // so large in world units at 10 % zoom); otherwise the press grabs an element and moves it.
    const m = 200;
    const a = await toPage(alice, { x: (cols(n) - 1) * 130 + 100 + m, y: (rows - 1) * 90 + 60 + m });
    const b = await toPage(alice, { x: -m, y: -m });
    await expectCanvasAt(alice, a.x, a.y);
    await probe(alice, info, 'marquee 5k', async () => {
      await alice.mouse.move(a.x, a.y);
      await alice.mouse.down();
      const steps = 120;
      for (let k = 1; k <= steps; k++) await alice.mouse.move(a.x + ((b.x - a.x) * k) / steps, a.y + ((b.y - a.y) * k) / steps);
      await alice.mouse.up();
    });
    await waitFor(alice, `marquee selected all ${n}`, (s) => s.selected === n, 10_000);
  });

  test('5k text elements: zoom', async ({ alice, board, baseURL }, info) => {
    await setup(alice, board, baseURL!, info, 5000, 'text');
    const r = (await alice.locator('#board').boundingBox())!;
    const cx = r.x + r.width / 2, cy = r.y + r.height / 2;
    await expectCanvasAt(alice, cx, cy);
    await alice.mouse.move(cx, cy);
    await probe(alice, info, 'zoom text 5k', async () => {
      await alice.keyboard.down('Control');
      // In towards readable text and back out again: each step is ×1.105 (tools::wheel
      // zooms by exp(-dy * 0.01)), so 40 steps go from the ~10 % fit to ~550 % and back.
      for (let i = 0; i < 40; i++) await alice.mouse.wheel(0, -10);
      for (let i = 0; i < 40; i++) await alice.mouse.wheel(0, 10);
      await alice.keyboard.up('Control');
    });
  });
});
