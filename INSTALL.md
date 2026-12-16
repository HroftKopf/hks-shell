# Installation and configuration

## Requirements

Development and CI use the Rust toolchain pinned in `rust-toolchain.toml`.
With rustup, Cargo selects it automatically; system-packaged toolchains must
satisfy the version declared in `Cargo.toml`.

- Linux and Wayland with layer-shell and viewporter protocols.
- Rust 1.97 or newer compatible with the locked dependencies, C compiler,
  pkg-config, Wayland and xkbcommon development libraries.
- Vulkan loader and a working GPU driver. Install the appropriate driver for
  your hardware separately.
- `xdg-open` (usually provided by xdg-utils) for opening files with their
  default application.
- A terminal emulator for applications marked `Terminal=true`. The user
  systemd manager and `systemd-run` are optional. See
  [application launching](README.md#application-launching).
- Clipboard history needs Wayland `ext-data-control-v1` or
  `wlr-data-control-v1`. Without either protocol, the launcher continues
  with history disabled. No external clipboard utilities are required.

On Arch Linux:

```bash
sudo pacman -S --needed git base-devel rust wayland libxkbcommon vulkan-icd-loader libglvnd xdg-utils
```

On Debian/Ubuntu:

```bash
sudo apt install git build-essential pkg-config libwayland-dev libxkbcommon-dev libvulkan1 libgl1 xdg-utils
```

On Fedora:

```bash
sudo dnf install git gcc pkgconf-pkg-config wayland-devel libxkbcommon-devel vulkan-loader libglvnd-gl xdg-utils
```

For Debian/Ubuntu/Fedora, install a recent Rust toolchain if needed via
[rustup](https://rustup.rs/). On NixOS, the installer uses the included
`shell.nix`; Git and nix-shell are required, with xdg-open and a working
graphics driver available in the graphical session.

These are supported installation paths, not a claim of runtime validation
on every distribution. The reported development environment is Arch Linux.

## Install

Once v0.1.0 is published, use Git to check out the release tag and choose
one install command. Keep the checkout for updates and removal.

```bash
git clone --branch v0.1.0 https://github.com/HroftKopf/hks-shell.git
cd hks-shell
bash install.sh --launcher
# Or install Full Shell
bash install.sh --full
```

Before the tag exists, testers can substitute `--branch fix/stabilization`.

| Component | Launcher | Full Shell |
| --- | --- | --- |
| App/file search, calculator, clipboard, launcher animations | Yes | Yes |
| Launcher configuration via TOML | Yes | Yes |
| Native settings / notification center | No | Yes |
| Notification D-Bus service and banners | No | Yes |
| Display, wallpaper and sound integrations | No | Yes |
| Installs or replaces Niri | No | No |

The installer uses `--no-default-features --features launcher-only` to skip
Full dependencies such as the JSON audio decoder. Cargo builds Full by default.
The `launcher-only` Cargo feature excludes the settings window, settings search
provider, audio, notifications, display and wallpaper integrations, and their
dedicated rendering code and assets. Launcher still reads the shared config.
It skips the `sound` and `notifications` tables. Full Shell needs Python 3 and
PyGObject for its notification service.

Both installer profiles exclude developer windows. To use one, build from
the repository root with `cargo build --release --locked --features lab`.
The `launcher-only` feature takes precedence if both features are enabled.

Use `hks-shell --edition` to identify the installed executable without
starting a Wayland session. Both editions share the same config and history.
Without flags, the installer preserves the selected edition using
`$XDG_DATA_HOME/hks-shell/install-profile` (defaults to full on first install
or migration from the old installer). The launcher fragment has only scoped
layer rules, no global blur block. The full fragment retains its existing rules.
An edition change takes effect at the [next daemon restart](#update). User
compositor rules, system settings and includes are not reverted automatically.

Run as your regular user. The installer does not invoke sudo or change
compositor configuration. It installs the executable or NixOS wrapper to
`~/.local/bin/hks-shell`, the Niri fragment to
`$XDG_DATA_HOME/hks-shell/niri.kdl` (default: `~/.local/share`), and copies
the default configuration only if no user configuration exists.

The launcher uses a local socket in `$XDG_RUNTIME_DIR`. Start it in a Wayland
session with a private runtime directory owned by your user (mode 0700).
A missing, shared or symlinked directory causes a startup error. The launcher
never places its socket in a shared temporary directory.

## Diagnostics

The installer runs the installed program with `--doctor` after a successful
build and file replacement. A missing graphical session is expected over SSH
or before login. The installation still completes. Repeat the check in a
terminal inside the desktop session where you run the launcher.

```bash
~/.local/bin/hks-shell --edition
~/.local/bin/hks-shell --doctor
echo "$?"
```

The report starts with the compiled edition and ends with failure and warning
counts. `[OK]` means a check passed. `[WARN]` points to a fallback, configuration
issue or optional integration. Any `[FAIL]` gives the diagnostic command exit
code 1. Otherwise it returns 0, even with warnings. The installer keeps its
own exit status so scripts can install before a compositor is running.

| Check | What to do if it fails or warns |
| --- | --- |
| Runtime and IPC | Use a private `XDG_RUNTIME_DIR` owned by your user (0700). Inspect any non-socket file at `hks-shell.sock` before starting the daemon. |
| Wayland | Check `WAYLAND_DISPLAY` in the desktop session. The compositor must advertise `wl_compositor`, `zwlr_layer_shell_v1` and `wp_viewporter`. Blur, fractional scale and clipboard history depend on optional protocols. |
| GPU | Check the Vulkan driver and any `WGPU_BACKEND` override. A CPU adapter means software rendering. Adapter selection alone does not test presentation or performance. |
| Config | Check the reported line and types against [default.toml](config/default.toml). Diagnostics skip files over 1 MiB and leave all values intact. |
| File and terminal launch | Install xdg-utils and a terminal emulator. Set `TERMINAL` to a single executable name or path. The probe never opens the terminal. |
| User scopes | Check `systemctl --user` and `systemd-run --help`. Older versions without `--expand-environment` may require direct launch for literal dollar arguments. |
| Full Shell notifications | Check the session bus, Python 3.11+, SQLite, PyGObject (Gio and GLib) and the installed bridge. Install libnotify for the test button. |
| Full Shell audio | Run `pactl -f json info` against PulseAudio or PipeWire-Pulse. Check `timeout`, `pacat` and `parec` for controls, playback and recording. |
| Full Shell displays and appearance | Check `NIRI_SOCKET` and `niri msg --json outputs` inside Niri. Check `swaybg`, Zenity or KDialog, and the GLib desktop schema for wallpaper and theme integration. |

Diagnostics query the session without opening a window, acquiring the launcher
socket, starting the notification bridge or changing settings. External probes
have individual timeouts. For a failed application launch, check the message
below the result. The daemon also logs `event=activation_failed` without the
search term or application arguments.

## Niri integration

Niri 26.04+ with `ext-background-effect-v1` is the reference for client-defined
blur. Replace older checkout-specific startup and keybind entries (including
old `run.sh` paths) instead of duplicating them. Use the actual absolute paths
printed by the installer. This makes the installed executable the default
launcher for your compositor shortcut, independently of the source checkout.

Example for default XDG paths (replace USER):

```kdl
include "/home/USER/.local/share/hks-shell/niri.kdl"
spawn-at-startup "/home/USER/.local/bin/hks-shell" "--daemon"
```

Inside your existing `binds` block:

```kdl
Mod+R { spawn "/home/USER/.local/bin/hks-shell"; }
```

Review the included fragment before adding it. In Full Shell edition, its global
`blur` block affects other windows. If your configuration already defines
global blur, merge the relevant settings rather than defining it twice.
Remove conflicting forced blur/shadow rules for the
`hks-shell-continuous` namespace: the client supplies the contour and draws
its own exterior shadow. The legacy `hks-shell` namespace uses compositor
rounding and shadow as a fallback.

Validate your configuration before restarting or reloading Niri. Other
Wayland compositors may not offer equivalent blur or clipboard behavior.

## Appearance configuration

The current defaults are maintained in [config/default.toml](config/default.toml).
Edit your own file at `$XDG_CONFIG_HOME/hks-shell/config.toml` (default:
`~/.config/hks-shell/config.toml`).

Choose `light` (the default) or `dark` for the built-in theme.

```toml
theme = "light"
```

The legacy theme name `macos-style` is accepted as an alias for `light`.
The settings content pane is opaque regardless of the launcher material; the sidebar uses 90% opacity and requests native backdrop blur when supported.
The theme overrides legacy tint, opacity, edge-alpha, highlight, outline and
shadow values. Launcher width (540 logical px), outer corner radius (27 px)
and corner transition (1.0) remain fixed. Settings can override the default
45% vertical position via `launcher.position_percent` and make the material
opaque via `glass.reduce_transparency`. Legacy geometry and material keys
remain accepted for compatibility. See the reference TOML for other options.

The outer glass uses continuous curvature and an independent outline and
exterior shadow. Shadow softness is Gaussian sigma in logical pixels; the
signed-distance shadow is an approximation, not a full convolution.
Compositor blur and input regions still use integer surface coordinates.
Native fractional scaling is supported; supersampling is not implemented.
Existing configs retain their own values; changing a default in the
repository does not overwrite your settings.

An invalid value resets only its section to defaults in memory. An unknown
key produces a warning and stays in the file when you edit other settings.
If the TOML syntax is broken, the loader tries to recover independent
sections. Fix syntax errors manually before saving changes in Settings.
Loading the file never rewrites it.

## Additional file index roots

The default automatic index scans the home directory without crossing nested
mounts. To include a separate local filesystem, add its absolute path to the
existing `[launcher]` table in your configuration, for example:

```toml
[launcher]
index_roots = ["/mnt/data"]
```

Do not create a second `[launcher]` table if one already exists. The roots
share the file, directory and time budgets; nested mount boundaries are still
respected. Keep the list small (at most eight extra roots). Only include
filesystems you trust and expect to be available: blocked filesystem reads may
outlast the scan budget. Restart the daemon for an immediate full rebuild;
otherwise the next on-demand index refresh reads the configured roots.
An explicit `in:/mnt/data report` scope is available without adding a root.

## Runtime options

Set these variables in the daemon environment before it starts. A later
toggle command cannot change the running daemon's environment.

| Variable | Behavior |
| --- | --- |
| `HKS_LOG` | Log level, default `warn`. Use `info` or `debug` for more detail. |
| `WGPU_BACKEND` | Vulkan by default. Set to `all` to allow other compiled backends. |
| `HKS_LOW_MEMORY=0` | Restore upstream WGPU memory allocation hint; MemoryUsage is otherwise the default |
| `HKS_FIXED_CANVAS=0` | Disable the fixed backing surface; enabled by default when client blur is supported |
| `HKS_FRAME_CALLBACKS=1` | Experimental Wayland frame-callback pacing |
| `HKS_PERSIST_GPU=0` | Disable default renderer retention after hiding (also disables prewarm) |
| `HKS_GPU_PREWARM=0` | Disable default startup GPU prewarm; retain the renderer after first use unless persistence is disabled |
| `HKS_PROFILE=1` | CPU wall-clock profiling and client frame intervals |
| `HKS_GPU_PROFILE=1` | GPU timestamps where supported |
| `HKS_MEMORY_PROFILE=1` | Memory/cache/index diagnostic counters |

`HKS_LOW_MEMORY`, `HKS_FIXED_CANVAS`, `HKS_PERSIST_GPU` and `HKS_GPU_PREWARM`
recognize the value `0`. Unset the profiling flags to disable them. Setting
`HKS_PROFILE`, `HKS_GPU_PROFILE` or `HKS_MEMORY_PROFILE` enables the corresponding
profiler even with a value of `0`.

Example of the measured Stage 5 development configuration:

```bash
HKS_FRAME_CALLBACKS=1 HKS_GPU_PREWARM=1 \
  ~/.local/bin/hks-shell --daemon
```

GPU prewarming and renderer retention are enabled by default. Frame callbacks remain opt-in.
The [desktop profiler](docs/launcher-performance.md) builds a separate test instance
and sets the diagnostic flags automatically. See
[scene architecture](docs/scene-architecture.md) for measurement limitations.

## Update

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

On the first upgrade from a version without automatic updates, restart the
old daemon once. If you use compositor autostart, signing out and back in
is sufficient. The installer does not start a daemon.

On later updates, the installed daemon waits until the launcher is hidden
and any pending launch has reported its result or timed out. This lets it
save successful launches even if you press Escape during startup. It checks
the new executable and restarts in place, keeping its PID and hotkey socket.
Open search input is left alone. Saved settings and history
remain on disk. In-memory state such as clipboard history resets on restart.
If the replacement fails the compatibility check, the old daemon keeps
running and logs a warning.

This applies to both installed editions. Development builds and scripted
profiling sessions do not switch binaries automatically. The compatibility
`run.sh` wrapper delegates to the installed program.

## Uninstall

Remove the include, startup and keybind references from your compositor
configuration before removing the files. Stop the running daemon separately.

```bash
bash uninstall.sh
```

User configuration and history are preserved. Build dependencies and the
source checkout are not removed.

## Development

```bash
cargo test --locked
cargo build --release --locked
```

Run `bash scripts/check_install.sh` as a regular user to test both release
editions in a temporary home. It verifies the default installation, edition
changes, an update without flags and two uninstall passes. It compares the
user configuration and recent apps after each change. The missing Wayland
session in this test is intentional.

On NixOS use the included nix-shell environment. Full Shell provides
`--settings` and the Settings search result. For `--scene-preview` or
`--glass-lab`, follow the [developer build instructions](README.md#development).

For rendering history and the current performance checkpoint see
[docs/scene-architecture.md](docs/scene-architecture.md). Earlier contour
experiments are recorded in the Git history, including
[the previous installation notes](https://github.com/HroftKopf/hks-shell/blob/5886dda2ac88017a5d81bd6e20bd256cf0555fdd/INSTALL.md).

### Sound settings (optional runtime tools)

Install `libpulse` on Arch (`sudo pacman -S --needed libpulse`) or
`pulseaudio-utils` on Debian/Ubuntu, plus a running PulseAudio or
PipeWire-Pulse server. The mixer uses a JSON-capable `pactl` (16 or newer).
It opens the audio connection on the first visit to Sound and listens to
`pactl subscribe`. If the subscription or a snapshot fails, the worker retries
after five seconds. Microphone testing is opt-in. Alert preferences apply to
hks-shell alone.
