# hks-shell

A Spotlight-style launcher for [niri](https://github.com/YaLTeR/niri) / Wayland,
rendered as frosted glass (via stock niri's `background-effect` blur). Runs as a
persistent daemon and toggles on a hotkey (`Mod+R`).

<p align="center">
  <img src="docs/launcher-idle.png" width="760" alt="hks-shell launcher — frosted-glass search bar over the desktop">
</p>

## Features

- **App launcher** — fuzzy search over `.desktop` entries with per-type icons.
- **Files mode** — search files instead of apps; scope a search to a directory
  with `in:` (e.g. `in:~/.config/`).
- **Clipboard history** — recent clipboard entries (`wlr-data-control`).
- **Inline calculator** — type an expression (e.g. `2-2`) to get the result,
  `Enter` copies it.
- **Personal ranking** — frequently used results float to the top.
- **Mode selector** — the segmented control switches scope: everything, apps,
  files, or clipboard.
- **GPU-rendered glass UI** — wgpu/Vulkan, smooth open/scroll animations.

## Screenshots

**Unified results** — apps and files together, ranked by relevance and personal
usage; `↵` opens the selection:

<p align="center">
  <img src="docs/launcher-results.png" width="760" alt="hks-shell — mixed app and file results with type labels">
</p>

**Inline calculator** — type an expression and press `Enter` to copy the answer:

<p align="center">
  <img src="docs/calculator.png" width="760" alt="hks-shell — inline calculator showing 2-2 = 0">
</p>

**Scoped file search** — narrow a query to a directory with `in:` (replace the path as needed):

<p align="center">
  <img src="docs/files-scope.png" width="760" alt="hks-shell — file search scoped to ~/.config/ with in:">
</p>

## Install from Git

The installer targets Arch Linux, Debian/Ubuntu, Fedora and NixOS. Other Linux
systems can build with a recent Rust toolchain and the required native libraries.
A compatible Wayland compositor and working graphics driver are required.
Install the prerequisites listed in [INSTALL.md](INSTALL.md) first.

```bash
git clone https://github.com/HroftKopf/hks-shell.git
cd hks-shell
./install.sh
```

The installer builds with Cargo using the checked-in lockfile, installs the launcher
into `~/.local/bin`, preserves existing user configuration, and does not modify
compositor configuration. On NixOS it uses `shell.nix` and an installed runtime wrapper.

**Validation:** Release build and installation verified on Arch Linux. Graphical
launch verification remains pending due to a local NVIDIA driver/library version
mismatch. Other distribution paths, updates and removal are not yet runtime-tested.

## Run

```bash
hks-shell --daemon
```

Run `hks-shell` again to show or hide the launcher. If the command is not found,
use `~/.local/bin/hks-shell` or add that directory to your graphical session's PATH.
For startup, keybind and blur configuration in Niri, follow [INSTALL.md](INSTALL.md).
The frosted-glass effect requires a compatible Niri version (previously validated
against 26.04); other compositors may not offer equivalent effects.

## Update

```bash
git pull --ff-only
./install.sh
```

Restart the existing daemon to use the new binary (see [INSTALL.md](INSTALL.md)).

## Uninstall

Remove the launcher references from your compositor configuration first, then run:

```bash
./uninstall.sh
```

User configuration and history are retained. The installer does not remove build dependencies.

## Development

```bash
cargo build --release --locked
```

On NixOS, use `nix-shell --run 'cargo build --release --locked'` instead.
The compatibility `run.sh` wrapper runs the installed application.

## Continuous corners (preview)

The outer shape uses the approved curvature-ramp geometry (0.56 by default),
shared with the Niri 26.04+ client blur region. See [INSTALL.md](INSTALL.md)
for configuration, adjustable outline/shadow and fallback behaviour.

The collapsed and expanded launcher use the same V3 geometry, outline and
exterior shadow. Expanding preserves corner extents while smoothly
easing the curve into the growing vertical sides. Shadow softness, opacity
and offset follow the current displayed area, not the result mode.

The latest Spotlight geometry uses a true 25px circular arc radius by default,
with symmetric curvature ramps on expanded panels and fitted ramps in the
compact panel. Earlier fixed-extents V3 geometry is superseded.

Current corner geometry is fixed across all panel heights; the symmetric
Spotlight ramps are fitted once to the compact bar, with no resize morph.
