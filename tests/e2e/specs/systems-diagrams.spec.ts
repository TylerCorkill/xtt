// The systems and networks finish line (XTT-49): a C4 container diagram, a network and a threat
// model built from the shapes panel and arrows, then looked at in every picture of them
// (screenshots are test output).
import { test, expect, prepContext, type Page } from './fixtures';
import { signIn, userName, ready, pathOf, pathStarts, pngInk, contentBox, type El } from './finish-helpers';
import { diagram, box, pictures } from './diagram-helpers';
import type { TestInfo } from '@playwright/test';

test.use({ viewport: { width: 1600, height: 900 } });
test.setTimeout(240_000);

type D = ReturnType<typeof diagram>;

async function start(page: Page, board: string, info: TestInfo) {
  await prepContext(page.context(), 'Ada', info);
  await signIn(page, userName('Owner', info), `/b/${board}`);
  await ready(page);
  return diagram(page, board);
}

const same = (a: unknown, b: unknown) => JSON.stringify(a) === JSON.stringify(b);
const zone = (e: El) => e.shape === 'sys.region' || e.shape === 'net.trust-boundary';

/** A frame from one corner to the other, placed and then stretched. */
async function frame(d: D, name: string, label: string, x1: number, y1: number, x2: number, y2: number, w: number, h: number) {
  const f = await d.place(name, { x: x1 + w / 2, y: y1 + h / 2 });
  await d.stretch(f, { x: x2, y: y2 });
  await d.type(f.id, label);
  return f;
}

const link = (d: D, a: El, b: El, end = 'arrow') => {
  const [p, q] = [box(a), box(b)];
  return d.arrow({ x: p.cx, y: p.cy }, { x: q.cx, y: q.cy }, { end });
};

/** Everything the two tickets ask of a finished board. */
async function check(page: Page, d: D, request: Parameters<typeof pictures>[1], board: string, info: TestInfo, name: string,
  shapes: [string, string][], links: [El, El][], head: string) {
  const els = await d.all();
  const nodes = els.filter((e) => e.kind === 'Shape');
  expect(nodes.map((e) => `${e.shape} ${e.text ?? ''}`).sort()).toEqual(shapes.map(([s, t]) => `${s} ${t}`).sort());
  const drawn = els.filter((e) => e.kind === 'Arrow');
  expect(drawn).toHaveLength(links.length);
  for (const [from, to] of links) {
    const a = drawn.find((a) => [a.bindings?.start, a.bindings?.end].every((b, i) =>
      same(b, [from, to][i].id)));
    expect(a, `${from.text} to ${to.text}`).toBeTruthy();
    expect(a!.arrowheads).toEqual({ start: 'None', end: head });
    const path = pathOf(a!);
    for (const [i, q] of path.slice(1).entries()) {
      const p = path[i];
      expect(Math.min(Math.abs(p.x - q.x), Math.abs(p.y - q.y)), 'level or upright').toBeLessThan(0.01);
      for (const e of nodes.filter((e) => !zone(e) && ![from, to].some((end) => same(end.id, e.id)))) {
        const b = box(e);
        const enters = Math.min(p.x, q.x) < b.r && Math.max(p.x, q.x) > b.l && Math.min(p.y, q.y) < b.b && Math.max(p.y, q.y) > b.t;
        expect(enters, `${from.text} to ${to.text} enters ${e.text}`).toBe(false);
      }
    }
    for (const e of nodes.filter(zone)) {
      const b = box(e);
      const inside = (p: { x: number; y: number }) => p.x > b.l && p.x < b.r && p.y > b.t && p.y < b.b;
      if (inside(path[0]) !== inside(path[path.length - 1])) expect(path, 'crosses a zone straight').toHaveLength(2);
    }
  }

  const { png, svg } = await pictures(page, page.request, board, info, name);
  const content = contentBox(els);
  const starts = pathStarts(svg);
  for (const e of nodes) {
    expect(pngInk(png, content, e.transform), `PNG ink: ${e.shape}`).toBeGreaterThan(100);
    const b = box(e);
    expect(starts.some((p) => p.x >= b.l - 1 && p.x <= b.r + 1 && p.y >= b.t - 1 && p.y <= b.b + 1), `thumbnail: ${e.shape}`).toBe(true);
  }
  await page.reload();
  await ready(page);
  expect(await d.all()).toEqual(els);
}

test('the C4 container diagram', async ({ page, board }, info) => {
  const d = await start(page, board, info);
  await frame(d, 'Region', 'xtt', 560, 260, 1360, 520, 312, 208);
  const person = await d.place('C4 person', { x: 400, y: 390 }, 'Editor\n[Person]');
  const web = await d.place('C4 container', { x: 690, y: 390 }, 'Web client\n[Container: wasm]');
  const server = await d.place('C4 container', { x: 940, y: 390 }, 'Server\n[Container: axum]');
  const db = await d.place('Database', { x: 1220, y: 390 }, 'xtt.db');
  await link(d, person, web);
  await link(d, web, server);
  await link(d, server, db);
  await check(page, d, page.request, board, info, 'c4', [
    ['sys.region', 'xtt'], ['sys.c4-person', 'Editor\n[Person]'], ['sys.c4-container', 'Web client\n[Container: wasm]'],
    ['sys.c4-container', 'Server\n[Container: axum]'], ['flow.database', 'xtt.db'],
  ], [[person, web], [web, server], [server, db]], 'Arrow');
});

test('the network diagram', async ({ page, board }, info) => {
  const d = await start(page, board, info);
  await frame(d, 'Trust boundary', 'Office', 440, 130, 1480, 700, 312, 200);
  const internet = await d.place('Internet', { x: 320, y: 400 }, 'Internet');
  const router = await d.place('Router', { x: 540, y: 420 }, 'edge-1');
  const firewall = await d.place('Firewall', { x: 700, y: 420 }, 'Perimeter');
  const hub = await d.place('Switch', { x: 880, y: 420 }, 'core-sw');
  const one = await d.place('Workstation', { x: 1140, y: 240 }, 'Design-1');
  const two = await d.place('Workstation', { x: 1140, y: 425 }, 'Design-2');
  const ap = await d.place('Access point', { x: 1140, y: 580 }, 'Floor 2');
  const laptop = await d.place('Laptop', { x: 1370, y: 580 }, 'Remote');
  const links: [El, El][] = [[internet, router], [router, firewall], [firewall, hub], [hub, one], [hub, two], [hub, ap], [ap, laptop]];
  // The switch's three links leave its right side, so none crosses its label.
  for (const [a, b] of links) {
    if (a !== hub) {
      await link(d, a, b, 'none');
      continue;
    }
    const [p, q] = [box(a), box(b)];
    await d.arrow({ x: p.r - 2, y: p.cy }, { x: q.l + 2, y: b === ap ? q.t + 64 : q.t + 33 }, { end: 'none' });
  }
  await check(page, d, page.request, board, info, 'network', [
    ['net.trust-boundary', 'Office'], ['net.internet', 'Internet'], ['net.router', 'edge-1'], ['net.firewall', 'Perimeter'],
    ['net.switch', 'core-sw'], ['net.workstation', 'Design-1'], ['net.workstation', 'Design-2'],
    ['net.access-point', 'Floor 2'], ['net.laptop', 'Remote'],
  ], links, 'None');
});

test('the threat model', async ({ page, board }, info) => {
  const d = await start(page, board, info);
  await frame(d, 'Trust boundary', 'xtt', 820, 250, 1180, 640, 312, 200);
  const attacker = await d.place('Attacker', { x: 380, y: 360 }, 'Attacker');
  const browser = await d.place('Browser', { x: 640, y: 390 }, 'Browser');
  const sign = await d.place('Data process', { x: 940, y: 390 }, 'Sign\nin');
  const store = await d.place('Data store', { x: 940, y: 550 }, 'Accounts');
  await link(d, attacker, browser);
  await link(d, browser, sign);
  await link(d, sign, store);
  await check(page, d, page.request, board, info, 'threat', [
    ['net.trust-boundary', 'xtt'], ['net.attacker', 'Attacker'], ['sys.browser', 'Browser'],
    ['net.process', 'Sign\nin'], ['net.data-store', 'Accounts'],
  ], [[attacker, browser], [browser, sign], [sign, store]], 'Arrow');
});
