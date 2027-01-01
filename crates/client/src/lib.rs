//! xtt-client — the wasm32 whiteboard client.
//!
//! Module ownership (see docs/ARCHITECTURE.md):
//!   app.rs, tools/, ui/  → Eng 4 (interaction & app shell)
//!   net/, store/         → Eng 2 (sync & doc model)
//!   render/              → Eng 3 (rendering)
//!   camera.rs            → shared contract (lead); change via team announcement

pub mod app;
pub mod camera;
pub mod idmap;
pub mod net;
pub mod render;
pub mod store;
pub mod tools;
pub mod ui;

use wasm_bindgen::prelude::*;

/// Ids of the library shapes a search finds, best first (the shapes panel's search box).
#[wasm_bindgen]
pub fn search_shapes(query: &str) -> Vec<String> {
    xtt_doc::shapes::search(query)
        .iter()
        .map(|s| s.id.to_string())
        .collect()
}

#[wasm_bindgen(start)]
pub fn start() {
    console_error_panic_hook::set_once();
    wasm_bindgen_futures::spawn_local(async {
        if let Err(e) = app::run().await {
            web_sys::console::error_1(&e);
        }
    });
}

#[cfg(all(target_arch = "wasm32", not(debug_assertions)))]
compile_error!("TEMP: XTT-86 demo, broken release build");
