// Markdown table of the perf probes, for the nightly workflow's job summary.
//
//   node perf-summary.mjs perf-report.json >> "$GITHUB_STEP_SUMMARY"
//
// Reads Playwright's JSON report (PLAYWRIGHT_JSON_OUTPUT_NAME) of specs/perf.spec.ts and prints
// each probe's frame-time line (the `perf` annotations `probe()` adds). The budget itself is
// the spec's `expect.soft` on the 5k pan p95 (20 ms WebGPU, 34 ms WebGL2), so this only reports.
import * as fs from 'node:fs';

const file = process.argv[2];
if (!file || !fs.existsSync(file)) {
  console.log('### Perf\n\nNo Playwright JSON report: the perf specs did not run.');
  process.exit(0);
}
const report = JSON.parse(fs.readFileSync(file, 'utf8'));
const rows = [];
const walk = (suite) => {
  for (const s of suite.suites ?? []) walk(s);
  for (const spec of suite.specs ?? []) {
    for (const t of spec.tests ?? []) {
      // The last attempt is the one that counts (CI retries once).
      const r = t.results?.[t.results.length - 1];
      const notes = [...(r?.annotations ?? []), ...(t.annotations ?? [])].filter((a) => a.type === 'perf');
      const seen = new Set();
      for (const a of notes) {
        const m = /^(.+?): frame p50=(\S+)ms p95=(\S+)ms max=(\S+)ms frames=(\d+) wall=(\d+)ms; build p50=(\S+)ms p95=(\S+)ms avg=(\S+)ms; renders=(\d+) retess=(\d+) reshaped=(\d+) visible=(\d+) backend=(\S+)/.exec(a.description);
        if (!m || seen.has(m[1])) continue;
        seen.add(m[1]);
        rows.push([t.projectName, ...m.slice(1, 4), m[4], m[7], m[8], m[10], m[11], m[12], m[14], r?.status ?? t.status]);
      }
      if (!notes.length) rows.push([t.projectName, spec.title, '-', '-', '-', '-', '-', '-', '-', '-', '-', r?.status ?? t.status]);
    }
  }
};
for (const s of report.suites ?? []) walk(s);

console.log('### Perf: rAF frame times (ms)\n');
console.log('| project | probe | frame p50 | frame p95 | frame max | build p50 | build p95 | renders | retess | reshaped | backend | test |');
console.log('|---|---|---|---|---|---|---|---|---|---|---|---|');
for (const r of rows) console.log(`| ${r.join(' | ')} |`);
console.log('\nBudget: 5k pan frame p95 under 20 ms on WebGPU, 34 ms on WebGL2 (perf.spec.ts; docs/TEST_PLAN.md §6). '
  + 'Skipped tests ran on a software GPU.');
