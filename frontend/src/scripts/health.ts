// Counts board starts and failures for Umami, from what the wasm client reflects on <body>.
// Imported before the client starts. Each event is sent at most once per page load.
import { track } from './analytics';
import { loadGroup } from './load-group';

const body = document.body;
let started = false;

function boot() {
  if (started) return;
  const { boot: state, backend } = body.dataset;
  if (state === 'ready') track('app-ready', { renderer: backend!, load: loadGroup(performance.now()) });
  else if (state === 'failed') track('app-failed');
  else return;
  started = true;
}

new MutationObserver(boot).observe(body, { attributeFilter: ['data-boot'] });
boot();
