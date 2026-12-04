// Unit tests for the page scripts (tests/*.test.ts), in happy-dom.
// `npm test` runs them; `npm run test:coverage` (part of `make ts-coverage`) also writes
// raw V8 coverage of src/scripts/ to ../target/ts-coverage/vitest through Monocart, which
// coverage-merge.mjs merges with the Playwright run's.
import * as path from 'node:path';
import { defineConfig } from 'vitest/config';

const root = path.resolve(import.meta.dirname, '..');
const scriptPath = (p: string) => {
  const i = p.replace(/\\/g, '/').indexOf('src/scripts/');
  return i < 0 ? p : 'frontend/' + p.slice(i);
};

export default defineConfig({
  test: {
    include: ['tests/**/*.test.ts'],
    environment: 'happy-dom',
    coverage: {
      include: ['src/scripts/**/*.ts'],
      provider: 'custom',
      customProviderModule: 'vitest-monocart-coverage',
      // Vitest's own scratch dir (it would make ./coverage).
      reportsDirectory: path.join(root, 'target/ts-coverage/vitest-tmp'),
      // Read by vitest-monocart-coverage (Monocart's CoverageReportOptions).
      coverageReportOptions: {
        name: 'xtt TS coverage (vitest)',
        outputDir: path.join(root, 'target/ts-coverage/vitest'),
        baseDir: root,
        reports: ['raw', 'console-summary', 'lcovonly'],
        sourceFilter: (p: string) => /(^|\/)src\/scripts\/[^/]+\.ts$/.test(p),
        sourcePath: scriptPath,
      },
    } as Record<string, unknown>,
  },
});
