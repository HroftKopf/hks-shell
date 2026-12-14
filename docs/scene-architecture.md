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

## Third increment: reusable glass paint resolution

GlassLayer resolves logical dimensions, contour parameters, outline, dynamic
shadow and raster margin from the existing material and caller-supplied curve.
The uniform encoder uses the resolved fields without changing the existing
formulas or WGSL ABI. This is a reusable panel paint-data boundary, not a
multi-layer draw engine. The curve constructor remains launcher-specific;
additional window shapes and positioned panels are future work. No new GPU
passes, textures, blur requests or animation behavior are introduced.

## Fourth increment: text, icon and shape paint descriptions

TextLayer and IconLayer borrow the existing shaped buffers and custom glyphs,
then lower to Glyphon TextArea in exactly the original order. Raster anchors,
clipping, color, scale, caching and viewport are unchanged. ShapeLayer resolves
the existing four shader corner channels without changing the shader ABI.
These are initial paint adapters, not independent renderable scene nodes:
text still uses Glyphon buffers and inner shapes still use the launcher shader.
General positioning, independent contour geometry, and ordered multi-layer
composition remain follow-up work. No extra GPU resources or passes.

## Fifth increment: ordered composition

GlyphCommand distinguishes text and icon commands and GlyphBatch lowers them
in insertion order into the existing single Glyphon batch. RasterPlacement
encapsulates the viewport/scissor rectangle. The launcher executes an explicit
analytic-background then glyph-batch order inside its original render pass.
No arbitrary interleaving, independently positioned glass panels, or clipping
hierarchy yet; those require a separate shape backend. No additional GPU passes
or textures. The existing calibrated anchors are unchanged.

## Sixth increment: opt-in positioned panel backend

PanelRenderer prepares separately bound uniforms for positioned continuous-corner
panels, then composites them back to front with premultiplied alpha. It reuses
Curve support planes and the approved corner law; the existing radius clamp
and half-pixel inset are retained. The standalone shader draws fill and outline
only. Backdrop blur, shadows, nested clipping and batching optimization are
not implemented here. Full-target triangle per panel is a prototype, not an
optimized compositor. The launcher does not instantiate this backend.

## Seventh increment: tree, frame and live-scale foundations

LayerNode traverses parent-first, then children in insertion order. Local
translation, positive uniform scale, inherited opacity and rectangular clip
are resolved into positioned panels. The optional panel backend consumes the
tree. Rounded ancestor masks, group isolation, and arbitrary text/shape
interleaving are not implemented. Uniform updates are coalesced at present;
existing animation tick ordering and timing remain unchanged. A current
surface's preferred scale is applied at the next flush, preserving logical
layout and recalculating raster padding and physical text anchors. A failed
surface acquisition retains the redraw request. Supersampling is deferred.

## Eighth increment: architecture consolidation

The active launcher caches exact continuous-corner geometry (64 LRU entries;
no quantization). Positioned panel bindings can be reused by command slot and
only changed uniforms are uploaded. Logical split layout has fixed sidebar and
minimum content constraints. The existing intro animation samples a shared
keyframe function. WindowSpec describes future xdg_toplevel constraints; it
is not an actual Wayland window. Rounded ancestor masks and isolated group
opacity still need a compositing target/mask implementation; rectangular clip
and inherited opacity are not equivalent. The new panel backend still needs
an integrated GPU smoke test. Do not mark the entire engine complete until
these are implemented and tested. Keep the approved launcher path intact.

## Ninth increment: isolated panel composition

The new panel compositor consumes a balanced Begin/Draw/End plan. Subtrees
with fractional opacity and children, or continuous masks, render to a
transparent target and are composited once. Nested masks use the same
support-plane distance field. Targets are reused per simultaneous depth and
resized with the target. This is intentionally isolated from the launcher.
It is a correctness-first prototype: full-target group textures and per-draw
uniforms, no glyph interleaving, no GPU performance measurements yet.

## Tenth increment: real xdg-shell scene preview

Run `cargo run --locked --features lab -- --scene-preview` to exercise GroupRenderer in a separate
resizable Wayland toplevel. It bypasses launcher IPC, acknowledges configure,
uses fractional-scale events and a viewport, and redraws only when dirty.
A fixed 200-logical-pixel sidebar and resizing content pane test the layout;
overlapping test panels deliberately extend beyond the rounded content mask.
The preview is not the final settings UI: no text, controls, backdrop blur,
or settings persistence yet. It requires a real Wayland/GPU smoke test.

## Eleventh increment: live scene text, blur and animation

Scene labels are ordered composite commands, drawn into the same group target
as panels. Shared Glyphon atlas/font system, distinct renderer slots prevent
vertex overwrite before submission. Preview requests optional compositor blur
with a continuous logical region and uses a retargetable elapsed-time opacity
track. Text shaping is still per draw; image/custom glyph icons and migration
of launcher animation tracks remain follow-up work. Preview only, no launcher
visual changes. No GPU timing measurements or compile verification here.

## Twelfth increment: icons and active resource reuse

Scene icons use the existing freedesktop IconCache and Glyphon custom glyphs,
ordered alongside labels and panels. Missing themed icons are skipped. Text
shape buffers are retained by draw slot and reshaped only when text or metrics
change. GroupRenderer now uses the bounded exact CurveCache and persistent
panel uniform slots. Group-composite uniforms remain per draw. Existing
launcher easing functions move unchanged to the animation module; panel,
selection and mode progress share the normalized helper, but legacy scroll
and per-feature track ownership remain. No visual or compile validation here.

## Thirteenth increment: launcher CPU profiling and shaping reuse

Set HKS_PROFILE=1 before starting the launcher daemon. Bounded samples collect
configure, resize, refresh, blur, surface acquisition, uniforms, Glyphon,
encoding, submission and present durations. Reports after idle (or shutdown)
are CPU wall times, not GPU timestamps or compositor FPS. Animated height no
longer resizes full-row shaping buffers; unchanged input, chip, rows and hints
reuse their shaped buffers. Selection and icon placement remain live. Swapchain
resize and compositor blur semantics remain unchanged pending measurements.

## Fourteenth increment: composition correctness and resource ownership

Stable checkpoint: checkpoint/launcher-perf-stable (20497b1). Composition
commands carry local-to-world geometry scale separately, so a scaled compact
panel retains its local support planes and corner radius. Reject invalid clip
rectangles. The masked group's own background bypasses its first coverage
multiply; the group applies the silhouette once. Persistent group uniform and
binding slots update only when data changes; retained textures are cleared on
resize. Preview sidebar uses reusable vertical row layout and a continuous
mask. This increment does not change the legacy launcher render path. Tests
added for geometry scale, clipping and layout; build/GPU validation pending.

## Fifteenth increment: experimental fixed launcher canvas

HKS_FIXED_CANVAS=1 opts into a fixed backing surface when client-defined blur
is supported. Visual height and physical allocation are separate. Intro x
scale and fractional panel height are sampled without per-frame Wayland size
requests; text keeps the existing raster placement. Blur and input region use
explicit canvas mapping. Capacity is reserved at open and grows before a larger
target. Legacy path remains default. Build and visual validation pending; frame
callbacks and full launcher Scene Graph migration remain open.

## Sixteenth increment: frame scheduling and elapsed-time scroll

HKS_FRAME_CALLBACKS=1 together with HKS_FIXED_CANVAS=1 enables experimental
Wayland frame-callback gating on the launcher. Pending redraws are retained;
input and repeat continue to be serviced while waiting. Failed acquisitions
retry without waiting on an uncommitted callback; after 100 ms the gate opens
as a fallback. Only callbacks matching the active surface's pending proxy
release the gate. Scroll now uses elapsed-time exponential decay, calibrated
to the old 0.22 step at 180 Hz, with exact terminal snap. Fixed-canvas intro
frames avoid full refresh when the integer visual height is unchanged.
Neither callback pacing nor fixed canvas is enabled by default. Compile,
GPU timing and visual validation pending; launcher still has specialized
analytic/glyph composition rather than full generic Scene Graph migration.

## Seventeenth increment: retained launcher glyph preparation

Track glyph invalidation independently of analytic shader uniforms. Caret,
hover and other shader-only redraws reuse prepared Glyphon vertices and atlas
entries. Query/placement, reveal, row selection, scroll, resize and scale
invalidate the glyph batch when they change. Ghost and calculator shaping
retain exact content keys. Row icon sources are resolved only when the list
changes, while presentation updates their existing glyph positions. Atlas
trim occurs before rebuilding the batch, not during reuse. Specialized
launcher analytic layer remains distinct from generic group rendering; full
migration is not claimed. Build and visual checks pending.

## 4.4 / 4.5: shared composition contract and frame gate

Checkpoint: checkpoint/launcher-animation-stable (5a0b808). Both renderers
share color-pass construction; launcher root isolation is an explicit
composition decision, preserving the existing analytic material, glyph order
and transition shader. The generic tree remains a separate lowering backend;
this is not a full migration of launcher controls into LayerNode.
FrameGate models committed callback waits, failed acquisition retries and a
100ms watchdog. HKS_FRAME_CALLBACKS=1 is independently opt-in; default FIFO
behavior is unchanged. Dismissal bypasses the callback gate to preserve the
approved 100ms fade and 60ms backdrop cutoff. Tests cover root isolation and
frame gate state; compile and visual validation pending.

## 4.4: shared isolated composition resources

RootEffect now owns the existing full-scene transition shader, uniform,
isolated target and cached binding; launcher no longer constructs composite
passes or transition bindings itself. Generic nested groups and root effects
share ColorTarget allocation and the color-pass contract. Neutral frames
still draw directly; active effects reuse bindings until dimensions change.
Shader, uniform layout, raster placement, draw order and backdrop timing
are unchanged. Launcher remains a specialized material + retained glyph
batch rather than a per-control LayerNode tree. This establishes reusable
composition infrastructure, not full per-control scene graph migration.
Build and visual regression validation pending.

## 5.2: asynchronous GPU timestamp profiling

HKS_GPU_PROFILE=1 enables supported encoder timestamp queries. Four bounded
readback slots, nonblocking polling, skipped samples when the ring is busy.
Scene and transition times plus separate direct/effect totals are reported
in milliseconds every two seconds or at dismissal. HKS_PROFILE=1 additionally
reports CPU wall times. GPU samples exclude compositor backdrop blur, display
presentation, and glyph upload work outside the measured encoder. Last queued
samples can be lost when a surface is destroyed; no blocking drain is added.
No device feature or query allocation changes in the normal path. Build and
runtime validation pending.

## 5.9: experimental persistent GPU resources

HKS_PERSIST_GPU=1 parks the renderer after dismissal, dropping the WGPU
surface before the Wayland surface owner. Instance, adapter, device, queue,
pipelines, font system, glyph atlas, and caches remain resident. A new
compatible surface is configured on the next open; incompatible formats or
limits fall back to fresh initialization. Per-opening state is refreshed,
root effect targets released, and GPU readback continues without blocking.
The ordinary path still drops the renderer. Compare [gpu-lifetime] reuse
milliseconds and Configure spans to the cold baseline. First opening remains
cold; resident RAM/VRAM increases while hidden. Build and visual validation
pending.

## 5.9.1: startup GPU prewarm

HKS_GPU_PREWARM=1 with --daemon initializes retained GPU resources before
entering the event loop. A roleless, uncommitted wl_surface is used only for
adapter/format compatibility; no swapchain configure, buffer attach, present,
keyboard grab or visible window. The probe WGPU surface is dropped before
its Wayland owner is destroyed. Prewarm implies persistent GPU resources;
normal direct launch retains the previous lazy startup behavior. First
visible open still configures a real surface with the actual fractional scale.
Cold shader compilation or initial glyph uploads may still occur on first
render. Compare startup prewarm and first reuse log lines. Build/runtime
validation pending.

## 5.3: fixed canvas validation and swapchain instrumentation

HKS_FIXED_CANVAS=1 remains opt-in pending visual comparison. Logical height
changes no longer imply actual swapchain changes; profile Stage::Swapchain
counts only real configurations (including initial attach and recovery).
Fixed canvas preserves fractional visual height across capacity growth and
configure events, skips redundant curve resolution, and bounds analytic
fragment work to the current panel plus original shadow padding. Input
coordinates undo the centered root GPU transform on both axes. Tests cover
scissor bounds and inverse transform. Compare identical workloads with and
without fixed canvas, including GPU times and resident memory. Supersampling
is removed from the project roadmap by user decision; native fractional
scaling remains. Build and visual validation pending.

## 5.3 / 5.4 / 5.6: initial backing allocation and bounded effect pass

Cold attach and retained renderer reattach receive the canvas capacity before
configuring the surface, removing the compact-to-capacity reconfigure. Real
scale changes and surface recovery can still require additional configurations.
The transition pass clears the entire destination, then scissors its fragment
work to the transformed source paint bounds with the full blur kernel and
bilinear safety margin. Source texture size, shader weights, uniform layout,
blur timing, and default non-canvas path remain unchanged. The optimization
targets client-side effects, not Niri's backdrop blur. Build, visual and
performance validation pending.

## 5.8: backend selection and memory experiment

Vulkan is the default instance backend (launcher and scene preview), while
WGPU_BACKEND overrides it explicitly. HKS_LOW_MEMORY=1 selects the WGPU
MemoryUsage allocation hint for the launcher, not a hard VRAM limit.
CPU icon bitmap payloads are bounded to 16 MiB opaque and 4 MiB faded;
when a cache exceeds its budget it clears its entries before insertion.
Decoded sources and stable IDs are retained. HKS_MEMORY_PROFILE=1 reports
bitmap payload counts, decoded raster bytes and SVG count at prewarm and
hide. This does not account for SVG tree allocations or Glyphon GPU atlas.
Compare identical launch workloads with and without HKS_LOW_MEMORY; build
and runtime validation pending. Explicit WGPU_BACKEND=all restores old
backend probing where supported.

## 5.8 / 5.7: measured memory policy and watchdog

On the reported RTX 3060 workload Vulkan-only reduced PSS from about 204
MiB to 116 MiB. The MemoryUsage experiment reported 16 MiB VRAM while
hidden, versus an earlier 196 MiB snapshot, with retained renderer attach
6.58–9.32 ms. These are not controlled matched visible-state measurements.
MemoryUsage is now the default for launcher and preview; HKS_LOW_MEMORY=0
restores the upstream default. FrameGate preserves the first successful
commit timestamp while the same callback is outstanding, so watchdog
fallback cannot re-arm itself every frame. Frame callbacks remain opt-in.
No change to the animation curves or shader. Runtime verification pending.

## 5.5 / 5.7 / 5.8: presentation-only updates and final diagnostics

Scroll, selection lift and fixed-canvas height ticks update presentation without
rebuilding result strings, hints or icon-name vectors. Target changes still
publish content immediately; collapse completion and input use full refresh.
Scrollbar math is shared. Unchanged scroll/lift setters skip icon placement.
HKS_PROFILE records Visual, PresentInterval and CallbackInterval; the latter
two are client timings during animation, not actual display presentation.
Gaps over 100 ms are excluded, so these metrics cannot prove absence of stalls.
HKS_MEMORY_PROFILE reports file-index estimated allocated payload and storage
(excludes allocator/hash-table metadata) after the background walk. Compile and
runtime validation pending; fixed canvas and callback pacing remain opt-in.

## Stage 5 final validation: pacing and housekeeping diagnostics

Reported 180 Hz, 3440x1440, scale 1.2: Visual 0.001–0.002 ms,
steady Refresh about 0.59–0.63 ms, typical callback intervals around 5.55 ms.
The user reported no visible regressions or noticeable freezes after 0e70613.
Observed maxima of 82.458 ms (present) and 99.864 ms (callback) do not by
themselves identify a rendering stall. The index counters total about 37.12 MiB
for 100,000 files and 9,046 directories, excluding allocator/hash metadata.

HKS_PROFILE now reports >100 ms gaps separately as PresentGap and CallbackGap;
these can include idle time between independent animation bursts, not only
stalls. SlowDispatch, SlowIpc, SlowConfig, SlowUsage and SlowClipboard record
wall-clock operations taking at least 2 ms. They may overlap other spans and
are not additive. Samples remain bounded per stage. No clipboard payloads,
paths or IPC data are logged. This is diagnostic only: no scheduler, defaults,
render geometry, effects or animation curve changes. Fixed canvas, prewarm and
callback pacing remain opt-in pending final matched measurements. Build and
runtime validation of this increment remain pending.

## Stage 5: measured checkpoint and handoff to Settings UI (2026-12-12)

Accepted for the tested Arch Linux / Niri / RTX 3060 configuration at
3440x1440, 180 Hz, fractional scale 1.2. Runtime diagnostics from 486b512
with HKS_FRAME_CALLBACKS=1, HKS_FIXED_CANVAS=1, HKS_GPU_PREWARM=1,
HKS_PROFILE=1, HKS_GPU_PROFILE=1 and HKS_MEMORY_PROFILE=1:

| Metric | Observed value |
| --- | ---: |
| PresentInterval, weighted mean (1038 samples) | 5.525 ms |
| CallbackInterval, weighted mean (1027 samples) | 5.658 ms |
| PresentInterval maximum | 32.482 ms |
| CallbackInterval maximum | 32.059 ms |
| PresentGap / CallbackGap | none reported |
| Visual maximum | 0.002 ms |
| Configure maximum | 32.623 ms |
| Refresh maximum | 25.104 ms |
| SlowDispatch maximum | 32.641 ms |
| SlowClipboard maximum | 2.754 ms |
| RSS, hidden | 244.47 MiB |
| PSS, hidden | 124.56 MiB |
| GPU process memory, hidden (nvidia-smi) | 16 MiB |
| Swap | 0 |
| Estimated file-index allocation | 37.12 MiB |

Means are weighted by the reported sample counts using rounded series means.
The preceding test reported no noticeable freezes or visible regressions.
The new test did not reproduce the earlier 82–100 ms intervals; this is not
proof of a fixed stall or physical 180 FPS. SlowDispatch includes nested
configure, search and refresh work and is not an independent attribution.
The isolated clipboard sample does not rule out future blocking reads.
No matched visible-state memory or cross-compositor comparison was supplied;
full test-suite output and CI success have not been independently verified.

Stage 5 implementation is accepted as a practical development checkpoint;
remaining measurements are follow-up rather than blockers for Stage 6.
Keep the approved launcher appearance, animation timings, FIFO fallback and
current option defaults. Fixed canvas, frame callbacks, GPU persistence and
prewarm remain opt-in pending compatibility and controlled A/B validation.
Vulkan and MemoryUsage remain defaults. Do not claim a full generic scene
migration or exact compositor presentation timing. No runtime source changes
in this checkpoint. Stage 6 can build on the existing xdg-shell scene preview,
shared layout and composition primitives while preserving the launcher path.

## Experimental liquid mode selector

The default search bar is clean: implicit All scope, no chip or inline mode
buttons. Tab opens a 215 ms compact chooser, then Tab/Shift+Tab cycle scopes;
click or Enter confirms, Escape cancels to All. Editing the query confirms
the scope and restores results after closing the chooser. Existing expanded
results temporarily collapse before the morph and are restored on completion;
this avoids changing the approved full-width results layout. The selected scope
is shown in the empty-input placeholder after confirmation.

The compact 580x54 logical silhouette blends the approved continuous panel
into a smooth union of a shrinking left panel and three circular droplets.
The necks separate as smoothing decreases. Droplets overshoot 6 logical px
and settle independently of the search panel. Icons fade in from 20% progress
and sharpen through six cached Gaussian-blur levels (up to 3 logical px),
without an additional GPU pass. The last droplet uses the client shadow margin
for its brief overshoot; compositors without this margin may clip its edge. The final
panel is 394 px wide with three 54 px nominal buttons and 8 px gaps. The same
distance law drives the client blur/input mask on compatible Niri, using
conservative integer scanlines (no extra surface or GPU pass). The legacy
compositor fallback may not match the detached blur outline. Geometry tests
cover final gaps and fractional scales. Build, visual timing, legacy behavior
and region-generation cost have not yet been validated on hardware.

### Video-matched selector timing refinement

Inspected the original 60 fps reference frame-by-frame: the compact field
retracts, a connected chain of unequal lobes forms, the leftmost separates
first, the remaining lobes separate in succession, and icons become legible
while the last neck is still present. The outer lobes overshoot and settle at
different times. The recorded clip has duplicate frames and camera movement;
keyframes are visually fitted and adapted from four buttons to three, rather
than an exact measurement of the original motion. Keep the requested 215 ms
runtime, original icon set, and stationary left edge. Track the search field's
right edge separately (slight inward overshoot, then recovery), independently
animate each droplet's center and radius, and use three staggered neck releases.
The icon alpha and Gaussian blur levels follow the individual droplet tracks.
No extra surfaces or GPU passes. The CPU mask, hit-test and WGSL use matching
track values. Runtime visual and performance verification remain pending.

### Approved V14 liquid selector

550 ms. One squared-height profile, generated in Rust and uploaded as 2048
packed uniform samples, defines compact glass and conservative Wayland regions.
The V14 preview's PCHIP timing, smooth maximum (720 squared px), saturation
at 27², and spatial Gaussian smoothing are retained. The bar is 54 px high;
mode lobes grow from vertical radii 27/20/17 to 27 px, with fixed horizontal
radius 26.5 px at the reference width. Icons appear from 50% onward. Compact
material is static (configured tint/alpha/outline), without moving highlight
or exterior shadow; expanded panels retain their original material. A selected
scope is highlighted only once the morph is complete. GPU outline distance is
computed from local profile segments, rather than the preview's raster EDT.
Native visual validation and performance measurements are still required.

### V14 native refinement

440 ms, independent horizontal radii for the three lobes, with a brief
compression and recovery as the chain separates. Vertical lobes remain
within the original 54 px envelope; endpoint geometry and icon timing remain
unchanged. Compact coverage uses a minimum 0.85 physical-pixel AA half-width
(with a degenerate-gradient cap). Static material and constant outline are
retained. Native visual testing is required.

### Asymmetric droplet geometry (shape pass)

Keep 440 ms and the existing V14 material and antialiasing. A monotone
polynomial coordinate warp changes the leading and trailing cap curvature
independently during extraction; the lobes return to their original final
ellipses. Pairwise neck release is staggered, with a longer broad-chain
phase. The same field drives the shared GPU profile, Wayland mask and mode
hit test. Visual comparison against the supplied reference remains pending.

### Compact edge coverage

Search font 20 logical px, with a small upward baseline adjustment. Compact
silhouette coverage integrates vertical pixel overlap over twelve horizontal
subsamples in physical raster coordinates. The inner outline coverage is
computed from a disk-inset version of the same sampled profile. Material and
animation tracks are unchanged, and the expanded-panel AA path is retained.
No extra textures or GPU passes. The compositor blur region remains integer
rectangles; its boundary may still differ from the fractional GPU coverage.
Native GPU timing and visual validation remain pending.

### Shared curvature transitions

The existing support-plane curvature-ramp geometry is now the source of
compact search silhouettes too. `geometry::smoothing` shares the curvature
integral, independently bounded ramp lengths and a C2 deformation envelope.
`Curve::horizontal_section` inverts the same support planes for the sampled
morph, including the compositor mask. The right cap stretches along this
profile with an additional locally blended Bezier tip; the left cap retains
the common contour. The current corner_transition and radius are reused;
no second config knob. The old 0.5px horizontal inset of the continuous
panel now also applies to the compact bar. Droplet chain, timing and GPU
coverage path are unchanged. Other internal shader plates still use their
existing geometry; they are not yet migrated to the shared contour.

### Universal corner geometry for controls

All rounded analytic launcher controls now resolve through the shared
curvature-ramp integrator. Each rectangle has independent straight-side
budgets; circles and zero smoothing use exact circular distance. Eight
cached control profiles (caret, hover, selection, calculator, two icon
sizes, scrollbar track and thumb) upload 32 support planes each, keeping
the uniform within 16 KiB. Generic positioned panels and group masks use
the same general rectangle resolver at their own dimensions. Per-element
smoothing values remain configurable. The approved outer launcher and
liquid chain are unchanged. SVG icon paths remain separately authored.
Native compilation, shader validation and performance checks remain pending.

### Built-in macos-style theme

`renderer::theme` owns the preset and foreground/secondary/symbol/accent
palette. It is the default even for existing configs; legacy material keys
remain parseable but preset material wins. Geometry stays configurable.
Compact glass uses a constant 0.82 tint alpha; expanded glass gradually
reduces to 0.50 to retain backdrop colors. The compact shadow is a Gaussian
integral of the shared liquid silhouette, with no overlapping per-button
shadow layers. Selected rows use a blue plate and white text. Native app
icon colors are preserved. Other theme variants and settings UI are not yet
implemented. The separate scene preview window retains its sample palette.
Native visual validation, shader compilation and GPU timing are pending.

### Fixed launcher geometry and icon tiles

The launcher uses 540 logical px, vertical anchor 0.45, radius 27 and
transition 1.0 regardless of old configuration values. The previous
186px mode group reservation is retained at the new width: the search
bar is 354px with modes open, rather than 394px. Button positions relative
to the right edge, radii, icon sizes, motion tracks and timing are unchanged.
The theme supplies opaque white result-icon tiles and a subtle 14% shadow
with 1.4px downward offset, using the existing tile contour and render pass.
The old config keys remain parseable but cannot override fixed geometry.

### Mode chooser to result list

A fully opened chooser uses a distinct 170 ms absorption transition on
confirmation. The existing 440 ms compact morph is unchanged. The body
expands in width and height concurrently, absorbs the three lobes with a
smooth union, and fades their blurred symbols early. Shared CPU/WGSL
geometry drives the glass outline and compositor blur region. The same
phase drives both directions: the body height grows over 140 ms and
result content fades in over the full 170 ms transition, with a temporary
3 logical-pixel glyph blur that resolves as opacity increases. Ordinary
compact-to-list expansion uses the same visual treatment over 190 ms.
Only result glyphs are isolated during blur; the neutral path retains the
single glyph batch and releases the temporary target.
Tab and Shift+Tab transitions discard keyboard and pointer input until
mode, panel and scope animation tracks finish and the final frame is
successfully submitted. Held navigation keys are canceled, not replayed.
Tab from a list reverses all tracks simultaneously, and retargeting
during a merge preserves the current phase, rows and height endpoint.
Ordinary compact morphs retain their existing paths. Native validation
is pending.

The chooser-to-list transition promotes a normal blur-enabled surface to the
fixed backing canvas once before the height tween, retaining that canvas until
close. This avoids repeated Wayland configure/swapchain changes during absorption
and keeps stationary mode symbols pixel-snapped. Other opens still use their
existing canvas policy. No transition duration or shape track is changed.

## Stable edge transition

The fixed backing canvas is now enabled by default when client blur/input
regions are supported. HKS_FIXED_CANVAS=0 selects the legacy resize path.
Plain compact and expanded panels use the same analytic antialiasing and
shadow. The compact chooser blends its sampled contour into the analytic
body/lobe endpoints; confirmation starts from that identical endpoint.
Vertical corner ramps use a C2 envelope with extra side-length budget rather
than an abrupt change in ramp slope. No additional GPU pass is introduced.
Native visual and memory validation are still required.

## Surface lifetime under hotkey stress

Hidden -> Opening -> Visible -> Closing -> Hidden serializes toggle requests.
Opening settles after a successful final intro submission; repeated toggle
requests during Opening/Closing are discarded, not queued. Layer configure
and closed events are accepted only from the active wl_surface; fractional
scale and frame callbacks already check their active proxies. A validation
error or lost surface discards the renderer without parking it and leaves the
daemon hidden; the next open initializes clean resources. Outdated surfaces
are reconfigured and retried. The known wgpu 30 unconfigured-surface panic
at acquisition has a narrowly scoped recovery path; unrelated panics still
propagate. No changes to shader geometry or animation durations. Native
compile and repeated hotkey stress testing remain necessary.

## Settings window — first functional preview

`--settings` opens an independent xdg-toplevel using the existing GroupRenderer
and native fractional scaling. The left 200 logical px category panel stays
fixed; the content panel resizes. Both use the shared continuous-corner panel
geometry. Their union defines the compositor blur and pointer regions, leaving
a transparent gap. Mouse category selection, Up/Down, Escape and a close button
are implemented. General can open an existing TOML config via xdg-open; other
pages display current values read-only. No settings are silently persisted and
no new runtime dependencies are introduced. The launcher daemon and its surface
lifecycle are unchanged. Native build and visual tests are pending.

Settings layout v2: 820x560 initial, 680x420 minimum, fixed 200 px sidebar,
compact category rows with bundled colored symbols, separate glass panes,
compact section groups with inline values, and bounded Back/Forward history.
The close control lives at the top left. Configuration remains read-only in
this preview except for opening the existing TOML in an external editor.
No inert search field or nonfunctional appearance selectors are displayed.

Settings v3 uses a separate 24 logical px outer radius for its panels and
compositor regions (launcher radius remains 27). Preference groups are centered
and capped at 680 px; values use Glyphon right alignment. Launcher position
has a 20–60% stepper in 5-point increments, saved as optional
`launcher.position_percent` with comment-preserving TOML editing and atomic
replacement. The default stays 45%, and legacy keys remain ignored.

Settings v4 removes the internal close control and Escape dismissal. The
xdg-toplevel Close event from Niri is the normal close path. The navigation
header follows the centered preference groups. Appearance has a real Reduce
transparency switch: `glass.reduce_transparency` defaults to false and sets
material alpha to 1 after the theme preset, in both the launcher and settings.
The existing compositor blur protocol remains unchanged. Settings edits share
the validated, comment-preserving atomic TOML write path.

Settings v5 expands the sidebar to the reference category order (excluding AI/Siri),
retains Language and About, and uses clipped, wheel-scrollable rows with
selection reveal on keyboard/history navigation. Spotlight contains the existing
launcher controls. New system categories are explicit placeholders, not simulated
system controls. The launcher Settings icon is a simple six-tooth vector gear.

Settings outer panel radius is now 20 logical px, matching the reference Niri
window radius. The shared constant also controls the blur and input regions.
The continuous-corner curve and launcher geometry are unchanged.

Settings v6 uses a single opaque neutral light-gray window with a 20px outer
circular contour and an inset 188px sidebar with 17px continuous corners,
white 1px outline and a soft layered ambient shadow. The content is flush with
the opaque window backing; no compositor blur is requested for settings.
The Light theme replaces macos-style (accepted as a legacy TOML alias), while
the launcher's existing glass appearance and transparency override stay intact.

Settings v7 replaces stacked shadow plates with a single analytic soft contour:
22 logical px falloff, offset 5 px right, 27 px rightward support. The outer
window clips the other sides, and the content no longer repaints the shared
background over the shadow. Sidebar categories use 15px labels and 22px icons;
preference rows use 14px labels. Native fractional-scale mapping is unchanged;
settings logs the received scale numerator for verification.

Settings v8 widens the sidebar to 200 logical px and softens its shadow:
49 px falloff with the existing 5 px rightward offset (54 px total support,
twice the previous rightward reach), with maximum alpha reduced to 0.09.
The outer window still clips the shadow at the narrow surrounding insets.

Settings v9 reduces sidebar shadow alpha to 0.07, preserving its 54 px
rightward reach. Back/Forward share one circular capsule with a 0.7 logical px
white outline and an independent 9 px soft shadow offset 1.5 px downward.

Settings v10 uses mirrored, centered vector chevrons in the navigation capsule,
a subtle 1px by 16px divider, and a softer 12px shadow with alpha 0.035 and
1px downward offset. The white 0.7px outline and sidebar styling are unchanged.

Settings v11 applies independent 115% UI zoom to text, icons, controls,
layout and hit targets, before native Wayland fractional raster scaling.
Sidebar width is 210 design px (241.5 logical px after UI zoom); outer
padding, gap, sidebar outline, radius and tuned shadow stay unchanged in
logical coordinates. Initial/minimum dimensions are 943x644 and 782x500.

Settings v12 clips navigation hover to a half of the shared capsule instead
of painting an independent rounded button, and redraws all 17 category
SVG icons with consistent tile dimensions, symbol weight and restrained
color gradients. The launcher Settings app icon is unchanged.

Settings v13 replaces the sidebar headings with a category search and local
user identity (USER/LOGNAME). Search uses compositor XKB keymap text and
supports Backspace, Ctrl+A to clear, Enter to select, and Escape to unfocus.
It filters category rows, not individual preference values. Category icons
have heavier rounded symbols and baked SVG shadows, with padded raster bounds
preserving the previous visible tile size; labels request medium weight.
Sidebar and navigation shadow alpha are both reduced by 15%.

Settings v14 corrects scene glyph color management for UNORM UI targets
(Glyphon Web color mode), snaps icon quads to integer buffer pixels and
uses only the parent clip instead of clipping the icon's fractional own
bounds. Bundled settings SVGs use cached 4x supersampling with box coverage
averaging in premultiplied RGBA. The atlas and draw sizes remain native;
other launcher icon rasterization paths are unchanged.

Launcher GPU prewarm in hidden daemon mode and detached renderer retention are
now defaults, not opt-in experiments. HKS_GPU_PREWARM=0 disables the initial
warmup; HKS_PERSIST_GPU=0 disables both retention and prewarm for low-memory
or cold-path comparisons. Bare hotkey startup does not prewarm before showing;
its first open is cold, but subsequent opens reuse the renderer. Frame callback
pacing remains independently opt-in.

Built-in app results with a `builtin:` ID, launch action and icon own their
complete icon tile. Their glyph fills the 34px result-icon footprint instead
of the standard 27px inset. A packed 256-row uniform mask suppresses the
standard white backing and its shadow for those rows, in search and browse
including scrolling and reveal. Future built-ins can define their own tile
color and decoration in SVG; external app and file icon styling is unchanged.

The launcher settings category is named Launcher. Sidebar search uses a
shared vertically centered single-line layout for placeholder and typed
text, an independently rendered caret based on shaped text advance, and
measured horizontal scrolling for long queries. No character-count truncation.

Sound settings use an isolated Pulse-compatible worker with bounded pactl
calls, polling only while the page is active, draggable sliders committed
on release, explicit mic testing via parec, and separate scrollable content.
Window radius is 16 logical px, inset 8, concentric circular sidebar 8.
Sound effects preferences are saved atomically to the existing config.

Volume changes preserve the current channel ratio. The optional recording
process is explicitly stopped on navigation, close, mute or device change;
no microphone stream is started by merely opening Sound.

Sound device and alert selectors use anchored dropdowns with selected-item
checks, bounded scrollable menus and outside-click/Escape dismissal. Mute
uses optimistic UI with per-command acknowledgements, stale-snapshot
rejection and separate reader/writer workers. Pending commands poll at 16ms;
normal Sound polling stays at 100ms UI / 1s backend. Mic capture teardown on
mute is off the UI thread; closing the page still guarantees process cleanup.

Settings rendering now prepares ordered draws before encoding and batches
consecutive operations by target. Physical scissor bounds include full shadow
and AA support; analytic shaders no longer run across the entire window for
every tiny control. Select fields do not need isolated group textures. A small
high-water pool prevents hover-induced allocation churn. HKS_SETTINGS_PROFILE=1
reports CPU wall time and pass/draw/pixel counts for diagnosis.

Sound controls now send live volume/balance values during drag, at most one
update per 33ms plus the final value. Consecutive superseded slider commands
are coalesced by the worker, with optimistic display and acknowledgement.
External sink/source/server/card changes trigger refresh through pactl subscribe
with a 2s fallback. Sound toggle knobs and fills animate with a short
exponential ease-out; the mic meter polls at 16ms while explicitly active.
Sidebar shadow uses a 62px Gaussian-like falloff plus 5px offset, with a
smooth finite-support taper; peak alpha is unchanged.

Settings light redesign: integrated full-height sidebar under the root 16px
circular mask, no floating white outline or extra sidebar isolation group.
Neutral near-white content, quieter grouped rows and a compact 34x16 pill
switch with elongated thumb (original hit target preserved). Sidebar shadow
is a single narrow edge strip, alpha 0.045, 62px two-scale Gaussian falloff.
Existing UI zoom, centered bounded content and category functionality remain.

Sound polish: 20-segment microphone meter with 400ms peak hold, muted state,
40ms PCM sampling, balance reset, device-type glyphs and quiet per-channel
stereo probes. Channel probes use the selected output and do not unmute or
change volume. Existing live slider and optimistic mute paths are preserved.

Integrated sidebar boundary refinement: opaque #EFEFF0 sidebar against
#FAFAFA content, a 1 logical-pixel separator and only a 6px faint edge shadow.
Outer window geometry remains 16px.

Sound page: shared Sound Effects above an Output/Input segmented control;
selected tab shows a direct device list and only its relevant controls.
Device rows expand with actual device count and share the outer scroll view.
Alert sound remains a dropdown; microphone capture stops on switching to Output.
Sidebar uses #EDEDEE against #FAFAFA, with a final 1px separator and a 4px
low-alpha edge shadow. Outer corner radius stays 16.

Sound content uses an additional independent 1.15 zoom (nested scene
transform and inverse pointer/scroll mapping); other pages and the sidebar
are unchanged. Balance reset has a wider 56px hit rectangle. The inline
Audio Mixer lists live Pulse sink-input streams, with per-stream volume and
mute, optimistic feedback, channel-ratio preservation and the existing
33ms coalesced slider writer. The outer scroll extent follows stream count.
Playback streams can appear/disappear as apps start or stop audio; this is
not a persistent list of installed applications or a full routing editor.

Sound: compact centered alert selector and menu, single-line vertically centered row labels, 22px extra spacing before a sliding Output/Input selection. Audio mixer groups streams by application identity; groups expand to reveal individual media streams. Group volume/mute are asynchronous batched actions with optimistic feedback; icon lookup uses application metadata and falls back to a speaker. Group volume displays maximum member volume, group mute indicates all or mixed mute state. No new persistence mechanism: the audio server controls restoration between runs.

Pop-up picker refinement: compact 24px menu rows and selected-row alignment
with the closed field, clamped to the viewport. The popup uses inset hover
highlighting, checkmarks, double chevrons, and a soft analytic shadow without
an isolated texture. Search surface is pure white. Navigation shadow alpha
increased by 8% (0.02975 to 0.03213); geometry unchanged.

Light launcher material is neutral white with unchanged 0.82 alpha; its
outline is neutral gray. Plain compact-to-results expansion has one bounded
height overshoot (3.5% of travel, capped at 8 logical px and screen space),
210ms total, using the existing fixed backing canvas. Legacy resize,
calculator, mode chooser merge, collapse and spawn retain their prior motion.
Popup and navigation shadows use the same analytic control-shadow helper.

Shared list motion uses a 260ms single overshoot with 42% reserved for a
quintic settle. Both launcher expansion paths use bounded height overshoot.
Alert sound is now an inline disclosure: the lower row and subsequent page
geometry follow the animated gap, including hit tests and scroll limits.
The four options fade and sharpen using the launcher reveal curve and the
same 25-tap kernel in a clipped isolated group, only during transition.
Closing reverses the normalized phase; the lower row shadow follows opacity.

Alert disclosure correction: a single white 96px-wide selector surface
extends downward from its original header, with invariant x/y/width and
one shared outline/shadow. Option clipping and hit regions use the same
selector bounds, not the enclosing Sound Effects width. Lower rows still
shift by the animated height; the existing reversible fade/blur is retained.

Alert picker now overlays the unchanged Sound layout rather than expanding
it. Its width and top anchor remain fixed; the lower edge animates over
subsequent controls. Scroll limits and all underlying hit rectangles are
independent of disclosure phase. Overlay input takes priority, including
during closing. The shadow reuses the navigation control parameters and
fades with reveal progress. A centered single downward chevron replaces
the double chevrons.
