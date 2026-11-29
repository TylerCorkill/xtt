// Perf probe: 5k elements, pan for ~3 s, report rAF frame-time percentiles.
// Seeds through the Rust helper `target/debug/xtt-seed` (cargo build -p xtt-integration-tests).
import { test, expect, openBoard } from './fixtures';
import { execFileSync } from 'node:child_process';
import * as fs from 'node:fs';
import * as path from 'node:path';

const seedBin = process.env.XTT_SEED_BIN ?? path.resolve(__dirname, '../../../target/debug/xtt-seed');

test('5k elements: pan frame times', async ({ alice, board, baseURL }, info) => {
  test.skip(!fs.existsSync(seedBin), `seed helper not built (${seedBin}); cargo build -p xtt-integration-tests`);
  test.setTimeout(120_000);
  const ws = baseURL!.replace(/^http/, 'ws') + `/ws/${board}`;
  execFileSync(seedBin, [ws, board, '5000'], { stdio: 'inherit' });
  await openBoard(alice, board);
  // Frame budgets are meaningless on a software rasterizer (headless Chromium's WebGL2 = SwiftShader).
  const gpu = await alice.evaluate(() => {
    const gl = document.createElement('canvas').getContext('webgl2');
    const ext = gl?.getExtension('WEBGL_debug_renderer_info');
    return String((ext && gl!.getParameter(ext.UNMASKED_RENDERER_WEBGL)) ?? gl?.getParameter(gl.RENDERER) ?? '');
  });
  test.skip(info.project.name === 'webgl2' && /swiftshader|llvmpipe|software/i.test(gpu), `software GPU (${gpu})`);
  await alice.locator('[data-action="zoom-fit"]').click().catch(() => {});
  const frames: number[] = await alice.evaluate(async () => {
    const out: number[] = [];
    let last = performance.now();
    let t0 = last;
    await new Promise<void>((done) => {
      const tick = (t: number) => {
        out.push(t - last);
        last = t;
        if (t - t0 < 3000) requestAnimationFrame(tick); else done();
      };
      requestAnimationFrame(tick);
    });
    return out;
  }).then(async (f) => f);
  // Pan concurrently in a second pass so the renderer is actually dirty every frame.
  const panFrames = await Promise.all([
    alice.evaluate(async () => {
      const out: number[] = []; let last = performance.now(); const t0 = last;
      await new Promise<void>((done) => { const tick = (t: number) => { out.push(t - last); last = t; if (t - t0 < 3000) requestAnimationFrame(tick); else done(); }; requestAnimationFrame(tick); });
      return out;
    }),
    (async () => {
      await alice.mouse.move(640, 400);
      for (let i = 0; i < 90; i++) await alice.mouse.wheel(i % 2 ? 15 : -15, 10);
    })(),
  ]).then(([f]) => f);
  const pct = (a: number[], p: number) => { const s = [...a].sort((x, y) => x - y); return s[Math.min(s.length - 1, Math.round((s.length - 1) * p))]; };
  const report = `idle p50=${pct(frames, 0.5).toFixed(1)}ms; pan p50=${pct(panFrames, 0.5).toFixed(1)}ms p95=${pct(panFrames, 0.95).toFixed(1)}ms frames=${panFrames.length}`;
  console.log(`[${info.project.name}] 5k ${report}`);
  info.annotations.push({ type: 'perf', description: report });
  // Target 60 fps on WebGPU (p95 < 16.7ms + jitter), 30 fps on WebGL2. Headless timing is noisy → soft.
  const budget = info.project.name === 'webgpu' ? 20 : 34;
  expect.soft(pct(panFrames, 0.95), `p95 pan frame time (budget ${budget}ms)`).toBeLessThan(budget);
});
