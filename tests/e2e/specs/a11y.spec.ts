// Accessibility: axe-core on every page (board, login, account, boards, invite) in both
// themes, failing on serious or critical violations; keyboard-only tool switching with a
// visible focus ring (DESIGN.md §10).
import AxeBuilder from '@axe-core/playwright';
import { pageTest as test, test as usersTest, expect, waitForBoard, devSignIn, openBoard, type Page } from './fixtures';

/** Run axe on the page as it is now; fail on serious/critical violations, listing them. */
async function expectNoSeriousViolations(page: Page, what: string) {
  const res = await new AxeBuilder({ page }).withTags(['wcag2a', 'wcag2aa', 'wcag21a', 'wcag21aa', 'best-practice']).analyze();
  const bad = res.violations.filter((v) => v.impact === 'serious' || v.impact === 'critical');
  const report = bad.map((v) => `${v.impact} ${v.id}: ${v.help}\n` +
    v.nodes.slice(0, 5).map((n) => `    ${n.target.join(' ')} — ${n.failureSummary?.split('\n').slice(1).join(' ')}`).join('\n')).join('\n');
  expect(bad, `${what}: axe serious/critical violations\n${report}`).toEqual([]);
}

async function setTheme(page: Page, theme: 'light' | 'dark') {
  await page.addInitScript((t) => { try { localStorage.setItem('xtt:theme', t); } catch {} }, theme);
}

// No mid-animation states (the "Live" label fades out after 3 s): axe would measure the
// contrast of a half-faded label.
test.use({ reducedMotion: 'reduce' });

for (const theme of ['light', 'dark'] as const) {
  test.describe(`axe (${theme})`, () => {
    test.beforeEach(async ({ me }) => { await setTheme(me, theme); });

    test('board page, with its dialogs and menus', async ({ me, board }) => {
      await me.goto(`/b/${board}`);
      await waitForBoard(me);
      await expectNoSeriousViolations(me, 'board');

      await me.locator('button[data-action="help"]').click();
      await expect(me.locator('#help-dialog')).toBeVisible();
      await expectNoSeriousViolations(me, 'help dialog');
      await me.keyboard.press('Escape');

      await me.locator('button[data-action="share"]').click();
      await expect(me.locator('#share-dialog')).toBeVisible();
      await expectNoSeriousViolations(me, 'share dialog');
      await me.keyboard.press('Escape');

      await me.locator('#toolbar [data-tool-group="rect"]').hover();
      await expect(me.locator('#rect-menu')).toBeVisible();
      await expectNoSeriousViolations(me, 'rectangle menu');
      await me.keyboard.press('Escape');

      // The style panel (shown for a drawing tool) and the context menu.
      await me.locator('#board').focus();
      await me.keyboard.press('r');
      await expect(me.locator('#style-panel')).toBeVisible();
      await me.mouse.click(640, 500, { button: 'right' });
      await expect(me.locator('#context-menu')).toBeVisible();
      await expectNoSeriousViolations(me, 'style panel + context menu');
    });

    test('login page', async ({ me }) => {
      await me.goto('/login');
      await expect(me.locator('#login-providers')).toBeVisible();
      await expectNoSeriousViolations(me, 'login');
    });

    test('account, boards and invite pages', async ({ me }) => {
      await devSignIn(me, `A11y ${test.info().project.name} ${theme}`);
      await me.goto('/account');
      await expect(me.locator('#totp-off')).toBeVisible();
      await expectNoSeriousViolations(me, 'account');

      await me.goto('/boards');
      await expect(me.locator('body')).toHaveAttribute('data-status', /.+/);
      await expectNoSeriousViolations(me, 'boards');

      await me.goto('/i/not-a-real-token');
      await expect(me.locator('#invite-join')).toBeVisible();
      await expectNoSeriousViolations(me, 'invite');
    });
  });
}

// Two users on one board, so axe sees a remote peer's avatar (Rust fills its label).
for (const theme of ['light', 'dark'] as const) {
  usersTest(`axe (${theme}): board with a remote peer`, async ({ alice, bob, board }) => {
    for (const p of [alice, bob]) {
      await p.emulateMedia({ reducedMotion: 'reduce' });
      await setTheme(p, theme);
    }
    await openBoard(alice, board);
    await openBoard(bob, board);
    const peer = alice.locator('#presence [data-client-id] [data-slot="button"]');
    await expect(peer).toHaveCount(1);
    await expect(peer).toHaveAttribute('aria-label', /^BO: Bob\b/);
    await expect(peer.locator('[data-slot="initials"]')).toHaveText('BO');
    await expectNoSeriousViolations(alice, 'board with a remote peer');
  });
}

test.describe('keyboard', () => {
  test('tools can be switched from the keyboard alone, with a visible focus ring', async ({ me, board }) => {
    await me.goto(`/b/${board}`);
    await waitForBoard(me);

    // Tab from the top of the page into the toolbar.
    let inToolbar = false;
    for (let i = 0; i < 30 && !inToolbar; i++) {
      await me.keyboard.press('Tab');
      inToolbar = await me.evaluate(() => !!document.activeElement?.closest('#toolbar'));
    }
    expect(inToolbar, 'Tab reaches the toolbar').toBe(true);

    const focused = () => me.evaluate(() => {
      const e = document.activeElement as HTMLElement;
      const cs = getComputedStyle(e);
      return {
        tool: e.dataset.tool ?? e.id,
        focusVisible: e.matches(':focus-visible'),
        outline: { style: cs.outlineStyle, width: parseFloat(cs.outlineWidth), color: cs.outlineColor, offset: parseFloat(cs.outlineOffset) },
        focusToken: getComputedStyle(document.documentElement).getPropertyValue('--focus').trim(),
      };
    });

    // The focus ring: 2 px solid `--focus`, 2 px offset (DESIGN.md §10).
    const f = await focused();
    expect(f.focusVisible).toBe(true);
    expect(f.outline.style).toBe('solid');
    expect(f.outline.width).toBeGreaterThanOrEqual(2);
    expect(f.outline.offset).toBeGreaterThanOrEqual(2);
    const focusColor = await me.evaluate(() => {
      const probe = document.createElement('div');
      probe.style.color = 'var(--focus)';
      document.body.append(probe);
      const c = getComputedStyle(probe).color;
      probe.remove();
      return c;
    });
    expect(f.outline.color).toBe(focusColor);

    // Home, then ArrowRight walks the tools; Enter and Space press them.
    await me.keyboard.press('Home');
    expect((await focused()).tool).toBe('select');
    const seen: string[] = [];
    for (let i = 0; i < 12; i++) {
      const cur = await focused();
      if (seen.includes(cur.tool)) break;
      seen.push(cur.tool);
      expect(cur.focusVisible, `${cur.tool} shows focus`).toBe(true);
      if (cur.tool && cur.tool !== 'tool-lock') {
        await me.keyboard.press(i % 2 ? 'Space' : 'Enter');
        await expect(me.locator(`#toolbar button[data-tool="${cur.tool}"]`), `${cur.tool} pressed from the keyboard`)
          .toHaveAttribute('aria-pressed', 'true');
        await expect(me.locator('body')).toHaveAttribute('data-tool', cur.tool);
        // Pressing a tool keeps focus in the toolbar (so the walk can go on).
        expect(await me.evaluate(() => !!document.activeElement?.closest('#toolbar'))).toBe(true);
      }
      await me.keyboard.press('ArrowRight');
    }
    for (const t of ['select', 'hand', 'rectangle', 'ellipse', 'diamond', 'line', 'arrow', 'pen', 'text', 'sticky', 'eraser']) {
      expect(seen, `${t} reachable with arrow keys`).toContain(t);
    }

    // End lands on the lock; Space toggles it.
    await me.keyboard.press('End');
    expect((await focused()).tool).toBe('tool-lock');
    await me.keyboard.press('Space');
    await expect(me.locator('#tool-lock')).toHaveAttribute('aria-pressed', 'true');
  });

  test('the help dialog opens from the keyboard and returns focus on Escape', async ({ me, board }) => {
    await me.goto(`/b/${board}`);
    await waitForBoard(me);
    const help = me.locator('button[data-action="help"]');
    await help.focus();
    await me.keyboard.press('Enter');
    await expect(me.locator('#help-dialog')).toBeVisible();
    await me.keyboard.press('Escape');
    await expect(me.locator('#help-dialog')).toBeHidden();
    await expect(help).toBeFocused();
    expect(await help.evaluate((e) => e.matches(':focus-visible'))).toBe(true);
  });
});
