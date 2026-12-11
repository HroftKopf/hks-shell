# Installation from Git

Install Git, a recent Rust toolchain and native build dependencies. On Arch:

```bash
sudo pacman -S --needed git base-devel rust wayland libxkbcommon vulkan-icd-loader libglvnd
```

On Debian/Ubuntu:

```bash
sudo apt install git build-essential pkg-config libwayland-dev libxkbcommon-dev libvulkan1 libgl1
```

On Fedora:

```bash
sudo dnf install git gcc pkgconf-pkg-config wayland-devel libxkbcommon-devel vulkan-loader libglvnd-gl
```

For Debian/Ubuntu/Fedora install a sufficiently recent Rust toolchain (see https://rustup.rs/) if your distribution toolchain is too old. Ensure a working GPU driver is present. NixOS uses the included shell.nix and needs Git and nix-shell.

```bash
git clone https://github.com/HroftKopf/hks-shell.git
cd hks-shell
bash install.sh
```

The installer never invokes sudo, edits compositor settings or overwrites existing user configuration. Use `~/.local/bin/hks-shell` or add `~/.local/bin` to the PATH of your graphical login session.

## Niri

Replace old checkout-specific hks-shell startup and keybind entries; do not duplicate them. Use the actual absolute paths printed by the installer, particularly if XDG_DATA_HOME is customized. Example with default XDG paths (replace USER):

```kdl
include "/home/USER/.local/share/hks-shell/niri.kdl"
spawn-at-startup "/home/USER/.local/bin/hks-shell" "--daemon"
```

Inside your existing `binds` block, if Mod+R is free:

```kdl
Mod+R { spawn "/home/USER/.local/bin/hks-shell"; }
```

Review existing blur and layer rules before including the fragment. Validate your Niri configuration. Other Wayland compositors need layer-shell and viewporter support; visuals and clipboard support differ. X11 is not supported.

## Update and remove

```bash
git pull --ff-only
bash install.sh
```

Stop the old daemon (for example `pkill -TERM -u "$USER" -x hks-shell`, or `hks-shell-bin` on NixOS) and start the new version. Before uninstalling, remove the managed include/startup/bind references from your compositor config; otherwise it may refer to a missing file.

```bash
bash uninstall.sh
```

The user configuration and history are preserved. Compatibility wrapper `run.sh` delegates to the installed program.
