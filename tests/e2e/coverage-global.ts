// Global setup for XTT_TS_COVERAGE=1 / XTT_WASM_COVERAGE=1 (see specs/coverage.ts): clear
// the previous run's data first; the teardown it returns writes the TS e2e report (raw V8
// data, lcov, a console summary) after. scripts/wasm-coverage.sh reports the wasm profiles.
import * as fs from 'node:fs';
import { CoverageReport } from 'monocart-coverage-reports';
import { coverageOptions, PROFRAW_DIR } from './coverage-options';

export default async function setup() {
  if (process.env.XTT_WASM_COVERAGE === '1') fs.rmSync(PROFRAW_DIR, { recursive: true, force: true });
  if (process.env.XTT_TS_COVERAGE !== '1') return;
  new CoverageReport(coverageOptions).cleanCache();
  return teardown;
}

async function teardown() {
  const mcr = new CoverageReport(coverageOptions);
  if (!mcr.hasCache()) {
    console.warn('ts coverage: no data collected (chromium projects run? `make web-coverage` built?)');
    return;
  }
  await mcr.generate();
}
