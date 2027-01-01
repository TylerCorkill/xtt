/* The account chip (components/AccountChip.astro) on the board page, /boards and /account:
 * "Sign in" when signed out, else an avatar menu. Asks `GET /api/auth/config` rather than
 * `/api/me`, so a signed-out visitor doesn't log a 401. */
import { api, initials, signOut, type AuthConfig, type User } from './auth';
import { all, byId, req, stepIndex, toast } from './dom';
import { finishSignin } from './signin-stats';

const root = document.getElementById('account');
if (root) {
  const btn = byId<HTMLButtonElement>('account-btn');
  const menu = byId('account-menu');
  const signin = byId<HTMLAnchorElement>('account-signin');

  const items = () => all('[role=menuitem]', menu);

  const setOpen = (open: boolean, focusFirst = false) => {
    menu.hidden = !open;
    btn.setAttribute('aria-expanded', String(open));
    if (open && focusFirst) items()[0]?.focus();
  };

  const render = (user: User | null) => {
    root.dataset.state = user ? 'signed-in' : 'signed-out';
    signin.hidden = !!user;
    btn.hidden = !user;
    if (!user) { setOpen(false); return; }
    byId('account-initials').textContent = initials(user.display_name);
    byId('account-name').textContent = user.display_name;
    const email = byId('account-email');
    email.textContent = user.email || '';
    email.hidden = !user.email;
    btn.title = user.display_name + ' — account';
    btn.setAttribute('aria-label', 'Account: ' + user.display_name);
  };

  /* Sign-in comes back to this board. */
  if (/^\/b\/[^/]+$/.test(location.pathname)) {
    signin.href = '/login?next=' + encodeURIComponent(location.pathname);
  }

  api<AuthConfig>('GET', '/api/auth/config').then(
    (res) => {
      const user = res.ok && res.data ? res.data.user : null;
      if (user) finishSignin();
      render(user);
    },
    () => render(null),
  );

  btn.addEventListener('click', (e) => {
    setOpen(!!menu.hidden, e.detail === 0 /* keyboard */);
  });
  document.addEventListener('pointerdown', (e) => {
    if (!menu.hidden && !root.contains(e.target as Node)) setOpen(false);
  }, true);

  /* Arrow keys move between items; Escape closes. Keys stay out of the canvas shortcuts. */
  root.addEventListener('keydown', (e) => {
    if (menu.hidden) {
      if (e.target === btn && (e.key === 'ArrowDown' || e.key === 'Enter' || e.key === ' ')) {
        e.preventDefault(); e.stopPropagation(); setOpen(true, true);
      }
      return;
    }
    if (e.key === 'Escape') { setOpen(false); btn.focus(); e.preventDefault(); e.stopPropagation(); return; }
    if (e.key === 'Tab') { setOpen(false); return; }
    if (!['ArrowDown', 'ArrowUp', 'Home', 'End'].includes(e.key)) return;
    const bs = items();
    bs[stepIndex(e.key, bs.indexOf(document.activeElement as HTMLElement), bs.length)].focus();
    e.preventDefault(); e.stopPropagation();
  });

  req('[data-account-item="sign-out"]', menu).addEventListener('click', () => {
    setOpen(false);
    /* Reload: the board's access (and this tab's socket) depends on who is signed in. */
    signOut().then(() => location.reload(), () => toast('Couldn’t sign out. Try again.', 'error'));
  });
}
