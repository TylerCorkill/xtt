// Merges the TS coverage of the vitest run (`npm run test:coverage`) and the Playwright run
// (XTT_TS_COVERAGE=1, tests/e2e/specs/coverage.ts) into one report of
// frontend/src/scripts/*.ts, and fails under a line-coverage floor. `make ts-coverage`
// runs it; it needs both runs' raw V8 data in ../target/ts-coverage/{vitest,e2e}/raw.
//
//   node coverage-merge.mjs [--min-lines N] [--only vitest|e2e]
//
// Writes ../target/ts-coverage/merged/{index.html (V8 report), lcov.info, summary.md} and
// prints a per-file table. Scripts neither run loads count as untested (0%).
import * as fs from 'node:fs';
import * as path from 'node:path';
import { fileURLToPath } from 'node:url';
import { CoverageReport } from 'monocart-coverage-reports';
import ts from 'typescript';

const here = path.dirname(fileURLToPath(import.meta.url));
const root = path.resolve(here, '..');
const base = path.join(root, 'target/ts-coverage');

const args = process.argv.slice(2);
const opt = (name) => { const i = args.indexOf(name); return i >= 0 ? args[i + 1] : undefined; };
const minLines = Number(opt('--min-lines') ?? 0);
const only = opt('--only');
const runs = only ? [only] : ['vitest', 'e2e'];

const inputDir = runs.map((r) => path.join(base, r, 'raw'));
for (const dir of inputDir) {
  if (!fs.existsSync(dir) || !fs.readdirSync(dir).some((f) => f.startsWith('coverage-'))) {
    console.error(`ts coverage: no data in ${path.relative(root, dir)}; run ${dir.includes('vitest')
      ? '`cd frontend && npm run test:coverage`'
      : 'the e2e with XTT_TS_COVERAGE=1 against `make web-coverage`'} first`);
    process.exit(1);
  }
}

const scriptPath = (p) => {
  const i = p.replace(/\\/g, '/').indexOf('src/scripts/');
  return i < 0 ? p : 'frontend/' + p.slice(i);
};

const outputDir = path.join(base, only ? `merged-${only}` : 'merged');
const results = await new CoverageReport({
  logging: process.env.MCR_LOG || 'info',
  name: 'xtt TS coverage' + (only ? ` (${only})` : ' (vitest + e2e)'),
  inputDir,
  outputDir,
  baseDir: root,
  reports: ['v8', 'lcovonly', 'console-details', 'markdown-summary'],
  sourcePath: scriptPath,
  // Count scripts that no run loaded, as 0%.
  all: {
    dir: path.join(here, 'src/scripts'),
    filter: (p) => p.endsWith('.ts') && !p.endsWith('.d.ts'),
    transformer: async (entry) => {
      const out = ts.transpileModule(entry.source, {
        fileName: fileURLToPath(entry.url),
        compilerOptions: { target: ts.ScriptTarget.ES2022, module: ts.ModuleKind.ESNext, sourceMap: true, inlineSources: true },
      });
      entry.source = out.outputText.replace(/\/\/# sourceMappingURL=.*\s*$/, '');
      entry.sourceMap = { ...JSON.parse(out.sourceMapText), sourceRoot: '', sources: [fileURLToPath(entry.url)] };
    },
  },
  sourceFilter: (p) => /(^|\/)src\/scripts\/[^/]+\.ts$/.test(p),
}).generate();

if (!results?.files?.length) {
  console.error('ts coverage: the merged report is empty');
  process.exit(1);
}
const pct = results.summary.lines.pct;
console.log(`ts coverage: ${pct}% of lines (${results.summary.lines.covered}/${results.summary.lines.total})` +
  ` → ${path.relative(root, outputDir)}/lcov.info`);
if (pct < minLines) {
  console.error(`ts coverage: ${pct}% of lines is under the floor of ${minLines}% (TS_COVERAGE_MIN_LINES in the Makefile)`);
  process.exit(1);
}
