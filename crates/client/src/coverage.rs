//! Coverage builds only (`--features coverage` with nightly `-Cinstrument-coverage`; see
//! scripts/wasm-coverage.sh): `window.__xttCoverage()` returns this page's LLVM coverage
//! profile (the bytes of a `.profraw` file), which the e2e run saves before the page closes
//! (tests/e2e/specs/coverage.ts). `llvm-profdata`/`llvm-cov` turn those into a report.

use wasm_bindgen::prelude::*;

pub fn install() {
    let dump = Closure::<dyn Fn() -> js_sys::Uint8Array>::new(|| {
        let mut out = Vec::new();
        // SAFETY: minicov needs no other capture or reset running at the same time; the
        // page's wasm is single-threaded.
        unsafe { minicov::capture_coverage(&mut out) }.expect("capture coverage");
        js_sys::Uint8Array::from(&out[..])
    });
    if let Some(w) = web_sys::window() {
        let _ = js_sys::Reflect::set(&w, &"__xttCoverage".into(), dump.as_ref());
    }
    dump.forget();
}
