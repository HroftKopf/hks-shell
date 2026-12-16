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
- Light and dark glass themes with TOML configuration.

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

Install the [platform prerequisites](INSTALL.md#requirements). Once v0.1.0
is published, clone the release tag with Git and choose one edition.

```bash
git clone --branch v0.1.0 https://github.com/HroftKopf/hks-shell.git
cd hks-shell
bash install.sh --launcher
# Or install the complete shell
bash install.sh --full
```

For pre-release testing before the tag exists, use `--branch fix/stabilization`
instead. The release bootstrap also requires an existing tag.

**Launcher** compiles search, calculator, clipboard and launcher appearance
via TOML. **Full Shell** also compiles native settings, audio, notifications
and their system integrations. Both production builds exclude the lab windows.
Both use the same source and executable name. Reinstall with the other flag
to switch. Updates without a flag keep the selected edition. A fresh install
defaults to Full. The compositor stays in place.

The installer builds from the checked-in Cargo lockfile, installs into
`~/.local/bin`, preserves existing configuration and never edits compositor
settings or invokes sudo. See [INSTALL.md](INSTALL.md) for distribution
requirements and Niri integration.

The installer runs [diagnostics](INSTALL.md#diagnostics) after copying the
files. You can repeat the check in your Wayland session at any time.

```bash
~/.local/bin/hks-shell --doctor
```

Check any `[FAIL]` lines first. A `[WARN]` identifies a degraded feature or a
configuration issue. Diagnostics leave the running launcher and settings alone.

## Usage

```bash
~/.local/bin/hks-shell --daemon
```

Run `~/.local/bin/hks-shell` again to toggle the launcher. Bind this command
to a compositor shortcut (for example Mod+R). If the daemon is not already
running, a bare invocation starts it and opens the launcher.

In Full Shell edition, search for **Settings** (or `hks-shell settings`, `preferences`, `настройки`)
in All or Apps mode and press Enter to open the native settings window.
It can also be started with `~/.local/bin/hks-shell --settings`.
Close it using the compositor's usual close-window shortcut.

| Input | Action |
| --- | --- |
| Tab | Open the mode selector; press again to cycle search modes |
| Down / Enter (in mode selector) | Confirm the selected mode and reveal its results |
| Down (empty search bar) | Browse recent items followed by other available results |
| Up / Down (result list) | Navigate results |
| Enter (result list) | Open selected item or copy a clipboard/calculator result |
| Escape | Close the launcher from any search mode or the mode selector |
| Ctrl+Left / Ctrl+Right | Move by word. Hold Shift to extend the selection |
| Ctrl+Backspace / Ctrl+Delete | Delete the previous / next word |
| Double click / drag | Select a word / extend the text selection |
| Ctrl+A / Ctrl+C / Ctrl+X / Ctrl+V | Select all, copy, cut or paste query text |
| `in:~/.config/ niri` | Search for matching files in a directory (All or Files mode) |
| `.rs renderer` | Filter file search by extension and name (All or Files mode) |
| `2+2` | Evaluate a calculator expression in All mode |

You can also select a search mode or result with the mouse. Input is temporarily
locked during Tab-driven transitions.

### Clipboard history

Both editions listen for changes to the regular clipboard on the first
Wayland seat. They keep the latest 50 distinct plain-text entries in memory,
up to 1 MiB each. Selecting text with the mouse (primary selection) does
not add it to history. A daemon restart clears the history.

The launcher skips offers marked with the KDE password manager hint before
requesting their contents. Applications can copy sensitive text without
this hint, so unmarked secrets can still enter history. Ctrl+V explicitly
reads the current clipboard into the search field, including marked text,
up to 16 KiB. Pasting alone adds nothing to clipboard history. Typed clipboard
searches run on a separate latest-only worker; large Unicode entries use a
compact search index, and candidate matches are verified against the text.
Launching
an app or opening a file can save the search term for ranking.

### Application launching

Both editions start apps and file handlers in a new session. When available,
`systemd-run --user --scope` also puts each launch in a separate cgroup so
stopping the shell service leaves the app running. If the user manager is
unavailable or setup takes over two seconds, the launcher starts the command
directly. That fallback survives a normal daemon exit but shares its cgroup.

For `.desktop` entries with `Terminal=true`, the daemon checks `$TERMINAL`
(an executable name or path without arguments), then `xdg-terminal-exec`,
then installed emulators such as Kitty, foot and Alacritty. For example, set
`TERMINAL=kitty` in the daemon's environment to prefer Kitty.

If a program, terminal, working directory or `xdg-open` is missing, the
launcher keeps the query open and displays the reason under the result.
A failed executable handoff, such as a script with a missing interpreter,
also stays out of recent apps. After successful execution, the application,
terminal or file handler owns any later errors. The launcher never retries a
command after handing it to the scope.

The launcher watches XDG application directories for installed, changed and
removed desktop entries, including user overrides. If inotify is unavailable,
it retries with a background scan every minute. Recent apps are resolved by
desktop ID against the current catalogue. Older history entries appear only
when their command and title still match an installed application.

Recent app IDs and ranking data live under `$XDG_STATE_HOME/hks-shell`.
An unset, empty or relative state root falls back to `~/.local/state/hks-shell`.
The `usage` file associates app and file IDs with normalized search terms
of up to 32 characters. Clipboard and calculator results do not contribute
to ranking history. New writes replace `usage` and `recent-apps` with
owner-only files. An existing file gets those permissions on its next save.

File searches, metadata reads and directory suggestions run on a worker.
The first file search or browse request after a minute requests a background
refresh; the previous index remains available while its replacement is built.
The automatic scan skips hidden entries, symlinks and nested mounts
(including local and bind mounts). Explicit additional roots can be listed
in `launcher.index_roots`. The roots share limits of 100,000 files, 32,768
directories and five seconds, keeping partial results.

Use an explicit scope such as `in:~/remote report` to search a mounted
directory. A scan outside the index includes hidden entries and stays on
the selected mount. It covers up to 20,000 files, 4,096 directories and eight
levels in one second. The last scope is cached for five seconds. Both walks
check elapsed time between filesystem operations. A blocked read on the
chosen root can take longer. Descending into subdirectories requires Linux
`openat2` support.

On each open, the Wayland compositor chooses the output. The bar is centered
horizontally and its top defaults to 45% of that output’s logical height.
Use `HKS_LOG=debug` to see the chosen output, size and scale.

## Configuration

Edit `~/.config/hks-shell/config.toml` (or
`$XDG_CONFIG_HOME/hks-shell/config.toml`). The reference configuration is
[config/default.toml](config/default.toml). Existing configurations are not
overwritten on update. Both `light` and `dark` override legacy tint, opacity,
outline and shadow settings. Launcher width (540 logical px), corner radius
(27 px) and corner transition (1.0) are fixed in code. The default vertical
position is 45%. Adjust it with `launcher.position_percent`. The daemon reloads
supported settings. Compositor blur settings are managed separately in Niri.

See [INSTALL.md](INSTALL.md) for configuration details, the compositor
fragment and runtime options.

## Rendering and performance

Run `python3 -B scripts/profile_release.py` in a Wayland terminal to measure
both release editions. Each gets one opening without GPU prewarm and 100
normal open/close cycles followed by 20 seconds of idle sampling. Each run
uses a private launcher socket. See [launcher performance](docs/launcher-performance.md)
for short runs, search benchmarks and the meaning of each metric.

The launcher uses wgpu with Vulkan by default, Glyphon for text and icons,
a specialized analytic glass material, and reusable GPU composition resources.
A separate experimental scene preview exercises a more general rendering
architecture for development builds.

On an RTX 3060 at 180 Hz and scale 1.2, both editions reused the renderer
on 100 of 100 openings. See the [desktop measurements](docs/release-0.1.0.md#nvidia-desktop-measurements)
for the workload, presentation feedback and binary digests.

| Profiler checkout `0c03a052b221` | Full | Launcher-only |
| --- | ---: | ---: |
| First open after GPU prewarm | 7.40 ms | 7.39 ms |
| Reopen median / p95 | 10.30 / 13.82 ms | 12.92 / 15.09 ms |
| Idle PSS | 101.89 MiB | 100.16 MiB |
| Hidden / visible VRAM | 16 / 28 MiB | 16 / 28 MiB |

Opening times end at the first successful client present. These prewarmed
measurements exclude the earlier GPU warmup and the rest of the animation.

The following figures are a historical desktop checkpoint. The test used
Arch Linux with Niri, an RTX 3060 and Ryzen 5 5600X at 3440×1440, 180 Hz,
scale 1.2, with fixed canvas, frame callbacks and GPU prewarming enabled.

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
Frame callbacks remain opt-in. The daemon prewarms the GPU by default. The latest surface-lifecycle
fix passed a local stress test of roughly 100 rapid open/close actions.

See [scene architecture and performance notes](docs/scene-architecture.md)
for implementation details, diagnostics and known limitations.

## Update and uninstall

For a checkout installed from a release tag, explicitly select a newer
published tag before running the installer. For example, once `v0.1.1`
exists:

```bash
git fetch --tags
git switch --detach v0.1.1
bash install.sh
```

For a development-branch checkout, use `git pull --ff-only` followed by
`bash install.sh`.

The installed daemon switches to the new executable once the launcher is
hidden and any pending launch has reported its result or timed out. When
upgrading from a version without this feature, restart the daemon once.
See [update details](INSTALL.md#update).

To uninstall, remove the launcher
references from your compositor configuration, stop the daemon and run
`bash uninstall.sh`. User configuration and history are retained.

## Development

The launcher entry point in [src/app.rs](src/app.rs) owns the Wayland
connection state and shared services. In [src/app/](src/app/), `state.rs`
holds the query and selection, `launcher.rs` updates results, and `input.rs`
handles the keyboard and pointer. Surface lifetime, Wayland callbacks and
drawing are in `window.rs`, `wayland.rs` and `render.rs` respectively.

Full Shell keeps window state in [src/settings.rs](src/settings.rs).
Each category in [src/settings/](src/settings/) builds its own content.
`controls.rs` supplies shared widgets, `input.rs` routes actions, and
`scene.rs` combines the active page with the sidebar and window background.

Run the headless checks with stable Rust, rustfmt, Clippy and the
[build dependencies](INSTALL.md). The Python bridge tests require Python 3.11+
with PyGObject. The IPC tests need permission to create local Unix sockets.

```bash
cargo fmt --all -- --check
cargo clippy --locked --all-targets -- -D warnings
cargo clippy --locked --all-targets --no-default-features --features launcher-only -- -D warnings
cargo clippy --locked --all-targets --features lab -- -D warnings
cargo clippy --locked --all-targets --all-features -- -D warnings
cargo test --locked
cargo test --locked --no-default-features --features launcher-only
cargo test --locked --features lab
cargo test --locked --all-features
python3 -B -m unittest discover -s scripts -p 'test_*.py'
```

CI treats Clippy warnings as errors for both editions with and without `lab`.
The integration tests launch each binary with `--edition` and check that
unavailable windows exit with code 2 before opening Wayland. CI runs
`scripts/check_edition.py` against Cargo's dependency file to verify which
modules and assets each binary actually compiled.

Build Full Shell with `lab` to enable the developer windows. On NixOS, use
the included `nix-shell` for the Rust build.

```bash
cargo build --release --locked --features lab
./target/release/hks-shell --scene-preview
./target/release/hks-shell --glass-lab-scene
```

These windows need a Wayland session and GPU. `launcher-only` takes precedence
over `lab`, so `--all-features` still builds the standalone launcher.
See [Glass Lab](APPEARANCE.md#standalone-glass-lab) for the other modes.

## Project status

The [v0.1.0 release checklist](docs/release-0.1.0.md) tracks the stabilization
branch, repeatable measurements and remaining desktop checks. The version
in Cargo.toml identifies the development build. No release tag is implied.
See the [independent review follow-up](docs/review-2026-12-16.md) for recent
fixes, measured performance and known limitations.

## License

hks-shell is available under the [MIT License](LICENSE).
The embedded [Inter Bold](https://github.com/rsms/inter) font is distributed
under the [SIL Open Font License 1.1](assets/fonts/OFL.txt).

