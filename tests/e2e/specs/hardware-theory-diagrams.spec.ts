// The finish line of the hardware and theory packs (XTT-67): a full adder, a three-state
// automaton and a small neural network, built with the shapes panel, arrows and text, and
// checked through the board export: which shape and which pin every arrow end is on.
import { test, expect, drag, prepContext, selectTool, type Page } from './fixtures';
import {
  signIn, userName, ready, elements, dragShape, typeAt, labelSelected, settle, pictures, pathOf, contentBox, pngInk,
  svgTexts, type El,
} from './finish-helpers';
import type { APIRequestContext, TestInfo } from '@playwright/test';

/** A pin, in the coordinates of the shape's default size. */
type Pin = readonly [number, number];
/** One end of a wire: an element (by name) and its pin there; a text has none. */
type End = readonly [string, Pin?];
type Wire = { from: End; to: End };

const SIZES: Record<string, Pin> = {
  'hw.xor': [96, 64], 'hw.and': [96, 64], 'hw.or': [96, 64],
  'th.start-state': [100, 68], 'th.state': [68, 68], 'th.accepting': [68, 68], 'th.neuron': [112, 72],
};

async function open(page: Page, board: string, info: TestInfo) {
  await prepContext(page.context(), 'Ada', info);
  await signIn(page, userName('Owner', info), `/b/${board}`);
  await ready(page);
}

/** The elements of the board once there are `n`, and the one that wasn't in `before`. */
async function added(request: APIRequestContext, board: string, before: El[]) {
  await expect.poll(async () => (await elements(request, board)).length).toBe(before.length + 1);
  const after = await elements(request, board);
  const known = new Set(before.map((e) => JSON.stringify(e.id)));
  return { after, el: after.find((e) => !known.has(JSON.stringify(e.id)))! };
}

/** Builds a board, keeping each element's id under the name the wires use. */
function builder(page: Page, board: string) {
  const ids = new Map<string, string>();
  let all: El[] = [];
  const keep = async (name: string) => {
    const { after, el } = await added(page.request, board, all);
    all = after;
    ids.set(name, JSON.stringify(el.id));
  };
  const named = async () => {
    const els = await elements(page.request, board);
    return (name: string) => els.find((e) => JSON.stringify(e.id) === ids.get(name))!;
  };
  return {
    ids, keep, named,
    async shape(name: string, query: string, id: string, x: number, y: number) {
      await dragShape(page, query, id, x, y);
      await page.keyboard.press('Escape');
      await keep(name);
    },
    async text(name: string, x: number, y: number, label = name) {
      await typeAt(page, x, y, label);
      await keep(name);
    },
    /** Draw each wire from its source's pin (or middle) to its target's. */
    async wire(wires: Wire[], first = 0) {
      for (const [i, { from, to }] of wires.entries()) {
        const at = await named();
        const a = point(at(from[0]), from[1]), b = point(at(to[0]), to[1]);
        await selectTool(page, 'arrow');
        await page.mouse.move(a.x, a.y);
        await page.mouse.down();
        // A loop is drawn by dragging out of the shape and back onto it.
        if (from[0] === to[0]) await page.mouse.move(b.x + 60, a.y - 60, { steps: 8 });
        await page.mouse.move(b.x, b.y, { steps: 8 });
        await page.mouse.up();
        await page.keyboard.press('Escape');
        await keep(`wire${first + i}`);
      }
    },
  };
}

/** Where `pin` of `el` is on the board (the element's middle without one). */
function point(el: El, pin?: Pin) {
  const { x, y, w, h } = el.transform;
  if (!pin) return { x: x + w / 2, y: y + h / 2 };
  const [dw, dh] = SIZES[el.shape!];
  return { x: x + (pin[0] / dw) * w, y: y + (pin[1] / dh) * h };
}

/** Every wire is bound to its two elements, saved at its pins, and its tips are there: on
 * the pin of an elbow arrow, 4 short of it for a straight one. */
async function checkWires(
  b: ReturnType<typeof builder>, wires: Wire[], routing: 'Elbow' | 'Straight', loops: number[] = [],
) {
  const at = await b.named();
  for (const [i, { from, to }] of wires.entries()) {
    const arrow = at(`wire${i}`);
    const label = `${from[0]} to ${to[0]}`;
    const elbow = routing === 'Elbow' || loops.includes(i);
    expect(arrow.routing, label).toBe(elbow ? 'Elbow' : 'Straight');
    const ends = [['start', from, pathOf(arrow)[0]], ['end', to, pathOf(arrow).at(-1)!]] as const;
    for (const [which, [name, pin], tip] of ends) {
      const el = at(name);
      expect(JSON.stringify((arrow.bindings as any)[which]), `${label}: ${which} is on ${name}`).toBe(JSON.stringify(el.id));
      const anchor = (arrow.anchors as any)[which];
      if (!pin) {
        expect(anchor, `${label}: no pin at the text`).toBeNull();
        continue;
      }
      const [dw, dh] = SIZES[el.shape!];
      expect(anchor.x, `${label}: ${which} pin`).toBeCloseTo(pin[0] / dw, 3);
      expect(anchor.y, `${label}: ${which} pin`).toBeCloseTo(pin[1] / dh, 3);
      const p = point(el, pin);
      expect(Math.hypot(tip.x - p.x, tip.y - p.y), `${label}: ${which} tip`).toBeCloseTo(elbow ? 0 : 4, 0);
    }
  }
}

/** Whether the segment `a`-`b` runs through the inside of `el`'s box. */
function crosses(a: { x: number; y: number }, b: { x: number; y: number }, el: El) {
  const { x, y, w, h } = el.transform;
  for (let t = 0.01; t < 1; t += 0.01) {
    const p = { x: a.x + (b.x - a.x) * t, y: a.y + (b.y - a.y) * t };
    if (p.x > x + 1 && p.x < x + w - 1 && p.y > y + 1 && p.y < y + h - 1) return true;
  }
  return false;
}

/** Set every arrow's type, or take both heads off them all, in the style panel. */
async function styleArrows(page: Page, change: 'straight' | 'no heads') {
  await selectTool(page, 'select');
  await page.keyboard.press('ControlOrMeta+a');
  if (change === 'straight') {
    await page.locator('#style-panel [data-style="routing"][data-value="straight"]').click();
  } else {
    for (const end of ['start', 'end']) {
      await page.locator(`#style-panel [data-head-end="${end}"]`).click();
      await page.locator(`#head-menu-${end} [data-value="none"]`).click();
    }
  }
  await page.keyboard.press('Escape');
}

test.describe.configure({ timeout: 150_000 });

test('a full adder keeps its twelve wires on their pins', async ({ page, board }, info) => {
  await open(page, board, info);
  const b = builder(page, board);
  // The mock's layout, moved right and down to clear the toolbar and style panel.
  const [ox, oy] = [210, 100];
  const gates = [
    ['xor1', 'XOR', 'hw.xor', 260, 170], ['xor2', 'XOR', 'hw.xor', 480, 184], ['and1', 'AND', 'hw.and', 480, 292],
    ['and2', 'AND', 'hw.and', 480, 390], ['or', 'OR', 'hw.or', 660, 340],
  ] as const;
  for (const [name, query, id, x, y] of gates) await b.shape(name, query, id, ox + x + 48, oy + y + 32);
  for (const [name, x, y] of [['A', 92, 188], ['B', 92, 216], ['Cin', 80, 310], ['Sum', 812, 216], ['Cout', 812, 372]] as const) {
    await b.text(name, ox + x, oy + y);
  }
  const [a, c, out]: Pin[] = [[0, 18], [0, 46], [96, 32]];
  const wires: Wire[] = [
    { from: ['A'], to: ['xor1', a] }, { from: ['A'], to: ['and2', a] },
    { from: ['B'], to: ['xor1', c] }, { from: ['B'], to: ['and2', c] },
    { from: ['Cin'], to: ['and1', a] }, { from: ['Cin'], to: ['xor2', c] },
    { from: ['xor1', out], to: ['xor2', a] }, { from: ['xor1', out], to: ['and1', c] },
    { from: ['xor2', out], to: ['Sum'] },
    { from: ['and1', out], to: ['or', a] }, { from: ['and2', out], to: ['or', c] },
    { from: ['or', out], to: ['Cout'] },
  ];
  await b.wire(wires);
  await styleArrows(page, 'no heads');
  await settle(page);

  const check = async (when: string) => {
    await checkWires(b, wires, 'Elbow');
    const at = await b.named();
    for (const [i, { from, to }] of wires.entries()) {
      const arrow = at(`wire${i}`);
      expect(arrow.arrowheads, when).toEqual({ start: 'None', end: 'None' });
      const path = pathOf(arrow);
      for (const [gate] of gates.filter(([g]) => g !== from[0] && g !== to[0])) {
        for (let s = 1; s < path.length; s++) {
          expect(crosses(path[s - 1], path[s], at(gate)), `${when}: ${from[0]} to ${to[0]} crosses ${gate}`).toBe(false);
        }
      }
    }
  };
  await check('built');
  await pictures(page, page.request, board, info, 'adder');

  // Move XOR 1 and reload: every wire is still on its pin.
  const before = (await b.named())('xor1').transform;
  const c1 = point((await b.named())('xor1'));
  await selectTool(page, 'select');
  await drag(page, c1.x, c1.y, c1.x - 40, c1.y - 40);
  await expect.poll(async () => (await b.named())('xor1').transform.y).toBeLessThan(before.y - 30);
  await page.keyboard.press('Escape');
  await page.reload();
  await ready(page);
  await check('after a move and a reload');
  await page.screenshot({ path: info.outputPath('adder-moved.png') });
});

test('a three-state automaton loops on its middle state', async ({ page, board }, info) => {
  await open(page, board, info);
  const b = builder(page, board);
  // UML's "State" comes first; the theory one is picked by its id.
  const states = [['q0', 'Start state', 'th.start-state', 400], ['q1', 'State', 'th.state', 600], ['q2', 'Accepting', 'th.accepting', 800]] as const;
  for (const [name, query, id, x] of states) {
    await dragShape(page, query, id, x, 400);
    await labelSelected(page, name);
    await page.keyboard.press('Escape');
    await b.keep(name);
  }
  const straight: Wire[] = [
    { from: ['q0', [99, 34]], to: ['q1', [0, 34]] },
    { from: ['q1', [68, 34]], to: ['q2', [0, 34]] },
  ];
  const wires: Wire[] = [...straight, { from: ['q1', [34, 0]], to: ['q1', [68, 34]] }];
  // New arrows are elbows: the first two are made straight, then the loop is drawn.
  await b.wire(straight);
  await styleArrows(page, 'straight');
  await b.wire([wires[2]], 2);
  await settle(page);

  await checkWires(b, wires, 'Straight', [2]);
  // None of the loop is inside q1's circle.
  const loop = pathOf((await b.named())('wire2'));
  const middle = point((await b.named())('q1'));
  for (let s = 1; s < loop.length; s++) {
    for (let t = 0; t <= 1; t += 0.02) {
      const p = { x: loop[s - 1].x + (loop[s].x - loop[s - 1].x) * t, y: loop[s - 1].y + (loop[s].y - loop[s - 1].y) * t };
      expect(Math.hypot(p.x - middle.x, p.y - middle.y)).toBeGreaterThan(33.5);
    }
  }
  const { svg } = await pictures(page, page.request, board, info, 'automaton');
  expect(svgTexts(svg).sort()).toEqual(['q0', 'q1', 'q2']);
});

test('a small neural network is fully connected', async ({ page, board }, info) => {
  await open(page, board, info);
  const b = builder(page, board);
  await b.text('x1', 320, 300);
  await b.text('x2', 320, 480);
  for (const [name, x, y] of [['h1', 500, 310], ['h2', 500, 490], ['o', 720, 400]] as const) {
    await b.shape(name, 'Neuron', 'th.neuron', x, y);
  }
  await b.text('y', 880, 390);
  const [upper, lower, out]: Pin[] = [[0, 8], [0, 64], [112, 36]];
  const wires: Wire[] = [
    { from: ['x1'], to: ['h1', upper] }, { from: ['x2'], to: ['h1', lower] },
    { from: ['x1'], to: ['h2', upper] }, { from: ['x2'], to: ['h2', lower] },
    { from: ['h1', out], to: ['o', upper] }, { from: ['h2', out], to: ['o', lower] },
    { from: ['o', out], to: ['y'] },
  ];
  await b.wire(wires);
  await styleArrows(page, 'straight');
  await settle(page);
  await checkWires(b, wires, 'Straight');
  const at = await b.named();
  const ends = wires.slice(0, 6).map((_, i) => pathOf(at(`wire${i}`)).at(-1)!);
  expect(new Set(ends.map((p) => `${p.x.toFixed(1)},${p.y.toFixed(1)}`)).size).toBe(6);
  const all = await elements(page.request, board);
  const { light, svg } = await pictures(page, page.request, board, info, 'network');
  const content = contentBox(all);
  for (const el of all) expect(pngInk(light, content, el.transform), `${el.shape ?? el.kind} in the PNG`).toBeGreaterThan(20);
  expect(svgTexts(svg).sort()).toEqual(['x1', 'x2', 'y']);
});
