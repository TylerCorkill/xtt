//! xtt-client — the wasm32 whiteboard client.
//!
//! Module ownership (see docs/ARCHITECTURE.md):
//!   app.rs, tools/, ui/  → Eng 4 (interaction & app shell)
//!   net/, store/         → Eng 2 (sync & doc model)
//!   render/              → Eng 3 (rendering)
//!   camera.rs            → shared contract (lead); change via team announcement

pub mod app;
pub mod camera;
#[cfg(all(feature = "coverage", target_arch = "wasm32"))]
mod coverage;
pub mod idmap;
pub mod net;
pub mod render;
pub mod store;
pub mod tools;
pub mod ui;

use wasm_bindgen::prelude::*;

#[wasm_bindgen(start)]
pub fn start() {
    console_error_panic_hook::set_once();
    #[cfg(all(feature = "coverage", target_arch = "wasm32"))]
    coverage::install();
    wasm_bindgen_futures::spawn_local(async {
        if let Err(e) = app::run().await {
            web_sys::console::error_1(&e);
        }
    });
}
