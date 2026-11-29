//! App glue: owns Store, Net, tools, Camera, Renderer; runs the rAF loop. OWNER: Eng 4.
//!
//! Per frame:
//!   1. net.poll()      → apply remote ops / snapshots to store, update peers
//!   2. input events    → tools → local ops → store.apply + net.send_ops (+ undo stack)
//!   3. presence        → net.set_presence (throttled inside Net)
//!   4. ui sync         → reflect tool/style/selection/peers/conn state in DOM
//!   5. if dirty        → renderer.render(Scene { culled elements via store.query(camera.view_rect()) })

use wasm_bindgen::JsValue;

pub async fn run() -> Result<(), JsValue> {
    // TODO(eng4)
    web_sys::console::log_1(&"xtt client booted".into());
    Ok(())
}
