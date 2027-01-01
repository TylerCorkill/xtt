/* Umami's `data-before-send`. BaseLayout inlines this file ahead of the tracker tag, so it is
 * a classic script: no import or export. The address and referrer can hold board ids, invite
 * tokens, `next` and search text, so both are rebuilt from the few things allowed out, and
 * on any doubt the message is dropped. */
(function () {
  var lastView;

  /* Anything unknown is the board page: the server shows it, and it moves to /b/{id}. */
  function pagePath(pathname) {
    var name = pathname.replace(/\/+$/, '').slice(1).replace(/\.html$/, '');
    if (name === 'login' || name === 'account' || name === 'boards') return '/' + name;
    if (name === 'invite' || /^i\/[^/]+$/.test(name)) return '/invite';
    return '/board';
  }

  function cleanAddress(u) {
    var utm = u.search.slice(1).split('&').filter(function (pair) { return pair.indexOf('utm_') === 0; });
    return pagePath(u.pathname) + (utm.length ? '?' + utm.join('&') : '');
  }

  function cleanReferrer(referrer) {
    if (!referrer) return '';
    /* The tracker strips our own origin. Prefix it rather than resolve against it, or a
       path starting `//` would read as another host and keep part of the path. */
    var u = new URL(referrer.charAt(0) === '/' ? location.origin + referrer : referrer);
    if (u.origin === location.origin) return cleanAddress(u);
    return u.protocol === 'https:' || u.protocol === 'http:' ? u.origin : '';
  }

  globalThis.xttUmamiScrub = function (type, payload) {
    try {
      if (type !== 'event' || typeof payload.url !== 'string') return false;
      var url = new URL(payload.url);
      var out = Object.assign({}, payload, {
        url: cleanAddress(url),
        referrer: cleanReferrer(payload.referrer),
      });
      if (!payload.name) {
        var view = pagePath(url.pathname);
        if (view === lastView) return false;
        lastView = view;
      }
      return out;
    } catch (e) {
      return false;
    }
  };
})();
