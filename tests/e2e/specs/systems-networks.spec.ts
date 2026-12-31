// The systems and cloud and the networks and security packs (XTT-42, XTT-44): found and
// placed from the shapes panel, and every shape drawn in both themes and in the PNG export
// (screenshots are test output).
import { test, expect, prepContext } from './fixtures';
import { ready, elements, settle, exportPng, contentBox, pngInk } from './finish-helpers';

const SHAPES: [string, string][] = [
  ['Server', 'sys.server'], ['Client', 'sys.client'], ['Browser', 'sys.browser'], ['Phone', 'sys.phone'],
  ['Service', 'sys.service'], ['Function', 'sys.function'], ['Container', 'sys.container'], ['Queue', 'sys.queue'],
  ['Topic', 'sys.topic'], ['Cache', 'sys.cache'], ['Object store', 'sys.object-store'],
  ['Load balancer', 'sys.load-balancer'], ['API gateway', 'sys.gateway'], ['CDN', 'sys.cdn'],
  ['Worker', 'sys.worker'], ['Scheduler', 'sys.scheduler'], ['C4 person', 'sys.c4-person'],
  ['C4 system', 'sys.c4-system'], ['C4 container', 'sys.c4-container'], ['Router', 'net.router'],
  ['Switch', 'net.switch'], ['Hub', 'net.hub'], ['Firewall', 'net.firewall'], ['Access point', 'net.access-point'],
  ['Modem', 'net.modem'], ['LAN', 'net.lan'], ['Internet', 'net.internet'], ['Workstation', 'net.workstation'],
  ['Laptop', 'net.laptop'], ['Printer', 'net.printer'], ['Rack', 'net.rack'], ['Data store', 'net.data-store'],
  ['Data process', 'net.process'], ['Key', 'net.key'], ['Lock', 'net.lock'], ['Attacker', 'net.attacker'],
  // The frames last, so that nothing is placed inside one.
  ['Region', 'sys.region'], ['Trust boundary', 'net.trust-boundary'],
];

test('every systems and networks shape is placed from the panel and drawn in both themes', async ({ page, request, board }, info) => {
  test.setTimeout(180_000);
  await prepContext(page.context(), 'Ada', info);
  await page.goto(`/b/${board}`);
  await ready(page);
  const all = () => elements(request, board);
  const count = (n: number) => expect.poll(async () => (await all()).length).toBe(n);

  for (const [i, [name, id]] of SHAPES.entries()) {
    // Eight across; the two frames along the bottom.
    const frame = i >= SHAPES.length - 2;
    const at = frame
      ? { x: 420 + (i - SHAPES.length + 2) * 400, y: 660 }
      : { x: 110 + (i % 8) * 152, y: 120 + Math.floor(i / 8) * 108 };
    await page.keyboard.press('Escape');
    await page.mouse.move(at.x, at.y);
    // The pointer is where the shape goes, so the app has to have seen it first.
    await settle(page);
    await page.keyboard.press('/');
    await page.keyboard.type(name);
    await page.keyboard.press('Enter');
    await count(i + 1);
    const placed = (await all()).find((e) => e.shape === id)!;
    expect(placed, name).toBeTruthy();
  }

  await page.keyboard.press('Escape');
  await page.mouse.move(1270, 400);
  const els = await all();
  const content = contentBox(els);
  const png = await exportPng(page, info, 'systems-networks');
  for (const e of els) expect(pngInk(png, content, e.transform), `PNG ink: ${e.shape}`).toBeGreaterThan(100);

  for (const scheme of ['light', 'dark'] as const) {
    await page.emulateMedia({ colorScheme: scheme });
    await page.screenshot({ path: info.outputPath(`${scheme}.png`) });
    await info.attach(`${scheme}.png`, { path: info.outputPath(`${scheme}.png`), contentType: 'image/png' });
  }
});
