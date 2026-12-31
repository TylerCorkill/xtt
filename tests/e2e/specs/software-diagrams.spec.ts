// The UML and database finish line (XTT-50): a class, a sequence, a state and an ER diagram
// built from the shapes panel and arrows, then looked at in every picture of them
// (screenshots are test output).
import { test, expect, prepContext, drag, type Page } from './fixtures';
import { signIn, userName, ready, pathOf, svgTexts, type El } from './finish-helpers';
import { diagram, box, pictures } from './diagram-helpers';
import type { TestInfo } from '@playwright/test';

test.use({ viewport: { width: 1600, height: 900 } });
test.setTimeout(240_000);

async function start(page: Page, board: string, info: TestInfo) {
  await prepContext(page.context(), 'Ada', info);
  await signIn(page, userName('Owner', info), `/b/${board}`);
  await ready(page);
  return diagram(page, board);
}

/** The export is the same after a reload, and the thumbnail has every text. */
async function kept(page: Page, d: ReturnType<typeof diagram>, svg: string) {
  const before = await d.all();
  await page.reload();
  await ready(page);
  expect(await d.all()).toEqual(before);
  const drawn = svgTexts(svg).join(' ').replace(/\s+/g, ' ');
  for (const e of before) {
    for (const line of (e.text ?? '').split('\n')) {
      // A table's key column is drawn apart from its names.
      for (const part of line.replace(/^(PK|FK|PK,FK) /, '$1\u0000').split('\u0000')) {
        if (part && part !== '---') expect(drawn, `thumbnail has "${part}"`).toContain(part.replace(/&/g, '&amp;'));
      }
    }
  }
}

const arrows = (els: El[]) => els.filter((e) => e.kind === 'Arrow');
const same = (a: unknown, b: unknown) => JSON.stringify(a) === JSON.stringify(b);
/** What an arrow is: the elements it joins, its heads, line and label. */
function described(els: El[]) {
  const name = (b: unknown) => {
    const id = (b as { element?: unknown } | null)?.element ?? b;
    return els.find((e) => same(e.id, id))?.text?.split('\n').find((l) => !l.startsWith('«')) ?? '?';
  };
  return arrows(els).map((a) => [
    name(a.bindings!.start), name(a.bindings!.end), a.arrowheads!.start, a.arrowheads!.end, a.stroke_style, a.text ?? '',
  ].join(' | ')).sort();
}

test('the class diagram', async ({ page, board }, info) => {
  const d = await start(page, board, info);
  const customer = await d.place('Class', { x: 420, y: 284 }, 'Customer\n---\n+ id: Uuid\n+ email: String');
  const order = await d.place('Class', { x: 800, y: 260 }, 'Order\n---\n+ id: Uuid\n– status: Status\n---\n+ place()\n+ total(): Money');
  const line = await d.place('Class', { x: 804, y: 580 }, 'OrderLine\n---\n+ sku: String\n+ quantity: u32');
  const payment = await d.place('Interface', { x: 1220, y: 284 }, '«interface»\nPaymentMethod\n---\n+ charge(sum: Money)');
  const card = await d.place('Class', { x: 1090, y: 580 }, 'Card\n---\n– token: String\n---\n+ charge(sum: Money)');
  const invoice = await d.place('Class', { x: 1400, y: 580 }, 'Invoice\n---\n– due: Date\n---\n+ charge(sum: Money)');
  let note = await d.place('Note', { x: 420, y: 580 }, 'An order keeps\nits lines');
  note = await d.stretch(note, { x: box(note).l + 210, y: box(note).t + 90 });

  const [c, o, l, p, k, i, n] = [customer, order, line, payment, card, invoice, note].map(box);
  const places = await d.arrow({ x: c.cx, y: c.cy }, { x: o.cx, y: o.cy }, { end: 'none', label: 'places' });
  await d.arrow({ x: o.cx, y: o.b - 4 }, { x: l.cx, y: l.t + 4 }, { start: 'filled-diamond', end: 'none', label: '1..*' });
  await d.arrow({ x: o.cx, y: o.cy }, { x: p.cx, y: p.cy }, { dash: 'dashed', label: '«use»' });
  await d.arrow({ x: k.cx, y: k.t }, { x: p.cx, y: p.b }, { end: 'open-triangle', dash: 'dashed' });
  await d.arrow({ x: i.cx, y: i.t }, { x: p.cx, y: p.b }, { end: 'open-triangle', dash: 'dashed' });
  await d.arrow({ x: n.cx, y: n.cy }, { x: l.cx, y: l.cy }, { end: 'none', dash: 'dashed' });
  const y = pathOf(places)[0].y;
  await d.note({ x: c.r + 10, y: y + 24 }, '1');
  await d.note({ x: o.l - 44, y: y + 24 }, '0..*');

  const expected = [
    'Customer | Order | None | None | Solid | places',
    'Order | OrderLine | FilledDiamond | None | Solid | 1..*',
    'Order | PaymentMethod | None | Arrow | Dashed | «use»',
    'Card | PaymentMethod | None | OpenTriangle | Dashed | ',
    'Invoice | PaymentMethod | None | OpenTriangle | Dashed | ',
    'An order keeps | OrderLine | None | None | Dashed | ',
  ].sort();
  expect(described(await d.all())).toEqual(expected);

  const { svg } = await pictures(page, page.request, board, info, 'class');
  await kept(page, d, svg);

  // Order and OrderLine each move; the composition keeps its label.
  for (const [e, dx, dy] of [[order, 0, -110], [line, -110, 0]] as const) {
    await d.deselect();
    const b = box(await d.get(e.id));
    await drag(page, b.l + 20, b.t + 8, b.l + 20 + dx, b.t + 8 + dy);
    await expect.poll(async () => Math.round(box(await d.get(e.id)).l)).toBe(Math.round(b.l + dx));
  }
  expect(described(await d.all())).toEqual(expected);
  await d.deselect();
  await page.screenshot({ path: info.outputPath('class-moved.png') });
});

test('the sequence diagram', async ({ page, board }, info) => {
  const d = await start(page, board, info);
  // The fragment first, so that what is inside it is over it.
  let fragment = await d.place('Fragment', { x: 450, y: 510 });
  fragment = await d.stretch(fragment, { x: 1180, y: 660 });
  await page.keyboard.press('Enter');
  const editor = page.locator('textarea#text-editor');
  await editor.fill('alt\n[in stock]\n\n\n\n\n---\n[else]');
  await page.keyboard.press('Escape');
  await expect(editor).toBeHidden();

  await d.place('Actor', { x: 420, y: 122 });
  const xs = [420, 680, 1100];
  const lifelines: El[] = [];
  for (const [i, name] of ['Customer', ': Cart', ': PaymentMethod'].entries()) {
    const l = await d.place('Lifeline', { x: xs[i], y: 330 }, name);
    lifelines.push(await d.stretch(l, { x: box(l).r, y: 750 }));
  }
  const bars: El[] = [];
  for (const [i, bottom] of [690, 690, 560].entries()) {
    const bar = await d.place('Activation', { x: xs[i], y: 290 });
    bars.push(await d.stretch(bar, { x: box(bar).r, y: bottom }));
  }

  const [from, cart, pay] = xs;
  const message = (x1: number, x2: number, y: number, label: string, reply = false) => {
    const way = Math.sign(x2 - x1) * 8;
    return d.arrow({ x: x1 + way, y }, { x: x2 - way, y },
      reply ? { dash: 'dashed', label } : { end: 'filled-triangle', label });
  };
  const messages = [
    { a: await message(from, cart, 290, 'checkout()'), y: 290, xs: [from, cart] },
    { a: await message(from, pay, 340, 'enterCard()'), y: 340, xs: [from, pay] },
    { a: await message(cart, pay, 480, 'charge(total)'), y: 480, xs: [cart, pay] },
    { a: await message(pay, cart, 535, 'ok', true), y: 535, xs: [pay, cart] },
    { a: await message(cart, from, 640, 'out of stock', true), y: 640, xs: [cart, from] },
  ];
  const level = async (shift = [0, 0, 0]) => {
    const els = await d.all();
    for (const m of messages) {
      const a = els.find((e) => same(e.id, m.a.id))!;
      const path = pathOf(a);
      expect(a.bindings!.start && a.bindings!.end, `${m.a.text} is attached`).toBeTruthy();
      expect(path, `${m.a.text} is straight`).toHaveLength(2);
      for (const [k, p] of path.entries()) {
        expect(Math.abs(p.y - m.y), `${m.a.text} height`).toBeLessThanOrEqual(1);
        const i = xs.indexOf(m.xs[k]);
        expect(Math.abs(p.x - (xs[i] + shift[i])), `${m.a.text} on its lifeline`).toBeLessThanOrEqual(9);
      }
    }
  };
  await level();

  const { svg } = await pictures(page, page.request, board, info, 'sequence');
  await kept(page, d, svg);
  await level();

  // The Cart and its bar move sideways, and its messages follow.
  await d.deselect();
  await page.mouse.click(box(lifelines[1]).l + 8, box(lifelines[1]).t + 8);
  await page.keyboard.down('Shift');
  await page.mouse.click(box(bars[1]).cx, box(bars[1]).b - 20);
  await page.keyboard.up('Shift');
  for (let i = 0; i < 5; i++) await page.keyboard.press('Shift+ArrowRight');
  await expect.poll(async () => Math.round(box(await d.get(lifelines[1].id)).cx)).toBe(cart + 50);
  await expect.poll(async () => Math.round(box(await d.get(bars[1].id)).cx)).toBe(cart + 50);
  await level([0, 50, 0]);
  await d.deselect();
  await page.screenshot({ path: info.outputPath('sequence-moved.png') });
});

test('the state diagram', async ({ page, board }, info) => {
  const d = await start(page, board, info);
  const begin = await d.place('Start', { x: 360, y: 280 });
  const placed = await d.place('State', { x: 530, y: 280 }, 'Placed');
  const choice = await d.place('Choice', { x: 710, y: 280 });
  const packing = await d.place('State', { x: 960, y: 280 }, 'Packing');
  const cancelled = await d.place('State', { x: 710, y: 500 }, 'Cancelled');
  const shipped = await d.place('State', { x: 960, y: 500 }, 'Shipped');
  const end = await d.place('End', { x: 1180, y: 500 });
  const [a, b, c, k, x, s, z] = [begin, placed, choice, packing, cancelled, shipped, end].map(box);
  const join = (p: typeof a, q: typeof a, label?: string) =>
    d.arrow({ x: p.cx, y: p.cy }, { x: q.cx, y: q.cy }, { label });
  await join(a, b);
  await join(b, c);
  await join(c, k, '[paid]');
  await join(c, x, '[declined]');
  await d.arrow({ x: k.r, y: k.cy }, { x: k.cx, y: k.t }, { label: 'add item', via: { x: k.r + 50, y: k.t - 50 } });
  await join(k, s);
  await join(s, z);

  const els = await d.all();
  expect(arrows(els).filter((e) => e.bindings?.start && e.bindings?.end)).toHaveLength(7);
  expect(arrows(els).map((e) => e.text).filter(Boolean).sort()).toEqual(['[declined]', '[paid]', 'add item']);
  const { svg } = await pictures(page, page.request, board, info, 'state');
  await kept(page, d, svg);
});

test('the entity relationship diagram', async ({ page, board }, info) => {
  const d = await start(page, board, info);
  const customers = await d.place('Table', { x: 420, y: 360 }, 'customers\n---\nPK id\nemail');
  const orders = await d.place('Table', { x: 800, y: 360 }, 'orders\n---\nPK id\nFK customer_id\nplaced_at');
  const lines = await d.place('Table', { x: 1200, y: 360 }, 'order_lines\n---\nPK id\nFK order_id\nquantity');
  const [c, o, l] = [customers, orders, lines].map(box);
  await d.arrow({ x: c.cx, y: c.cy }, { x: o.cx, y: c.cy }, { start: 'exactly-one', end: 'zero-or-many', label: 'places' });
  await d.arrow({ x: o.cx, y: c.cy }, { x: l.cx, y: c.cy }, { start: 'exactly-one', end: 'one-or-many', label: 'contains' });

  expect(described(await d.all())).toEqual([
    'customers | orders | ExactlyOne | ZeroOrMany | Solid | places',
    'orders | order_lines | ExactlyOne | OneOrMany | Solid | contains',
  ]);
  const { svg } = await pictures(page, page.request, board, info, 'er');
  await kept(page, d, svg);
});
