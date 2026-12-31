// An elbow arrow between empty points of the board, and dragging its segments. A fresh page's
// camera maps the board to the screen 1:1.
import { expect, drag, selectTool, exportBoard, expectExport, live, type Page, type ExportedElement } from './fixtures';

export type Pt = { x: number; y: number };
export type Arrow = ExportedElement & { routing: 'Straight' | 'Elbow'; points: Pt[]; waypoints?: Pt[] };

export const arrowOf = (els: ExportedElement[]) => live(els).find((e) => e.kind === 'Arrow') as Arrow;
export const waypointsOf = (a: Arrow) => a.waypoints ?? [];
export const corners = (a: Arrow): Pt[] => a.points.map((p) => ({ x: a.transform!.x + p.x, y: a.transform!.y + p.y }));

/** An arrow from (300, 200) to (700, 450), left selected. */
export async function drawArrow(page: Page) {
  await selectTool(page, 'arrow');
  await drag(page, 300, 200, 700, 450);
  await expect(page.locator('#style-panel [data-group="routing"]')).toBeVisible();
}

/** The middle of segment `i` of the arrow on the server. */
export async function middle(page: Page, board: string, i: number): Promise<Pt> {
  await expectExport(page.request, board, (els) => !!arrowOf(els), 'server has the arrow');
  const path = corners(arrowOf(await exportBoard(page.request, board)));
  return { x: (path[i].x + path[i + 1].x) / 2, y: (path[i].y + path[i + 1].y) / 2 };
}

/** Drag the middle of segment `i` of the selected arrow by `by` across it, and wait for the server. */
export async function dragSegment(page: Page, board: string, i: number, by: number) {
  await expectExport(page.request, board, (els) => !!arrowOf(els), 'server has the arrow');
  const path = corners(arrowOf(await exportBoard(page.request, board)));
  const [a, b] = [path[i], path[i + 1]];
  const from = { x: (a.x + b.x) / 2, y: (a.y + b.y) / 2 };
  const level = Math.abs(a.y - b.y) < 0.01;
  const to = level ? { x: from.x, y: from.y + by } : { x: from.x + by, y: from.y };
  await drag(page, from.x, from.y, to.x, to.y);
  await expectExport(page.request, board, (els) => waypointsOf(arrowOf(els)).length > 0, 'server has the bends');
}
