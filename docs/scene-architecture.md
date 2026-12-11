# Scene architecture — incremental migration

Baseline: 00c6d83, visually accepted at 1.0, 1.2, 1.4 and 1.6.
Apple Core Animation separates model values from animated presentation
values and private rendering. GPUI publicly documents a hybrid retained/
immediate UI; its painting examples expose explicit paint primitives.
This project borrows the separation, not either implementation.

## Proposed boundaries
- App/model: search state, configuration and animation targets.
- Presentation: sampled animation values in logical design space.
- Scene: ordered draw descriptions for glass, results, glyphs and overlays.
- Backend: existing WGPU and Glyphon; Wayland owns backdrop blur.

## First increment
Extract only the existing intro scale and opacity into Presentation.
Preserve existing shader uniforms, glyph calibration, viewport, event
handling and GPU submission order. No new scene batching or compositor
surfaces yet. No dynamic scale updates or supersampling in this increment.

Next: validate the baseline visually, then extract immutable paint
descriptions without changing the existing rendering backend. Treat
dynamic scale handling as a separate task, not part of this refactor.

References:
- https://developer.apple.com/library/archive/documentation/Cocoa/Conceptual/CoreAnimation_guide/CoreAnimationBasics/CoreAnimationBasics.html
- https://github.com/zed-industries/zed/blob/main/crates/gpui/examples/painting.rs

## Second increment: immutable paint snapshot

Scene now groups selection, search, result-list, calculator and animated
presentation state. The existing uniform encoder consumes this value instead
of 22 separate state arguments. Initialization preserves the legacy initial
uniform values. The snapshot is stack-only and has no GPU resources; no
new render passes, shader changes, allocation or scheduling changes.
This is a paint-state boundary, not yet a general layer compositor.
