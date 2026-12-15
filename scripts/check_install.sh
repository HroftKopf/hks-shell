#!/usr/bin/env bash
# Exercise the release installer and uninstaller without touching a real user profile.
set -euo pipefail
cd "$(dirname -- "${BASH_SOURCE[0]}")/.."
export CARGO_HOME="${CARGO_HOME:-$HOME/.cargo}" RUSTUP_HOME="${RUSTUP_HOME:-$HOME/.rustup}"
work=$(mktemp -d)
trap 'rm -rf -- "$work"' EXIT
unset WAYLAND_DISPLAY WAYLAND_SOCKET DBUS_SESSION_BUS_ADDRESS NIRI_SOCKET
export HOME="$work" XDG_RUNTIME_DIR="$work"
export XDG_DATA_HOME="$HOME/.local/share" XDG_CONFIG_HOME="$HOME/.config"
export XDG_STATE_HOME="$HOME/.local/state" XDG_CACHE_HOME="$HOME/.cache"
program="$HOME/.local/bin/hks-shell"
config="$XDG_CONFIG_HOME/hks-shell/config.toml"
history="$XDG_STATE_HOME/hks-shell/recent-apps"
data="$XDG_DATA_HOME/hks-shell"

install_test() {
    local expected=$1
    shift
    bash install.sh "$@" > "$work/output"
    test "$("$program" --edition)" = "$expected"
    test "$("$program" --internal-handoff-version --edition)" = hks-shell-ipc-v1
    test "$(cat "$data/install-profile")" = "$expected"
    grep -Fq "edition=$expected" "$work/output"
    grep -Fq '[FAIL] Wayland' "$work/output"
    test ! -e "$work/hks-shell.sock"
    test ! -e "$work/hks-shell.lock"
    if [[ "$expected" == full ]]
    then
        grep -Fq '[OK] Notification bridge' "$work/output"
        cmp scripts/notification-bridge.py "$data/notification-bridge.py"
        cmp config/niri/hks-shell.kdl "$data/niri.kdl"
    else
        if grep -Eq 'Notification bridge|NIRI_SOCKET|pactl' "$work/output"
        then
            echo 'Unexpected Full Shell probes in Launcher' >&2
            exit 1
        fi
        test ! -e "$data/notification-bridge.py"
        cmp config/niri/launcher.kdl "$data/niri.kdl"
    fi
    echo "Verified $expected installation"
}

check_state() {
    cmp "$config" "$work/config.before"
    cmp "$history" "$work/history.before"
}

# First try a fresh Launcher install in its own empty data and config roots.
(
    export XDG_DATA_HOME="$work/launcher-data" XDG_CONFIG_HOME="$work/launcher-config"
    data="$XDG_DATA_HOME/hks-shell"
    install_test launcher --launcher
    cmp config/default.toml "$XDG_CONFIG_HOME/hks-shell/config.toml"
    bash uninstall.sh
    test ! -e "$program"
)
install_test full
cmp config/default.toml "$config"
printf '\n[future-section]\nkey = "keep"\n' >> "$config"
mkdir -p "$(dirname "$history")"
echo 'app:fixture' > "$history"
cp "$config" "$work/config.before"
cp "$history" "$work/history.before"
install_test launcher --launcher
check_state
# Pin the old inode so it cannot be reused after a successful update.
exec 3< "$program"
install_test launcher
[[ ! "$program" -ef /proc/self/fd/3 ]]
exec 3<&-
check_state
install_test full --full
check_state
for pass in 1 2
do
    bash uninstall.sh
    test ! -e "$program"
    for file in hks-shell-bin notification-bridge.py niri.kdl install-profile LICENSE Inter-OFL.txt shell.nix
    do
        test ! -e "$data/$file"
    done
    check_state
    echo "Verified uninstall $pass and preservation of settings and history"
done
