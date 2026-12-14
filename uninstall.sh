#!/usr/bin/env bash
set -euo pipefail
[[ $EUID != 0 ]] || { echo 'Run as your regular user.' >&2; exit 1; }
data="${XDG_DATA_HOME:-$HOME/.local/share}/hks-shell"
cache="${XDG_CACHE_HOME:-$HOME/.cache}/hks-shell"
rm -f -- "$data/LICENSE" "$data/Inter-OFL.txt"
rm -f -- "$HOME/.local/bin/hks-shell" "$data/hks-shell-bin" "$data/shell.nix" "$data/niri.kdl" "$data/install-profile" "$data/notification-bridge.py" "$cache/nix-library-path"
echo 'Removed installed program files; user settings and history are retained.'
echo 'Remove hks-shell startup, keybind and include lines from your compositor config manually.'
echo 'Stop any running daemon separately.'
