// The UML and database packs (XTT-45, XTT-46, XTT-47): each shape found by name in the panel,
// placed, labelled, joined to an arrow, resized, copied and exported.
import { test, expect, drag, selectTool, prepContext } from './fixtures';
import { signIn, userName, ready, panel, elements, settle, ownCopy, exportPng, thumbnail, contentBox, pngInk, type El } from './finish-helpers';

type Shape = {
  id: string;
  name: string;
  /** Takes a label or text of its own. */
  text?: boolean;
  /** Only its outline takes an arrow. */
  frame?: boolean;
};

const UML: Shape[] = [
  { id: 'class', name: 'Class', text: true },
  { id: 'interface', name: 'Interface', text: true },
  { id: 'enumeration', name: 'Enumeration', text: true },
  { id: 'object', name: 'Object', text: true },
  { id: 'package', name: 'Package', text: true, frame: true },
  { id: 'component', name: 'Component', text: true },
  { id: 'node', name: 'Node', text: true },
  { id: 'artifact', name: 'Artifact', text: true },
  { id: 'actor', name: 'Actor', text: true },
  { id: 'use-case', name: 'Use case', text: true },
  { id: 'system-boundary', name: 'System boundary', text: true, frame: true },
  { id: 'lifeline', name: 'Lifeline', text: true },
  { id: 'activation', name: 'Activation bar' },
  { id: 'fragment', name: 'Fragment', text: true, frame: true },
  { id: 'state', name: 'State', text: true },
  { id: 'composite-state', name: 'Composite state', text: true, frame: true },
  { id: 'start', name: 'Start' },
  { id: 'end', name: 'End' },
  { id: 'fork', name: 'Fork / join' },
  { id: 'choice', name: 'Choice' },
  { id: 'history', name: 'History' },
  { id: 'destroy', name: 'Destroy' },
  { id: 'provided', name: 'Provided interface', text: true },
  { id: 'required', name: 'Required interface', text: true },
];
const DB: Shape[] = [
  { id: 'table', name: 'Table', text: true },
  { id: 'entity', name: 'Entity', text: true },
  { id: 'weak-entity', name: 'Weak entity', text: true },
  { id: 'relationship', name: 'Relationship', text: true },
  { id: 'identifying', name: 'Identifying relationship', text: true },
  { id: 'attribute', name: 'Attribute', text: true },
  { id: 'key', name: 'Key attribute', text: true },
  { id: 'multivalued', name: 'Multivalued attribute', text: true },
];

const CENTRE = { x: 760, y: 360 };

for (const [pack, shapes] of [['uml', UML], ['db', DB]] as const) {
  for (const shape of shapes) {
    test(`${pack}.${shape.id} is placed, labelled, joined, resized, copied and exported`, async ({ page, board }, info) => {
      await prepContext(page.context(), 'Ada', info);
      await signIn(page, userName('Owner', info), `/b/${board}`);
      await ready(page);
      const all = () => elements(page.request, board);

      await page.mouse.move(CENTRE.x, CENTRE.y);
      await page.keyboard.press('/');
      await page.keyboard.type(shape.name);
      await page.keyboard.press('Enter');
      await expect(panel(page)).toBeHidden();
      await expect.poll(async () => (await all()).length).toBe(1);
      const placed = (await all())[0];
      expect(placed.shape).toBe(`${pack}.${shape.id}`);

      if (shape.text) {
        await page.keyboard.press('Enter');
        const editor = page.locator('textarea#text-editor');
        await editor.fill('label');
        await page.keyboard.press('Escape');
        await expect(editor).toBeHidden();
        await expect.poll(async () => (await all())[0].text).toBe('label');
      }

      // Resize by the bottom right handle.
      await settle(page);
      let t = (await all())[0].transform;
      await drag(page, t.x + t.w, t.y + t.h, t.x + t.w + 40, t.y + t.h + 30);
      await expect.poll(async () => (await all())[0].transform.w).toBeGreaterThan(t.w);
      t = (await all())[0].transform;
      await page.keyboard.press('Escape');

      // Join an arrow to it: at its middle, or a frame's left edge.
      const end = { x: shape.frame ? t.x + 2 : t.x + t.w / 2, y: t.y + t.h / 2 };
      await selectTool(page, 'arrow');
      await drag(page, 320, end.y, end.x, end.y);
      // The binding is written on release, a moment after the arrow itself.
      await expect.poll(async () => !!(await all()).find((e) => e.kind === 'Arrow')?.bindings?.end, { message: 'bound' }).toBe(true);
      await page.keyboard.press('Escape');
      const copy = await ownCopy(page);
      expect(copy.map((e: El) => e.shape).filter(Boolean)).toEqual([`${pack}.${shape.id}`]);

      const els = await all();
      await page.mouse.move(1270, 700);
      const png = await exportPng(page, info, shape.id);
      expect(pngInk(png, contentBox(els), t), 'PNG ink').toBeGreaterThan(20);
      expect(await thumbnail(page.request, board, info, shape.id)).toContain('<path d="');
    });
  }
}

test('a table cannot be rotated and a weak entity can', async ({ page, board }, info) => {
  await prepContext(page.context(), 'Ada', info);
  await page.goto(`/b/${board}`);
  await ready(page);
  const all = () => elements(page.request, board);
  for (const [name, turns] of [['Table', false], ['Weak entity', true]] as const) {
    await page.mouse.move(640, 360);
    await page.keyboard.press('/');
    await page.keyboard.type(name);
    await page.keyboard.press('Enter');
    await expect.poll(async () => (await all()).length).toBe(1);
    await settle(page);
    const { x, y, w } = (await all())[0].transform;
    // Where the rotate handle is, 16 px above the top.
    await drag(page, x + w / 2, y - 16, x + w / 2 + 80, y + 20);
    await settle(page);
    if (turns) await expect.poll(async () => Math.abs((await all())[0].transform.rotation)).toBeGreaterThan(0.1);
    else expect((await all())[0].transform.rotation).toBe(0);
    await page.keyboard.press('ControlOrMeta+a');
    await page.keyboard.press('Delete');
    await expect.poll(async () => (await all()).length).toBe(0);
  }
});
