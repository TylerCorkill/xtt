// The phase 1 finish line (XTT-20): attaching, routing around, hand-placed paths and pins
// together, on two people's screens and after they reload. A fresh page's camera maps the
// board to the screen 1:1.
import {
  test, expect, openBoard, waitForBoard, selectTool, drag, drawRect, exportBoard, live,
  type Page, type ExportedElement,
} from './fixtures';
import { arrowOf, corners, type Arrow, type Pt } from './path-helpers';

const FIELDS = ['transform', 'points', 'bindings', 'routing', 'waypoints', 'anchors'] as const;

/** An arrow's stored fields, numbers at the precision they are stored in. A missing one fails. */
function stored(el: unknown) {
  const arrow = el as Record<string, unknown>;
  const round = (v: unknown): unknown =>
    typeof v === 'number' ? Math.fround(v)
    : Array.isArray(v) ? v.map(round)
    : v && typeof v === 'object' ? Object.fromEntries(Object.entries(v).map(([k, x]) => [k, round(x)]))
    : v;
  return Object.fromEntries(FIELDS.map((f) => {
    expect(arrow[f], `the arrow has ${f}`).not.toBeUndefined();
    return [f, round(arrow[f])];
  }));
}

async function exported(page: Page, board: string): Promise<{ seq: number; elements: ExportedElement[] }> {
  const r = await page.request.get(`/api/boards/${board}/export`, { headers: { accept: 'application/json' } });
  expect(r.status()).toBe(200);
  return r.json();
}

/** The arrow as this person's own copy of the board has it: select all, then copy. */
async function ownCopy(page: Page) {
  await selectTool(page, 'select');
  await page.keyboard.press('ControlOrMeta+a');
  // One frame for the app to take the key.
  await page.evaluate(() => new Promise((done) => requestAnimationFrame(() => requestAnimationFrame(done))));
  const text = await page.evaluate(() => {
    const clipboardData = new DataTransfer();
    document.dispatchEvent(new ClipboardEvent('copy', { clipboardData, bubbles: true, cancelable: true }));
    return clipboardData.getData('text/plain');
  });
  await page.keyboard.press('Escape');
  const els = text ? (JSON.parse(text).elements as ExportedElement[]) : [];
  return els.find((e) => e.kind === 'Arrow');
}

/**
 * The server's arrow once it passes `ready` and both people's own copies match it. A drag is
 * sent as it goes, so it is only the last state once all three agree.
 */
async function agreed(pages: Page[], board: string, ready: (a: Arrow, els: ExportedElement[]) => boolean, step: string) {
  let want = {};
  await expect(async () => {
    const els = await exportBoard(pages[0].request, board);
    expect(!!arrowOf(els) && ready(arrowOf(els), els), `${step}: server`).toBe(true);
    want = stored(arrowOf(els));
    for (const [i, page] of pages.entries()) {
      const own = await ownCopy(page);
      expect(own && stored(own), `${step}: copy of person ${i + 1}`).toEqual(want);
    }
    // Nothing arrived while the copies were read.
    expect(stored(arrowOf(await exportBoard(pages[0].request, board))), step).toEqual(want);
  }).toPass({ timeout: 10_000 });
  return want as ReturnType<typeof stored>;
}

const shapes = (els: ExportedElement[]) =>
  live(els).filter((e) => e.kind !== 'Arrow').sort((a, b) => (String(a.z) < String(b.z) ? -1 : 1));

const level = (a: Pt, b: Pt) => Math.abs(a.y - b.y) < 0.01;
const upright = (a: Pt, b: Pt) => Math.abs(a.x - b.x) < 0.01;

/** No segment of `path` passes through the inside of `shape`. */
function crosses(path: Pt[], shape: ExportedElement) {
  const { x, y, w, h } = shape.transform!;
  return path.slice(1).some((b, i) => {
    const a = path[i];
    return Math.max(a.x, b.x) > x && Math.min(a.x, b.x) < x + w && Math.max(a.y, b.y) > y && Math.min(a.y, b.y) < y + h;
  });
}

test('attached, routed, hand-placed and pinned arrows stay put through reloads', async ({ alice, bob, board }) => {
  const people = [alice, bob];
  await openBoard(alice, board);
  await openBoard(bob, board);

  // 1. Two shapes and an elbow arrow from deep inside one to deep inside the other.
  await drawRect(alice, 300, 200, 420, 300);
  await drawRect(alice, 800, 450, 920, 550);
  await selectTool(alice, 'arrow');
  await drag(alice, 360, 250, 860, 500);
  const first = await agreed(people, board, (a, els) => shapes(els).length === 2 && !!a.bindings?.end, 'drawn');
  let [a, b] = shapes(await exportBoard(alice.request, board));
  expect(first.bindings).toEqual({ start: a.id, end: b.id });
  expect(first.anchors).toEqual({ start: null, end: null });
  expect(first.points, 'one bend').toHaveLength(3);

  // 2. A third shape dropped across the path.
  const path = corners(arrowOf(await exportBoard(alice.request, board)));
  const long = level(path[0], path[1]) ? [path[0], path[1]] : [path[1], path[2]];
  const across = { x: (long[0].x + long[1].x) / 2, y: long[0].y };
  await drawRect(alice, 300, 600, 400, 700);
  await selectTool(alice, 'select');
  await drag(alice, 350, 650, across.x, across.y);
  await agreed(people, board, (arrow, els) => {
    const third = shapes(els)[2];
    return !!third && Math.abs(third.transform!.x - (across.x - 50)) < 1 && !crosses(corners(arrow), third);
  }, 'around the third shape');
  let els = await exportBoard(alice.request, board);
  const third = shapes(els)[2];
  expect(arrowOf(els).bindings).toEqual(first.bindings);
  expect(crosses(path, third), 'the old path ran through it').toBe(true);

  // 3. A dragged segment, and a fourth shape dropped on it.
  await alice.mouse.click(1100, 120);
  const routed = corners(arrowOf(els));
  // Its longest segment.
  const long2 = routed.slice(1).map((q, i) => [routed[i], q] as const)
    .sort(([p, q], [r, s]) => Math.hypot(s.x - r.x, s.y - r.y) - Math.hypot(q.x - p.x, q.y - p.y))[0];
  const middle = { x: (long2[0].x + long2[1].x) / 2, y: (long2[0].y + long2[1].y) / 2 };
  const to = level(long2[0], long2[1]) ? { x: middle.x, y: middle.y - 60 } : { x: middle.x + 60, y: middle.y };
  // Selected a little along the segment: a press on the same spot so soon after a click is a
  // double-click, which edits the arrow's label.
  const along = level(long2[0], long2[1]) ? { x: middle.x + 10, y: middle.y } : { x: middle.x, y: middle.y + 10 };
  await alice.mouse.click(along.x, along.y);
  await drag(alice, middle.x, middle.y, to.x, to.y);
  const bent = await agreed(people, board, (arrow) => (arrow.waypoints?.length ?? 0) > 0, 'segment dragged');
  await alice.mouse.click(1100, 120);
  await drawRect(alice, 1000, 620, 1060, 680);
  await selectTool(alice, 'select');
  await drag(alice, 1030, 650, to.x, to.y);
  const dropped = await agreed(people, board, (_, now) => {
    const fourth = shapes(now)[3];
    return !!fourth && Math.abs(fourth.transform!.x - (to.x - 30)) < 1;
  }, 'fourth shape dropped');
  expect(dropped.points).toEqual(bent.points);
  expect(dropped.waypoints).toEqual(bent.waypoints);
  els = await exportBoard(alice.request, board);
  expect(crosses(corners(arrowOf(els)), shapes(els)[3]), 'the fourth shape is on the path').toBe(true);

  // 4. The arrowhead end to the third shape, pinned a quarter of the way down its left side.
  await alice.mouse.click(1100, 120);
  const before = corners(arrowOf(els));
  // The arrow is selected by its first segment, clear of the shapes.
  await alice.mouse.click((before[0].x + before[1].x) / 2, (before[0].y + before[1].y) / 2);
  const tip = before.at(-1)!;
  const t = third.transform!;
  const spot = { x: t.x, y: t.y + t.h / 4 };
  await drag(alice, tip.x, tip.y, spot.x, spot.y);
  const pinned = await agreed(people, board, (arrow) => arrow.bindings?.end === third.id, 'end pinned');
  expect(pinned.anchors).toEqual({ start: null, end: { x: 0, y: 0.25 } });
  expect((pinned.waypoints as Pt[]).length).toBeGreaterThan(0);
  expect((pinned.waypoints as Pt[])[0], 'the first bend stays').toEqual((bent.waypoints as Pt[])[0]);
  const now = corners(arrowOf(await exportBoard(alice.request, board)));
  for (const [i, q] of now.slice(1).entries()) {
    expect(level(now[i], q) || upright(now[i], q), `segment ${i} is straight across or down`).toBe(true);
  }

  // 5. Each person reloads in turn.
  const seq = (await exported(alice, board)).seq;
  for (const page of people) {
    await page.reload();
    await waitForBoard(page);
    expect(await agreed(people, board, () => true, 'after a reload')).toEqual(pinned);
    expect((await exported(page, board)).seq, 'a reload writes nothing').toBe(seq);
  }

  // Last, the third shape moves: the pin stays in place on it and the bends stay.
  await selectTool(alice, 'select');
  await drag(alice, t.x + t.w * 0.75, t.y + t.h * 0.75, t.x + t.w * 0.75 - 40, t.y + t.h * 0.75 + 30);
  const moved = await agreed(people, board, (_, now) => shapes(now)[2].transform!.x !== t.x, 'third shape moved');
  expect(moved.anchors).toEqual(pinned.anchors);
  expect(moved.bindings).toEqual(pinned.bindings);
  expect((moved.waypoints as Pt[])[0]).toEqual((pinned.waypoints as Pt[])[0]);
  els = await exportBoard(alice.request, board);
  const s = shapes(els)[2].transform!;
  const end = corners(arrowOf(els)).at(-1)!;
  expect(end.x).toBeCloseTo(s.x, 1);
  expect(end.y).toBeCloseTo(s.y + s.h / 4, 1);
});
