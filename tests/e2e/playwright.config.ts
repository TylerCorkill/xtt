// xtt browser e2e. Builds NOTHING: run `make web` (or `make web-release`: the wasm client and
// the Astro pages, into web/) and
// `cargo build -p xtt-server` first — or just `make e2e` from the repo root.
//
// Env:
//   XTT_E2E_URL   use an already-running server (e.g. http://127.0.0.1:8085) instead of spawning one;
//                 accounts.spec.ts needs it started with XTT_DEV_LOGIN=1 (and XTT_SECRET_KEY)
//   XTT_E2E_PORT  port for the spawned server (default 8086)
//   XTT_SERVER_BIN path to the server binary (default ../../target/debug/xtt-server)
//   XTT_E2E_WEBGPU_ARGS extra Chromium flags for the webgpu project (space-separated), replacing
//                 the Linux CI defaults
//   XTT_E2E_REQUIRE_GPU fail, rather than skip, when the renderer can't start or the webgpu project
//                 gets no WebGPU adapter (CI sets it)
//   XTT_TS_COVERAGE=1 collect V8 coverage of frontend/src/scripts/*.ts in the chromium projects
//                 into target/ts-coverage/e2e (needs `make web-coverage`; see specs/coverage.ts)
//   XTT_WASM_COVERAGE=1 save the wasm client's LLVM profiles (a coverage build; `make wasm-coverage`)
import { defineConfig, devices } from '@playwright/test';
import * as os from 'node:os';
import * as path from 'node:path';
import * as fs from 'node:fs';

const port = Number(process.env.XTT_E2E_PORT ?? 8086);
const external = process.env.XTT_E2E_URL;
const baseURL = external ?? `http://127.0.0.1:${port}`;
const root = path.resolve(__dirname, '../..');
const bin = process.env.XTT_SERVER_BIN ?? path.join(root, 'target/debug/xtt-server');
const dbDir = fs.mkdtempSync(path.join(os.tmpdir(), 'xtt-e2e-'));
// Linux CI runners have no GPU: WebGPU runs on mesa's software Vulkan driver (lavapipe,
// `mesa-vulkan-drivers`), which Chromium reaches through ANGLE's Vulkan backend.
const linuxCi = !!process.env.CI && process.platform === 'linux';
const webgpuCiArgs = process.env.XTT_E2E_WEBGPU_ARGS !== undefined
  ? process.env.XTT_E2E_WEBGPU_ARGS.split(/\s+/).filter(Boolean)
  : linuxCi ? ['--use-angle=vulkan', '--use-vulkan=native', '--enable-unsafe-swiftshader'] : [];

export default defineConfig({
  testDir: './specs',
  globalSetup: process.env.XTT_TS_COVERAGE === '1' || process.env.XTT_WASM_COVERAGE === '1' ? './coverage-global.ts' : undefined,
  timeout: 60_000,
  expect: { timeout: 10_000 },
  fullyParallel: true,
  workers: process.env.CI ? 2 : 4,
  retries: process.env.CI ? 1 : 0,
  reporter: [['list'], ['html', { open: 'never' }]],
  use: {
    baseURL,
    viewport: { width: 1280, height: 800 },
    trace: 'retain-on-failure',
    screenshot: 'only-on-failure',
  },
  webServer: external
    ? undefined
    : {
        command: `"${bin}"`,
        cwd: root,
        env: {
          XTT_ADDR: `127.0.0.1:${port}`,
          XTT_DB: path.join(dbDir, 'xtt.db'),
          XTT_WEB_DIR: path.join(root, 'web'),
          RUST_LOG: 'warn',
          // accounts.spec.ts signs in with `POST /auth/dev`, which needs a secret key.
          XTT_DEV_LOGIN: '1',
          XTT_SECRET_KEY: Buffer.alloc(32, 7).toString('base64'),
        },
        url: `${baseURL}/healthz`,
        reuseExistingServer: !process.env.CI,
        timeout: 30_000,
      },
  projects: [
    {
      name: 'webgpu',
      use: {
        ...devices['Desktop Chrome'],
        viewport: { width: 1280, height: 800 },
        // Headed-equivalent GPU path; headless shell has no WebGPU adapter on most hosts.
        channel: 'chromium',
        launchOptions: { args: ['--enable-unsafe-webgpu', '--enable-features=Vulkan,WebGPU', '--ignore-gpu-blocklist', ...webgpuCiArgs] },
      },
      metadata: { backend: 'webgpu' },
    },
    {
      name: 'webgl2',
      use: {
        ...devices['Desktop Chrome'],
        viewport: { width: 1280, height: 800 },
        launchOptions: { args: ['--disable-webgpu', '--disable-features=WebGPU'] },
      },
      metadata: { backend: 'webgl2' },
    },
    {
      // Firefox on WebGL2 (WebGPU pref off), nightly only: CI's PR job and `make e2e-ci` pick
      // their projects with --project. The WebGPU-only specs are left out.
      name: 'firefox',
      testIgnore: [/safari\.spec\.ts/, /perf\.spec\.ts/],
      use: {
        ...devices['Desktop Firefox'],
        viewport: { width: 1280, height: 800 },
        launchOptions: { firefoxUserPrefs: { 'dom.webgpu.enabled': false } },
      },
      metadata: { backend: 'webgl2' },
    },
    {
      // Safari: WebKit's WebGPU. Only the Safari-gap specs for now.
      name: 'webkit',
      testMatch: /safari\.spec\.ts/,
      use: { ...devices['Desktop Safari'], viewport: { width: 1280, height: 800 } },
      metadata: { backend: 'webgpu' },
    },
  ],
});
