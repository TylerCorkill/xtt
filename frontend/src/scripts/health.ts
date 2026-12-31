// Counts board starts, failures, refusals and lost connections for Umami, from what the wasm
// client reflects on the page.
// Imported before the client starts. Each event is sent at most once per page load.
import { track } from './analytics';
import { loadGroup } from './load-group';

const body = document.body;
// Read now: the client later moves `/` to `/b/{id}`.
const from = location.pathname.startsWith('/b/') ? 'board' : 'home';
const conn = document.getElementById('conn-status')!;
let started = false;
let refused = false;
let wasOnline = false;
let lost = false;

function boot() {
  if (started) return;
  const { boot: state, backend } = body.dataset;
  if (state === 'ready') track('app-ready', { renderer: backend!, load: loadGroup(performance.now()) });
  else if (state === 'failed') track('app-failed');
  else return;
  started = true;
}

function gate() {
  const { gate } = body.dataset;
  if (refused || !gate) return;
  refused = true;
  track('access-refused', { gate, from });
}

function connection() {
  const { state } = conn.dataset;
  if (state === 'online') wasOnline = true;
  // A refusal closes the connection in the same update: that is not a lost one.
  else if (wasOnline && !lost && !body.dataset.gate && (state === 'reconnecting' || state === 'offline')) {
    lost = true;
    track('connection-lost');
  }
}

new MutationObserver(() => { boot(); gate(); }).observe(body, { attributeFilter: ['data-boot', 'data-gate'] });
new MutationObserver(connection).observe(conn, { attributeFilter: ['data-state'] });
boot();
gate();
connection();
