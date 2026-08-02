#!/usr/bin/env bash
# hks-shell installer (NixOS, plain dotfiles).
#
# Clone the repo, run this file, and it:
#   1. builds the release binary (via nix-shell for pkg-config + runtime libs);
#   2. installs ~/.config/hks-shell/config.toml from the shipped defaults;
#   3. wires the launcher into ~/.config/niri/config.kdl — includes the visual
#      fragment, adds the hidden daemon at login, and binds Mod+R to toggle it.
#
# It only touches YOUR user files: it never runs sudo and never edits
# /etc/nixos. The frosted-glass backdrop uses stock niri's background-effect
# blur (validated on niri 26.04) — no compositor fork required.
#
# Safe to re-run: every step is idempotent and config.kdl is backed up before
# it is edited.
set -euo pipefail

# ── Resolve paths ───────────────────────────────────────────────────────────
REPO="$(cd "$(dirname "$(readlink -f "$0")")" && pwd)"
CONFIG_HOME="${XDG_CONFIG_HOME:-$HOME/.config}"
CFG_DIR="$CONFIG_HOME/hks-shell"
NIRI_DIR="$CONFIG_HOME/niri"
NIRI_CFG="$NIRI_DIR/config.kdl"
FRAGMENT="$REPO/config/niri/hks-shell.kdl"
RUN="$REPO/run.sh"
MARKER="hks-shell (managed by install.sh)"

# ── Pretty logging ──────────────────────────────────────────────────────────
c_info=$'\033[1;34m'; c_ok=$'\033[1;32m'; c_warn=$'\033[1;33m'; c_err=$'\033[1;31m'; c_off=$'\033[0m'
info() { printf '%s==>%s %s\n' "$c_info" "$c_off" "$*"; }
ok()   { printf '%s  ✓%s %s\n' "$c_ok"   "$c_off" "$*"; }
warn() { printf '%s  !%s %s\n' "$c_warn" "$c_off" "$*"; }
die()  { printf '%s==> error:%s %s\n' "$c_err" "$c_off" "$*" >&2; exit 1; }

# ── 1. Prerequisites ────────────────────────────────────────────────────────
info "Checking prerequisites"
command -v nix-shell >/dev/null 2>&1 \
  || die "nix-shell not found — this installer targets NixOS."

# Rust toolchain: on a fresh NixOS cargo/rustc may not be on PATH yet. If so,
# re-exec this script inside an ephemeral nix-shell that provides them (nothing
# is installed globally). The guard var stops it from looping.
if [ -z "${HKS_TOOLCHAIN_PROVIDED:-}" ] \
   && ! { command -v cargo && command -v rustc; } >/dev/null 2>&1; then
  info "cargo/rustc not on PATH — fetching them via nix-shell for this run"
  exec env HKS_TOOLCHAIN_PROVIDED=1 \
    nix-shell -p cargo rustc --run "exec '$(readlink -f "$0")'"
fi
command -v cargo >/dev/null 2>&1 \
  || die "cargo still not found after nix-shell — check your Nix setup."

command -v niri >/dev/null 2>&1 \
  || warn "niri not found on PATH — configs will still be written, but check the paths."
ok "prerequisites present"

# ── 2. Build the release binary ─────────────────────────────────────────────
# shell.nix supplies pkg-config + libxkbcommon (build-time) and the runtime
# libs; cargo/rustc come from your environment.
info "Building release binary (cargo build --release)"
( cd "$REPO" && nix-shell "$REPO/shell.nix" --run 'cargo build --release' )
BIN="$REPO/target/release/hks-shell"
[ -x "$BIN" ] || die "build finished but $BIN is missing."
ok "built $BIN"

# ── 3. User config ──────────────────────────────────────────────────────────
info "Installing user config"
mkdir -p "$CFG_DIR"
if [ -f "$CFG_DIR/config.toml" ]; then
  ok "config.toml already exists — left untouched"
else
  cp "$REPO/config/default.toml" "$CFG_DIR/config.toml"
  ok "wrote $CFG_DIR/config.toml (from defaults)"
fi

# ── 4. Wire into the niri config ────────────────────────────────────────────
info "Wiring the launcher into niri"
mkdir -p "$NIRI_DIR"

# The three lines install.sh owns (path-dependent, so generated here).
INCLUDE_LINE="include \"$FRAGMENT\""
SPAWN_LINE="spawn-at-startup \"$RUN\" \"--daemon\""
BIND_LINE="    Mod+R hotkey-overlay-title=\"hks-shell launcher\" { spawn \"$RUN\"; }"

print_manual_lines() {
  printf '        %s\n        %s\n        // inside your binds { } block:\n        %s\n' \
    "$INCLUDE_LINE" "$SPAWN_LINE" "${BIND_LINE#    }"
}

if [ ! -f "$NIRI_CFG" ]; then
  warn "no $NIRI_CFG yet — not authoring your whole niri config."
  warn "Add these to your niri config once it exists:"
  print_manual_lines
elif grep -qF "$RUN" "$NIRI_CFG"; then
  # The config already references our run.sh (installer re-run, or hand-wired).
  # Skip every edit rather than risk a duplicate blur / layer-rule / bind.
  ok "config.kdl already references $RUN — hks-shell looks wired; niri left untouched"
  warn "if it isn't fully set up, the lines you need are:"
  print_manual_lines
else
  # Back up once before any edit.
  BACKUP="$NIRI_CFG.bak-$(date +%Y%m%d-%H%M%S)"
  cp "$NIRI_CFG" "$BACKUP"
  ok "backed up config.kdl → $(basename "$BACKUP")"

  # 4a. Top-level include + spawn-at-startup (marker-guarded block).
  {
    printf '\n// >>> %s\n' "$MARKER"
    printf '%s\n' "$INCLUDE_LINE"
    printf '%s\n' "$SPAWN_LINE"
    printf '// <<< %s\n' "$MARKER"
  } >> "$NIRI_CFG"
  ok "appended include + spawn-at-startup"

  # 4b. Mod+R toggle bind, inserted into the existing binds { } block.
  if grep -qE '^[[:space:]]*binds[[:space:]]*\{' "$NIRI_CFG"; then
    grep -qE '^[[:space:]]*Mod\+R([[:space:]{]|$)' "$NIRI_CFG" \
      && warn "an existing Mod+R bind is present — the new one may clash; review $NIRI_CFG"
    awk -v line="$BIND_LINE" '
      !done && /^[[:space:]]*binds[[:space:]]*\{/ { print; print line; done=1; next }
      { print }
    ' "$NIRI_CFG" > "$NIRI_CFG.tmp" && mv "$NIRI_CFG.tmp" "$NIRI_CFG"
    ok "inserted Mod+R launcher bind into binds { }"
  else
    warn "no binds { } block found — add this line to yours by hand:"
    printf '        %s\n' "${BIND_LINE#    }"
  fi
fi

# ── Done ────────────────────────────────────────────────────────────────────
echo
ok "hks-shell installed."
info "Next:"
echo "    • niri hot-reloads config.kdl on save; or restart niri to start the daemon."
echo "    • Press Mod+R (Win+R) to toggle the launcher."
echo "    • Frosted-glass blur is provided by stock niri — no compositor fork needed."
