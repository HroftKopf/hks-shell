# hks-shell

A Spotlight-style launcher for [niri](https://github.com/YaLTeR/niri) / Wayland,
rendered as frosted glass. Runs as a persistent daemon and toggles on a hotkey
(`Mod+R`).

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

**Scoped file search** — narrow a query to a directory with `in:`:

<p align="center">
  <img src="docs/files-scope.png" width="760" alt="hks-shell — file search scoped to ~/.config/ with in:">
</p>

## Build & run

```bash
cargo build --release
./target/release/hks-shell --daemon   # start hidden; Mod+R toggles it
```

On NixOS, use the `run.sh` wrapper (sets `LD_LIBRARY_PATH` from `shell.nix`).
