---
type: adr
project: "[[xtt]]"
summary: "The canvas is rendered by wgpu, on WebGPU where available and WebGL2 otherwise, with SDF quads for shapes, lyon meshes for paths and glyphon for text."
status: accepted
date: 2026-11-28
supersedes:
superseded_by:
---
# Render the canvas with wgpu on WebGPU, falling back to WebGL2

## Context
A whiteboard needs to draw thousands of shapes, paths and text at interactive frame rates while zooming and panning. The checkpoint commit (`6deef75`) introduced the renderer alongside the server and sync engine.

## Decision
The client renders through `wgpu` ([render/](../../crates/client/src/render/)):
- **WebGPU first, WebGL2 fallback**, chosen at startup; `Renderer::backend_name()` reports which.
- Instanced **SDF quads** for rectangles, rounded rectangles, ellipses, diamonds and stickies.
- **`lyon`** tessellation for lines, arrows and freehand.
- **`glyphon`** for text (Inter Regular bundled).
- An overlay pass (selection, handles, marquee, remote cursors) drawn last.
- PNG export renders offscreen on the live device, independent of canvas size and DPR ([eng3-render notes](../notes/eng3-render.md)).

The DOM is used only for chrome and the text editor ([[0010-dom-shell-bound-by-contract]]).

## Alternatives considered
No alternatives are recorded in the commits or docs.

## Consequences
- Measured 60 fps with 5,000 mixed elements on WebGPU (eng3 notes); paint-order-preserving layers keep draw calls low.
- Browser quirks land on us: Safari needed a `GPUAdapterInfo` polyfill (`3f0cf38`), and headless Chromium WebGPU hits device loss, so e2e runs both `webgpu` and `webgl2` projects.
- WebGL2 caps textures at 2048, which limits export scale.
- glyphon is axis-aligned, so rotated text isn't supported yet.
- Production must be served over HTTPS, because WebGPU needs a secure context ([[0014-one-fly-machine-with-sqlite-volume]]).
- Caching built content across frames became a major optimization ([[0017-keep-gpu-content-across-camera-frames]]).
