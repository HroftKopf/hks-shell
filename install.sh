#!/usr/bin/env bash
set -euo pipefail
repo=$(cd -- "$(dirname -- "${BASH_SOURCE[0]}")" && pwd)
bin="$HOME/.local/bin"
data="${XDG_DATA_HOME:-$HOME/.local/share}/hks-shell"
config="${XDG_CONFIG_HOME:-$HOME/.config}/hks-shell"
[[ $EUID != 0 ]] || { echo 'Run as your regular user, not root.' >&2; exit 1; }
id=unknown
family=
if [[ -r /etc/os-release ]]; then
    . /etc/os-release
    id=${ID:-unknown}
    family=${ID_LIKE:-}
fi
case " $id $family " in
    *' nixos '*) platform=nix ;;
    *' arch '*) platform=arch ;;
    *' debian '*|*' ubuntu '*) platform=deb ;;
    *' fedora '*|*' rhel '*) platform=rpm ;;
    *) platform=other ;;
esac
cd "$repo"
if [[ $platform == nix ]]; then
    command -v nix-shell >/dev/null || { echo 'nix-shell is required on NixOS.' >&2; exit 1; }
    nix-shell "$repo/shell.nix" --run 'cargo build --release --locked'
else
    missing=0
    for tool in cargo rustc cc pkg-config; do
        if ! command -v "$tool" >/dev/null; then
            printf 'Missing command: %s\n' "$tool" >&2
            missing=1
        fi
    done
    if command -v pkg-config >/dev/null; then
        for lib in wayland-client xkbcommon; do
            if ! pkg-config --exists "$lib"; then
                printf 'Missing development library: %s\n' "$lib" >&2
                missing=1
            fi
        done
    fi
    if (( missing )); then
        case $platform in
            arch) echo 'sudo pacman -S --needed base-devel rust wayland libxkbcommon vulkan-icd-loader libglvnd' ;;
            deb) echo 'sudo apt install build-essential pkg-config libwayland-dev libxkbcommon-dev libvulkan1 libgl1' ;;
            rpm) echo 'sudo dnf install gcc pkgconf-pkg-config wayland-devel libxkbcommon-devel vulkan-loader libglvnd-gl' ;;
            *) echo 'Install a current Rust toolchain, C compiler, pkg-config, Wayland and xkbcommon development libraries, Vulkan loader and GPU driver.' ;;
        esac
        echo 'A current Rust toolchain may be needed via https://rustup.rs/.'
        exit 1
    fi
    cargo build --release --locked
fi
mkdir -p "$bin" "$data" "$config"
# Copy to a temporary file before renaming: replacing a running executable is safe.
put() {
    local mode=$1 src=$2 dest=$3 tmp
    tmp=$(mktemp "${dest}.XXXXXX")
    if ! install -m "$mode" "$src" "$tmp" || ! mv -fT -- "$tmp" "$dest"; then
        rm -f -- "$tmp"
        return 1
    fi
}
if [[ $platform == nix ]]; then
    put 755 target/release/hks-shell "$data/hks-shell-bin"
    put 644 shell.nix "$data/shell.nix"
    put 755 scripts/hks-shell-nix "$bin/hks-shell"
else
    put 755 target/release/hks-shell "$bin/hks-shell"
fi
put 644 config/niri/hks-shell.kdl "$data/niri.kdl"
put 644 scripts/notification-bridge.py "$data/notification-bridge.py"
if ! python3 -c 'from gi.repository import Gio, GLib' >/dev/null 2>&1; then
    echo 'Optional notification runtime missing: install python-gobject (Arch), python3-gi (Debian), or python3-gobject (Fedora).'
fi
if [[ ! -e "$config/config.toml" && ! -L "$config/config.toml" ]]; then
    (set -o noclobber; cat config/default.toml > "$config/config.toml")
fi
printf 'Installed: %s/hks-shell\n' "$bin"
case ":$PATH:" in
    *":$bin:"*) ;;
    *) printf 'Add to your login environment: export PATH="$HOME/.local/bin:$PATH"\n' ;;
esac
printf 'Start: %s/hks-shell --daemon\n' "$bin"
printf 'Niri visual fragment: %s/niri.kdl\n' "$data"
echo 'Compositor configuration was not modified. See INSTALL.md.'
echo 'After an update, stop the old daemon and restart the installed binary with --daemon (GPU prewarm is enabled by default).'
