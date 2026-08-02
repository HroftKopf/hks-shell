#!/usr/bin/env bash
# Launch wrapper for hks-shell on NixOS.
#
# The binary dlopen's libwayland-client / libvulkan / libxkbcommon at runtime;
# on NixOS those only resolve when LD_LIBRARY_PATH points at the right /nix/store
# paths (see shell.nix). Running the binary directly — e.g. from a niri keybind
# after a reboot — fails with `NoWaylandLib`.
#
# This wrapper caches the LD_LIBRARY_PATH that shell.nix produces so we don't pay
# the nixpkgs-eval cost on every hotkey press, and transparently rebuilds the
# cache when a store path has been garbage-collected (e.g. after a nixpkgs bump).
#
# Usage:  run.sh [--daemon]      (any args are forwarded to the binary)
set -euo pipefail

# Resolve the repo from this script's own location, so the wrapper is portable
# (install.sh, the niri spawn line, and the Mod+R bind all just call run.sh).
REPO="$(cd "$(dirname "$(readlink -f "$0")")" && pwd)"
BIN="$REPO/target/release/hks-shell"
CACHE_DIR="${XDG_CACHE_HOME:-$HOME/.cache}/hks-shell"
CACHE="$CACHE_DIR/ld_library_path"

cd "$REPO"

# (Re)generate the cached LD_LIBRARY_PATH via nix-shell when it is missing or
# stale (first entry no longer exists on disk).
regen() {
    mkdir -p "$CACHE_DIR"
    nix-shell --run 'printf %s "$LD_LIBRARY_PATH"' > "$CACHE"
}

first_path_gone() {
    local first
    first="${1%%:*}"
    [ -n "$first" ] && [ ! -d "$first" ]
}

if [ ! -s "$CACHE" ]; then
    regen
fi
LD_PATHS="$(cat "$CACHE")"
if first_path_gone "$LD_PATHS"; then
    regen
    LD_PATHS="$(cat "$CACHE")"
fi

export LD_LIBRARY_PATH="$LD_PATHS${LD_LIBRARY_PATH:+:$LD_LIBRARY_PATH}"
exec "$BIN" "$@"
