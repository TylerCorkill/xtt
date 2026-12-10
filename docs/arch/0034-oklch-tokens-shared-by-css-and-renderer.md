---
type: adr
project: "[[xtt]]"
summary: "All colours come from one OKLCH design system: nine hue ramps of thirteen steps defined as CSS variables and as compile-time sRGB constants in Rust, with tests failing when the CSS, the ramps or the swatch values drift, and no hex colours in CSS or the renderer."
status: accepted
date: 2026-12-01
supersedes:
superseded_by:
---
# OKLCH design tokens shared by CSS and the renderer

## Context
Colours were hard-coded hex in both the web UI and the renderer, and drifted apart. The design system from #40 defined OKLCH ramps (DESIGN.md §8). `cb8f031` (#41) moved everything onto it.

## Decision
- `xtt_doc::oklab`: sRGB ↔ OKLab ↔ OKLCH as **`const fn`** (own `ln`/`exp`/`sin`/`cos`/`atan2`), OKLab `mix`, WCAG `contrast`.
- [render/tokens.rs](../../crates/client/src/render/tokens.rs): **nine hue ramps × thirteen steps**, plus stroke, fill and sticky palettes, converted to sRGB at compile time.
- [style.css](../../frontend/src/styles/style.css) defines the same ramps as `--<hue>-<step>: oklch(...)`; semantic tokens reference them; `color-mix` in oklab.
- The `render::tokens` tests `include_str!` the CSS and `index.astro` and **fail when the CSS, the Rust ramps or the swatch `data-value`s drift**. Swatch buttons stay literal markup so the test can read them.
- **No hex colours** in CSS or the renderer; add or reference a token.
- Ink for contrast (`ink_for`) picks the ink farther in OKLab lightness.

## Alternatives considered
No alternatives are recorded.

## Consequences
- One source of truth for colour, enforced by tests.
- Vite must leave `oklch()`/`color-mix()` alone (`cssTarget` in `astro.config.mjs`).
- Stored element colours didn't change ([[0035-theme-mapped-palette]]).
