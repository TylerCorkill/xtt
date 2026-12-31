/* The board page's one module. Import order is run order: the presentational UI first
 * (it defines `window.xtt`, which the others and the wasm client call), then the account
 * chip and the share dialog's owner section, then the Umami observers and the wasm client.
 *
 * `../pkg` is wasm-pack's output (`make web`). Vite bundles its JS and emits the .wasm,
 * which wasm-bindgen loads relative to the JS, under /_astro/ with a content hash. */
import './board-ui';
import './account';
import './share-owner';
import './shapes-panel';
import './health';
import init from '../pkg/xtt_client.js';

init().catch((e: unknown) => { console.error(e); window.__xttFatal(e); });
