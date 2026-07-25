# hks-shell

A Spotlight-style launcher for [niri](https://github.com/YaLTeR/niri) / Wayland,
rendered as frosted glass. Runs as a persistent daemon and toggles on a hotkey
(`Mod+R`).

<p align="center">
  <img src="docs/launcher-search.png" width="720" alt="hks-shell launcher — search bar">
</p>

## Features

- **App launcher** — fuzzy search over `.desktop` entries with per-type icons.
- **Files mode** — Tab-switch to search files instead of apps.
- **Clipboard history** — recent clipboard entries (`wlr-data-control`).
- **Slash commands** — `/all` (everything in scope), `/r` (recently used),
  `/c` (calculator, e.g. `/c 2*(3+4)`).
- **GPU-rendered glass UI** — wgpu/Vulkan, segmented mode selector, smooth
  open/scroll animations.

## Screenshots

**App search** — results with icons, `Enter` to open:

<p align="center">
  <img src="docs/launcher-apps.png" width="720" alt="hks-shell — app search results">
</p>

**Command palette** — type `/` to see available commands:

<p align="center">
  <img src="docs/launcher-commands.png" width="720" alt="hks-shell — slash command palette">
</p>

## Build & run

```bash
cargo build --release
./target/release/hks-shell --daemon   # start hidden; Mod+R toggles it
```

On NixOS, use the `run.sh` wrapper (sets `LD_LIBRARY_PATH` from `shell.nix`).
