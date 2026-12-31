// Umami events. The tracker tag (BaseLayout) is only on pages built with a website id, and it
// loads async, so calls made before it has loaded wait for its `load` event.
type Data = Record<string, string | number | boolean>;
type Umami = { track(name: string, data?: Data): unknown };

const MAX_WAITING = 20;
const waiting: [string, Data?][] = [];
let listening = false;

const tracker = () => (globalThis as { umami?: Umami }).umami;

function send(name: string, data?: Data) {
  try {
    // The tracker's promise can reject, and nobody is waiting for it.
    Promise.resolve(tracker()?.track(name, data)).catch(() => {});
  } catch {}
}

function flush() {
  if (!tracker()) return;
  for (const [name, data] of waiting.splice(0)) send(name, data);
}

export function track(name: string, data?: Data): void {
  try {
    const tag = document.getElementById('umami-tracker');
    if (!tag) return;
    if (tracker()) {
      flush();
      send(name, data);
      return;
    }
    if (!listening) {
      tag.addEventListener('load', flush);
      listening = true;
    }
    if (waiting.length < MAX_WAITING) waiting.push([name, data]);
  } catch {}
}
