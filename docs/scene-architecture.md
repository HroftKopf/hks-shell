# Scene architecture

This document describes the current implementation rather than recording each
historical experiment. The [full migration history](https://github.com/HroftKopf/hks-shell/blob/8285143224cef0aaa6cb3fe878f13b417a8577c4/docs/scene-architecture.md)
preserves the original incremental notes and measured checkpoints.

## Ownership and rendering paths

| Boundary | Source | Responsibility |
| --- | --- | --- |
| Launcher coordinator | `src/app.rs`, `src/app/` | Wayland state, shared services, surface lifetime and input |
| Search state | `src/app/state.rs`, `src/search/` | Query, selection, providers and ranking |
| Presentation | `src/animation.rs`, `src/renderer/scene.rs` | Sampled animation and immutable paint data |
| Launcher renderer | `src/renderer/mod.rs` | Analytic glass, result geometry and Glyphon draw batches |
| Scene composition | `src/renderer/{hierarchy,groups,panels,composition}.rs` | Ordered panel, text, icon and isolated-group rendering |
| Full Shell windows | `src/window.rs`, `src/settings/` | Separate Wayland windows and settings scene |
| Notifications | `scripts/notification-bridge.py`, `src/notifications.rs` | D-Bus lifecycle and Rust-rendered banners |

The launcher retains its specialized renderer. Full Shell settings use a separate
positioned scene path; the lab is not a replacement for the production launcher.
The model is updated independently of presentation values. Geometry is specified
in logical coordinates and rasterized using the compositor's preferred scale.

## Surface and GPU lifetime

- The hidden daemon owns the icon cache. A file worker owns the home index
  and retains only the newest queued query. The UI rejects stale replies
  after typing or closing. An inotify worker publishes XDG catalogue changes.
- The compositor selects the layer output and centers it horizontally.
  On multiple outputs, the first unbuffered configure measures the height.
  Surface enter and leave events identify which output can update placement.
- Startup prewarm creates an unmapped probe surface. Opening attaches a surface
  to a retained renderer when compatible; closing detaches it.
- A failed initialization closes the launcher surface instead of panicking on
  adapter/device errors. Standalone windows report initialization errors and exit.
- Client-defined backdrop regions are used when the compositor supports them.
  The fixed canvas avoids unnecessary backing-buffer resizing during animation.
- Frame gating coalesces updates; frame callbacks are optional. Keep resource
  lifetime and frame scheduling changes separate from visual tuning.

See [performance diagnostics](launcher-performance.md) for profiling commands,
metrics and reproducible workloads.

## Configuration and verification

- [Installation](../INSTALL.md): build prerequisites, editions, Niri integration.
- [Appearance](../APPEARANCE.md): themes, material settings and glass labs.
- [Settings](../SETTINGS.md), [Notifications](../NOTIFICATIONS.md): feature behavior.
- CI checks formatting, Clippy, production/lab feature combinations, shaders and
  headless Wayland lifecycle. A real compositor is still needed for visual review.

Set `HKS_LOG=debug` for launcher surface/scale diagnostics. The profiler's
existing machine-readable markers remain unchanged.

## Known boundaries

The launcher renderer and standalone window host still contain large methods.
Clipboard history subscribes to one seat at a time. It relies on applications
to mark confidential offers. The Full Shell bridge uses GIO file and app
monitors, a Niri event stream and one-shot deadlines. Sound snapshots use
JSON and refresh on subscription events or mixer commands.
Do not infer physical presentation latency or cross-compositor visual fidelity
from the headless checks alone.
