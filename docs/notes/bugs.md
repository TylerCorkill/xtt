# Bug tracker (QA-owned)

Format: ## BUG-N [open|fixed] owner: <role> — title
steps / expected / actual. Owners mark [fixed] by editing the status only.

Severity: S1 = data loss / divergence / crash / board unusable; S2 = feature broken, workaround exists; S3 = minor.

## BUG-1 [fixed] owner: eng2-sync (protocol) + eng1-backend — S2: rejected batch can't be identified by the client → stuck in pending forever, local divergence
steps: `cargo test -p xtt-integration-tests --test robustness set_for_unknown -- --nocapture`. The client sends a valid-shaped batch that server validation rejects (non-finite transform; same for >10k points, text >20k, invalid z, …).
expected: a structured rejection naming the batch (e.g. `ServerMsg::Rejected { batch_id, code, message }`, or `Ack` with a status) so the client can drop it from pending and roll back or re-fetch the element. The rejecting client must end up converged with everyone else.
actual: only `Error { code: BadMessage, message: "batch 3 rejected: non-finite transform" }`; the batch_id exists only inside free text. The client keeps batch 3 pending, resends it on every reconnect (and it is rejected again), and its optimistic local state never converges with the server. Combined with BUG-2 this means a long pen stroke is visible only to its author and is lost on reload.

## BUG-2 [fixed] owner: eng4-interaction — S2: pen strokes are not capped to the server's MAX_POINTS (10,000)
steps: read crates/client/src/tools/draw.rs. While drawing, every pointer move pushes a raw point and sets `Field::Points(all points)`. On commit, `simplify(&abs, 0.5/zoom)` (RDP) reduces the count but does not bound it. A long, wiggly stroke at high zoom stays above 10k points.
expected: the committed stroke has `points.len() <= xtt_doc::validate::MAX_POINTS`: raise epsilon until it fits, or split it into several Freehand elements. Live updates during a drag should also be coalesced (one op per rAF at most) and bounded.
actual: the server rejects the whole batch (verified: 110k points gives `Error`, see BUG-1). Also every live update re-sends the whole point array, so bandwidth is O(n²) over a stroke, and sends are throttled at 60 msg/s per connection. To verify in e2e once the wasm build works again.

## BUG-3 [fixed] owner: eng4-interaction — S3: `tools::tests::resize_corner_and_shift_keeps_aspect` fails on float exact-compare
steps: `cargo test -p xtt-client --lib tools::tests::resize_corner_and_shift_keeps_aspect`
expected: pass (compare with a tolerance, e.g. `(a-b).abs() < 1e-3`).
actual: `left: (100.0, 100.0, 300.0, 120.00001) right: (100.0, 100.0, 300.0, 120.0)`. As of 22:5x, 4 other tools tests also failed in one run and passed in the next; probably work in progress.

## BUG-4 [fixed] owner: eng2-sync — S1: z keys grow ~1 char per 5 top-inserts → board rejects new shapes after ~1.3k elements
steps: create elements on top repeatedly (`zindex::between(top, None)`), see tests/integration/examples/zgrowth.rs.
fix (lead): appending on top increments a length-prefixed integer head ("a1".."az","b11"…) → 4 chars after 5,000 inserts. Test: `zindex::tests::top_inserts_stay_short`, `edge::thousands_of_top_inserts_are_accepted`.

## BUG-5 [fixed] owner: eng4-interaction — S2: first keystrokes after placing text/sticky are eaten as tool shortcuts
steps: sticky tool, click, type immediately → "Fast typing" stored as "t typing". The editor opened on the next rAF.
fix (lead): pointerup drains the input queue synchronously (app.rs `drain_now`), so the editor is focused inside the gesture (also required for the iOS keyboard). e2e: ui.spec.ts "text entry".

## BUG-6 [open] owner: eng3-render — S3: no recovery from GPU device loss
headless Chromium's SwiftShader WebGPU loses the device even for a plain JS WebGPU page (environment), but a real device loss (driver reset, GPU switch) also leaves a blank canvas. Expected: recreate the renderer, or fall back to WebGL2.
