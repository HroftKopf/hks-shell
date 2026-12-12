# hks-shell

A native, GPU-rendered Spotlight-style launcher for Linux and Wayland, written in Rust.
Designed around [Niri](https://github.com/YaLTeR/niri), with a translucent glass
interface, continuous-corner geometry, and a resident daemon for quick access.

<p align="center">
  <img src="docs/launcher-idle.webp" width="760" alt="hks-shell launcher over a Wayland desktop">
</p>

## Features

- Fuzzy application search over freedesktop desktop entries.
- Local file-name search with directory and extension filters; background index
  capped at 100,000 files.
- Unified search across apps, files and clipboard history, with local personal
  ranking and recent items.
- Clipboard history and an inline calculator; copy a result with Enter.
- Four searchable scopes: All, Apps, Files and Clipboard, with an animated
  mode selector accessible from the search bar.
- GPU-rendered glass, contour-matched blur on compatible Niri, continuous
  corners, independent outline and shadow, animated mode-to-list transitions
  and fading/blurred result reveals.
- Native Wayland fractional-scale support, retained glyph preparation, bounded
  icon bitmap caches and optional persistent GPU resources.
- TOML configuration; no graphical settings editor yet.

## Screenshots

The search bar above shows the compact launcher. The screenshots below show
its animated mode selector, search results and inline calculator.

### Mode selector

<p align="center">
  <img src="docs/mode-selector.webp" width="760" alt="Compact search bar with Apps, Files and Clipboard mode buttons">
</p>

### Search and browsing

Search across applications, local files and clipboard history in All mode, or
switch to a dedicated Apps, Files or Clipboard mode. Browse available or recent
items in the active scope. The screenshot below shows the Apps mode as an example.

<p align="center">
  <img src="docs/launcher-results.webp" width="760" alt="Application list in Apps mode, with recent apps and a highlighted result">
</p>

### Inline calculator

<p align="center">
  <img src="docs/calculator.webp" width="760" alt="Inline calculator with expression, result and copy action">
</p>

## Installation

Linux with a Wayland compositor supporting layer-shell and viewporter, a recent
Rust toolchain and a working Vulkan driver is required. Niri 26.04 was used
for graphical development. Other compositors may have different blur, scaling
and clipboard support. X11 is not supported.

Install the platform-specific prerequisites in [INSTALL.md](INSTALL.md), then:

```bash
git clone https://github.com/HroftKopf/hks-shell.git
cd hks-shell
bash install.sh
```

The installer builds from the checked-in Cargo lockfile, installs into
`~/.local/bin`, preserves existing configuration and never edits compositor
settings or invokes sudo. Arch Linux, Debian/Ubuntu, Fedora and NixOS installation
paths are provided; only Arch has been exercised in the reported development
environment. See [INSTALL.md](INSTALL.md) for Niri integration and limitations.

## Usage

```bash
~/.local/bin/hks-shell --daemon
```

Run `~/.local/bin/hks-shell` again to toggle the launcher. Bind this command
to a compositor shortcut (for example Mod+R). If the daemon is not already
running, a bare invocation starts it and opens the launcher.

| Input | Action |
| --- | --- |
| Up / Down | Navigate results |
| Enter | Open selected item or copy a clipboard/calculator result |
| Escape | Close launcher |
| Tab / Shift+Tab | Open the mode selector / cycle search modes |
| Down (in mode selector) | Confirm the selected mode and reveal its results |
| `in:~/.config/` | Restrict file search to a directory |
| `/all` | Browse available items in the active scope |
| `/recent` | Browse recent items |
| `2+2` | Evaluate a calculator expression in All mode |

## Configuration

Edit `~/.config/hks-shell/config.toml` (or
`$XDG_CONFIG_HOME/hks-shell/config.toml`). The reference configuration is
[config/default.toml](config/default.toml). Existing configurations are not
overwritten on update. Supported appearance settings are reloaded by the daemon;
compositor blur settings are managed separately in Niri.

See [INSTALL.md](INSTALL.md) for the current contour settings, compositor
fragment and experimental runtime options.

## Rendering and performance

The launcher uses wgpu with Vulkan by default, Glyphon for text and icons,
a specialized analytic glass material, and reusable GPU composition resources.
A separate experimental scene preview exercises a more general rendering
architecture; it is not a finished settings window.

Stage 5 is a measured development checkpoint. On Arch Linux / Niri, RTX 3060,
Ryzen 5 5600X, 3440×1440 at 180 Hz, scale 1.2, with fixed canvas, frame callbacks
and GPU prewarming enabled:

| Metric | Observed value |
| --- | ---: |
| Mean frame submission interval (1,038 samples) | 5.525 ms |
| Mean Wayland callback interval (1,027 samples) | 5.658 ms |
| Maximum visual-state update | 0.002 ms |
| Hidden process RAM (PSS) | 124.56 MiB |
| Hidden GPU process memory | 16 MiB |

These are local workload measurements, not guaranteed FPS or memory limits.
The longest recorded submission interval was 32.482 ms; physical presentation
timing and compatibility across compositors have not been independently verified.
Fixed canvas is enabled by default when client-defined blur is supported.
Frame callbacks and GPU prewarming remain opt-in. The latest surface-lifecycle
fix passed a local stress test of roughly 100 rapid open/close actions; the
full automated test suite and cross-compositor validation remain outstanding.

See [scene architecture and performance notes](docs/scene-architecture.md)
for implementation details, diagnostics and known limitations.

## Update and uninstall

```bash
git pull --ff-only
bash install.sh
```

Restart the old daemon after updating. To uninstall, remove the launcher
references from your compositor configuration, stop the daemon and run
`bash uninstall.sh`. User configuration and history are retained.

## Development

```bash
cargo test --locked
cargo build --release --locked
```

On NixOS, run these commands inside the included `nix-shell`.

```bash
./target/release/hks-shell --scene-preview
```

The scene preview is experimental. It requires a working Wayland session and GPU.

## Project status

The launcher and rendering/performance foundation are the current focus.
The Stage 5 checkpoint is complete for the tested development workload.
Cross-compositor testing, controlled memory comparisons and full test-suite
verification remain follow-up work. Settings UI development is deferred.

