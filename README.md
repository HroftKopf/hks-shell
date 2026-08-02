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

**Scoped file search** — narrow a query to a directory with `in:`:

<p align="center">
  <img src="docs/files-scope.png" width="760" alt="hks-shell — file search scoped to ~/.config/ with in:">
</p>

## Install (NixOS)

Fresh niri, nothing set up? One line — clones to `~/hks-shell`, builds, and
wires it into your niri config:

```bash
curl -fsSL https://raw.githubusercontent.com/HroftKopf/hks-shell/main/bootstrap.sh | bash
```

`git` and the Rust toolchain are pulled in via `nix-shell` on demand if they're
not installed yet — nothing lands in your global environment.

Or clone it yourself and run the installer:

```bash
git clone https://github.com/HroftKopf/hks-shell.git ~/hks-shell
cd ~/hks-shell && ./install.sh
```

It builds the release binary, installs `~/.config/hks-shell/config.toml` from
the shipped defaults, and wires the launcher into `~/.config/niri/config.kdl`
(includes the visual fragment, starts the hidden daemon at login, and binds
`Mod+R` to toggle it). It only edits your user files — never `sudo`, never
`/etc/nixos` — and is safe to re-run (idempotent; it backs up `config.kdl`
before editing). A Rust toolchain (`cargo`) must be on `PATH`; if it isn't,
run it as `nix-shell -p cargo rustc --run ./install.sh`.

The frosted-glass backdrop (blur + rounded corners + drop shadow) uses **stock
niri** features — validated against niri 26.04, no compositor fork required.
The client draws the tint/rim; niri renders the blur behind it via the
`layer-rule` in the included fragment.

## Build & run manually

```bash
nix-shell --run 'cargo build --release'
./run.sh --daemon   # start hidden; Mod+R toggles it
```

On NixOS, `run.sh` wraps the binary with the `LD_LIBRARY_PATH` from `shell.nix`
(cached) and resolves the repo from its own location.
