#!/usr/bin/env bash
set -euo pipefail
repo=$(cd -- "$(dirname -- "${BASH_SOURCE[0]}")" && pwd)
bin="$HOME/.local/bin"
data="${XDG_DATA_HOME:-$HOME/.local/share}/hks-shell"
config="${XDG_CONFIG_HOME:-$HOME/.config}/hks-shell"
usage() {
    printf '%s\n' 'Usage: bash install.sh [--launcher | --full]' \
        '  --launcher  Standalone launcher; no notification service or system settings UI.' \
        '  --full      Launcher and all currently available shell components.' \
        '  No flag     Keep the installed edition, or use full for a new installation.'
}
if (( $# > 1 )); then usage >&2; exit 2; fi
case "${1:-}" in
    --help|-h) usage; exit 0 ;;
    --launcher) profile=launcher ;;
    --full) profile=full ;;
    '')
        profile=full
        if [[ -f "$data/install-profile" ]]; then
            read -r profile < "$data/install-profile"
            case "$profile" in launcher|full) ;; *) echo 'Invalid installed edition; choose --launcher or --full.' >&2; exit 2 ;; esac
        fi
        ;;
    *) usage >&2; exit 2 ;;
esac
[[ $EUID != 0 ]] || { echo 'Run as your regular user, not root.' >&2; exit 1; }
build_args=(--release --locked)
build_cmd='cargo build --release --locked'
if [[ $profile == launcher ]]; then
    build_args+=(--no-default-features --features launcher-only)
    build_cmd+=' --no-default-features --features launcher-only'
fi
printf 'Installing hks-shell edition: %s\n' "$profile"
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
    nix-shell "$repo/shell.nix" --run "bash scripts/check_rust_version.sh && $build_cmd && test \"\$(target/release/hks-shell --edition)\" = $profile"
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
    bash scripts/check_rust_version.sh
    cargo build "${build_args[@]}"
    [[ $(target/release/hks-shell --edition) == "$profile" ]] || {
        echo 'Built executable did not pass the edition check.' >&2
        exit 1
    }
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
    put 644 shell.nix "$data/shell.nix"
    put 755 scripts/hks-shell-nix "$bin/hks-shell"
    executable="$data/hks-shell-bin"
else
    executable="$bin/hks-shell"
fi
put 644 LICENSE "$data/LICENSE"
put 644 assets/fonts/OFL.txt "$data/Inter-OFL.txt"
if [[ $profile == launcher ]]; then
    put 644 config/niri/launcher.kdl "$data/niri.kdl"
    # Remove only the previously installed helper, not user state/history.
    rm -f -- "$data/notification-bridge.py"
else
    put 644 config/niri/hks-shell.kdl "$data/niri.kdl"
    put 644 scripts/notification-bridge.py "$data/notification-bridge.py"
fi
profile_tmp=$(mktemp "$data/install-profile.XXXXXX")
printf '%s\n' "$profile" > "$profile_tmp"
chmod 644 "$profile_tmp"
mv -fT -- "$profile_tmp" "$data/install-profile"
if [[ ! -e "$config/config.toml" && ! -L "$config/config.toml" ]]; then
    (set -o noclobber; cat config/default.toml > "$config/config.toml")
fi
# Publish the executable last. Its inode is the running daemon's update signal.
put 755 target/release/hks-shell "$executable"
printf 'Installed: %s/hks-shell (%s edition)\n' "$bin" "$profile"
case ":$PATH:" in
    *":$bin:"*) ;;
    *) printf 'Add to your login environment: export PATH="$HOME/.local/bin:$PATH"\n' ;;
esac
# Installation can run over SSH or before the compositor is started.
# Keep the verified binary and show how to retry the read-only checks.
if ! "$bin/hks-shell" --doctor
then
    printf 'Installed successfully. Check the failures above and rerun %s/hks-shell --doctor in your Wayland session.\n' "$bin" >&2
fi
printf 'Start: %s/hks-shell --daemon\n' "$bin"
printf 'Niri visual fragment: %s/niri.kdl\n' "$data"
echo 'Compositor configuration was not modified. See INSTALL.md.'
echo 'Switch editions by rerunning install.sh --launcher or --full.'
echo 'Installed daemons with update support restart in place once the launcher is hidden.'
echo 'If upgrading a legacy daemon, restart it manually once. See INSTALL.md.'
