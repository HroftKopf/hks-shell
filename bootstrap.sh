#!/usr/bin/env bash
# hks-shell one-shot bootstrap.
#
# Fresh niri / NixOS, nothing installed? Run:
#
#   curl -fsSL https://raw.githubusercontent.com/HroftKopf/hks-shell/main/bootstrap.sh | bash
#
# It clones (or updates) the repo to ~/hks-shell and runs ./install.sh, which
# builds the release binary and wires the launcher into your niri config.
# If git isn't installed yet it is pulled in via nix-shell just for the clone
# (nothing is installed globally); the Rust toolchain is handled the same way
# by install.sh.
#
# Override the defaults with env vars:
#   HKS_REPO_URL=...  HKS_DEST=/path/to/checkout
set -euo pipefail

REPO_URL="${HKS_REPO_URL:-https://github.com/HroftKopf/hks-shell.git}"
DEST="${HKS_DEST:-$HOME/hks-shell}"

# Clone if absent, fast-forward if already there. Built once with the paths
# already expanded so it can run either directly or inside `nix-shell -p git`.
GIT_CMD="if [ -e \"$DEST/.git\" ]; then echo '==> updating $DEST'; git -C \"$DEST\" pull --ff-only; else echo '==> cloning into $DEST'; git clone \"$REPO_URL\" \"$DEST\"; fi"

if command -v git >/dev/null 2>&1; then
  bash -c "$GIT_CMD"
elif command -v nix-shell >/dev/null 2>&1; then
  echo "==> git not found — fetching it via nix-shell for the clone"
  nix-shell -p git --run "$GIT_CMD"
else
  echo "error: need git (or nix-shell to fetch it) to download hks-shell" >&2
  exit 1
fi

exec "$DEST/install.sh"
