/* Board page: owner controls in #share-dialog (visibility, invite links, members,
 * delete). Plain DOM over the JSON API in crates/server/src/accounts/; it never touches
 * canvas state, so it stays out of the wasm client. Non-owners see the share dialog
 * unchanged apart from the description line. */
import { track } from './analytics';
import { api, errorCode, type ApiResult, type BoardInfo, type BoardPatch, type Invite, type Members, type NewInvite, type Visibility } from './auth';
import { all, byId, copyText, req, toast } from './dom';

const dialog = document.getElementById('share-dialog') as HTMLDialogElement | null;
const owner = document.getElementById('share-owner');
if (dialog && owner) {
  const DESC_PUBLIC = 'Anyone with the link can view and edit. Changes sync live.';
  const DESC_PRIVATE = 'Only the owner and members can open this board. Changes sync live.';

  const boardId = (): string | null => {
    const m = /^\/b\/([^/]+)$/.exec(location.pathname);
    return m ? decodeURIComponent(m[1]) : null;
  };

  const failed = (what: string, res?: ApiResult<unknown>) => {
    const code = errorCode(res);
    toast('Couldn’t ' + what + (code ? ' (' + code.replace(/_/g, ' ') + ')' : ''), 'error');
  };

  const base = (id: string) => '/api/boards/' + encodeURIComponent(id);

  const fmtDate = (secs: number) =>
    new Date(secs * 1000).toLocaleDateString(undefined, { month: 'short', day: 'numeric' });

  const desc = byId('share-desc');
  const inviteNew = byId('share-invite-new');
  const inviteUrl = byId<HTMLInputElement>('share-invite-url');

  /* ---- Rendering ---- */
  let current: string | null = null; /* board id the owner section was loaded for */

  const setVisibility = (v: Visibility) => {
    all('[data-visibility]', owner).forEach((b) => b.setAttribute('aria-checked', String(b.dataset.visibility === v)));
    desc.textContent = v === 'private' ? DESC_PRIVATE : DESC_PUBLIC;
  };

  const iconButton = (icon: string, label: string) => {
    const b = document.createElement('button');
    b.type = 'button';
    b.className = 'icon-btn';
    b.setAttribute('aria-label', label);
    b.title = label;
    b.innerHTML = '<svg class="icon"><use href="#' + icon + '"/></svg>';
    return b;
  };

  const row = (main: string, sub: string | null, button: HTMLElement | null) => {
    const li = document.createElement('li');
    li.className = 'share-item';
    const text = document.createElement('div');
    text.className = 'share-item-text';
    const m = document.createElement('span');
    m.className = 'share-item-main';
    m.textContent = main;
    text.appendChild(m);
    if (sub) {
      const s = document.createElement('span');
      s.className = 'share-item-sub';
      s.textContent = sub;
      text.appendChild(s);
    }
    li.appendChild(text);
    if (button) li.appendChild(button);
    return li;
  };

  const renderMembers = (id: string, data: Members) => {
    const list = byId('share-members');
    list.textContent = '';
    list.appendChild(row(data.owner.display_name, 'Owner (you)', null));
    data.members.forEach((m) => {
      const b = iconButton('i-close', 'Remove ' + m.display_name);
      b.addEventListener('click', () => {
        b.disabled = true;
        api('DELETE', base(id) + '/members/' + m.id).then((res) => {
          if (res.ok || res.status === 404) { toast(m.display_name + ' removed', 'success'); loadMembers(id); }
          else { b.disabled = false; failed('remove ' + m.display_name, res); }
        }, () => { b.disabled = false; failed('remove ' + m.display_name); });
      });
      list.appendChild(row(m.display_name, 'Member since ' + fmtDate(m.added_at), b));
    });
    if (!data.members.length) {
      const li = document.createElement('li');
      li.className = 'share-empty';
      li.textContent = 'No members yet. Send someone an invite link.';
      list.appendChild(li);
    }
  };

  const renderInvites = (id: string, invites: Invite[]) => {
    const list = byId('share-invites');
    list.textContent = '';
    invites.forEach((inv) => {
      const b = iconButton('i-close', 'Revoke invite link');
      b.addEventListener('click', () => {
        b.disabled = true;
        api('DELETE', base(id) + '/invites/' + inv.id).then((res) => {
          if (res.ok || res.status === 404) {
            if (inviteNew.dataset.invite === inv.id) inviteNew.hidden = true;
            toast('Invite link revoked', 'success');
            loadInvites(id);
          } else { b.disabled = false; failed('revoke the link', res); }
        }, () => { b.disabled = false; failed('revoke the link'); });
      });
      list.appendChild(row('Invite link', 'Created ' + fmtDate(inv.created_at) + ' · expires ' + fmtDate(inv.expires_at), b));
    });
  };

  const loadMembers = (id: string) =>
    api<Members>('GET', base(id) + '/members').then((res) => {
      if (res.ok && current === id) renderMembers(id, res.data);
    });

  const loadInvites = (id: string) =>
    api<{ invites: Invite[] }>('GET', base(id) + '/invites').then((res) => {
      if (res.ok && current === id) renderInvites(id, res.data.invites);
    });

  /* Called whenever the dialog opens: owners get the management section. */
  const refresh = () => {
    const id = boardId();
    owner.hidden = true;
    current = null;
    inviteNew.hidden = true;
    desc.textContent = DESC_PUBLIC;
    if (!id) return;
    api<BoardInfo>('GET', base(id)).then((res) => {
      if (!res.ok || !dialog.open || boardId() !== id) return;
      setVisibility(res.data.visibility);
      if (res.data.role !== 'owner') return;
      current = id;
      owner.hidden = false;
      loadMembers(id);
      loadInvites(id);
    }, () => { /* offline: leave the plain dialog */ });
  };

  new MutationObserver(() => { if (dialog.open) refresh(); })
    .observe(dialog, { attributes: true, attributeFilter: ['open'] });

  /* ---- Owner actions ---- */
  all('[data-visibility]', owner).forEach((b) => {
    b.addEventListener('click', () => {
      const id = current, v = b.dataset.visibility as Visibility;
      if (!id || b.getAttribute('aria-checked') === 'true') return;
      const prev: Visibility = v === 'private' ? 'public' : 'private';
      setVisibility(v);
      api<BoardPatch>('PATCH', base(id), { visibility: v }).then((res) => {
        if (res.ok) {
          track('visibility-change', { to: v });
          toast(v === 'private' ? 'Board is now private' : 'Anyone with the link can open this board', 'success');
        } else { setVisibility(prev); failed('change access', res); }
      }, () => { setVisibility(prev); failed('change access'); });
    });
  });

  /* Arrow keys move between the two radios (radiogroup pattern). */
  const seg = req('.segmented', owner);
  seg.addEventListener('keydown', (e) => {
    if (!['ArrowLeft', 'ArrowRight', 'ArrowUp', 'ArrowDown'].includes(e.key)) return;
    const bs = all('[role=radio]', seg);
    const n = bs[(bs.indexOf(document.activeElement as HTMLElement) + 1) % bs.length];
    n.focus(); n.click(); e.preventDefault();
  });

  const create = byId<HTMLButtonElement>('share-invite-create');
  create.addEventListener('click', () => {
    const id = current;
    if (!id) return;
    create.disabled = true;
    api<NewInvite>('POST', base(id) + '/invites').then((res) => {
      create.disabled = false;
      if (!res.ok) return failed('create an invite link', res);
      track('invite-create');
      inviteUrl.value = location.origin + res.data.url;
      inviteNew.dataset.invite = res.data.id;
      inviteNew.hidden = false;
      inviteUrl.focus(); inviteUrl.select();
      loadInvites(id);
    }, () => { create.disabled = false; failed('create an invite link'); });
  });

  byId('share-invite-copy').addEventListener('click', () => {
    copyText(inviteUrl.value, () => {
      toast('Link copied', 'success');
      track('link-copy', { from: 'board', kind: 'invite' });
    }, inviteUrl);
  });

  const del = byId<HTMLButtonElement>('share-delete');
  del.addEventListener('click', () => {
    const id = current;
    if (!id) return;
    if (!confirm('Delete this board for everyone? Its drawings, members and invite links are removed. This can’t be undone.')) return;
    del.disabled = true;
    api('DELETE', base(id)).then((res) => {
      if (res.ok) { location.href = '/'; return; }
      del.disabled = false;
      failed('delete the board', res);
    }, () => { del.disabled = false; failed('delete the board'); });
  });
}
