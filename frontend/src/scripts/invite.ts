/* /i/{token}: viewing never redeems the token (link previews fetch with GET); "Join board"
 * POSTs /api/invites/{token}/accept. */
import { track } from './analytics';
import { api, errorCode, type AuthConfig } from './auth';
import { byId } from './dom';
import { finishSignin } from './signin-stats';

const join = byId<HTMLButtonElement>('invite-join');
const m = /^\/i\/([A-Za-z0-9_-]+)$/.exec(location.pathname);
const token = m?.[1];

function fail(title: string, msg: string) {
  byId('invite-icon').firstElementChild?.setAttribute('href', '#i-warning');
  byId('invite-title').textContent = title;
  byId('invite-msg').textContent = msg;
  join.hidden = true;
}

const joined = (result: 'ok' | 'expired' | 'revoked' | 'not_found' | 'error') => track('invite-join', { result });

const toLogin = () => location.replace('/login?next=' + encodeURIComponent(location.pathname));

if (!token) {
  fail('This invite link isn’t valid', 'Check that you copied the whole link.');
} else {
  /* /api/auth/config, not /api/me: signed out is a 200 with `user: null`, not a 401. */
  api<AuthConfig>('GET', '/api/auth/config').then((res) => {
    if (!res.ok) throw new Error('status ' + res.status);
    const user = res.data.user;
    if (!user) return toLogin();
    finishSignin();
    byId('invite-msg').textContent = 'Join as ' + user.display_name +
      ' to open and edit this board. You’ll be able to come back any time, without the link.';
    join.hidden = false;
    join.focus();
  }).catch(() => {
    fail('Something went wrong', 'We couldn’t reach the server. Reload to try again.');
  });

  join.addEventListener('click', () => {
    join.disabled = true;
    api<{ board_id: string }>('POST', '/api/invites/' + token + '/accept').then((res) => {
      if (res.ok && res.data?.board_id) {
        joined('ok');
        location.replace('/b/' + encodeURIComponent(res.data.board_id));
        return;
      }
      join.disabled = false;
      if (res.status === 401) { toLogin(); return; }
      const e = errorCode(res);
      joined(e === 'invite_expired' ? 'expired' : e === 'invite_revoked' ? 'revoked' : e === 'invite_not_found' ? 'not_found' : 'error');
      if (e === 'invite_expired') fail('This invite link has expired', 'Invite links last 7 days. Ask the board’s owner for a new one.');
      else if (e === 'invite_revoked') fail('This invite link was revoked', 'Ask the board’s owner for a new one.');
      else if (e === 'invite_not_found') fail('This invite link isn’t valid', 'It may be mistyped, or the board was deleted.');
      else fail('Something went wrong', 'Reload to try again.');
    }, () => {
      join.disabled = false;
      joined('error');
      fail('Something went wrong', 'We couldn’t reach the server. Reload to try again.');
    });
  });
}
