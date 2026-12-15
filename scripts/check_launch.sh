#!/usr/bin/env bash
# Run only against the private headless Sway instance in CI. A real terminal
# and a real user manager exercise both sides of the launch handoff.
set -euo pipefail
[[ ${GITHUB_ACTIONS:-} == true && ${WLR_BACKENDS:-} == headless ]]
[[ "$WAYLAND_DISPLAY" == "$XDG_RUNTIME_DIR"/wayland-* ]]

work=$(mktemp -d "$XDG_RUNTIME_DIR/launch.XXXXXX")
unit=hks-test-${work##*/}.service
log="$work/launcher.log"
export XDG_RUNTIME_DIR=/run/user/$(id -u)
export DBUS_SESSION_BUS_ADDRESS="unix:path=$XDG_RUNTIME_DIR/bus"

cleanup() {
    local rc=$?
    touch "$work/stop"
    systemctl --user stop "$unit" 2>/dev/null || true
    if (( rc != 0 ))
    then
        grep -E 'event=|panicked' "$log" | tail -25 || true
        tail -20 "$log" || true
        cat "$work/app.log" 2>/dev/null || true
    fi
}
trap cleanup EXIT

# Use an isolated install, never the build artifact or a system path.
mkdir -p "$work/data/applications" "$work/home/.local/bin"
binary="$work/home/.local/bin/hks-shell"
cp target/debug/hks-shell "$binary"
cat > "$work/hksprobe.pending" <<EOF
[Desktop Entry]
Type=Application
Name=hksprobe
Terminal=true
Exec=/bin/bash "$work/terminal probe" "two words" --settings 100%% %U
EOF
cat > "$work/terminal probe" <<'EOF'
set -eu
cd "$(dirname "$0")"
exec 2>app.log
[[ -t 0 && $# == 3 && $1 == 'two words' && $2 == --settings && $3 == 100% ]]
cat /proc/self/cgroup > group
touch ready
for _ in {1..300}
do
    if [[ -f stop ]]
    then
        touch survived
        exit 0
    fi
    sleep 0.1
done
exit 1
EOF

# The file is executable but cannot be loaded by the kernel. A successful
# scope handoff alone must not count as a successful application launch.
printf '#!/nonexistent/hks-interpreter\n' > "$work/broken"
chmod 700 "$work/broken"
cat > "$work/data/applications/hksbroken.desktop" <<EOF
[Desktop Entry]
Type=Application
Name=hksbroken
Exec=$work/broken
EOF

# Starting the launcher as a service lets the test stop its entire cgroup.
# A child which only called setsid() would be killed along with it.
systemd-run --user --quiet --unit="$unit" --collect --wait --pipe \
    --setenv=HOME="$work/home" --setenv=WAYLAND_DISPLAY="$WAYLAND_DISPLAY" \
    --setenv=LANG=C.UTF-8 --setenv=WGPU_BACKEND=vulkan --setenv=HKS_PROFILE=1 \
    --setenv=XDG_DATA_HOME="$work/data" --setenv=XDG_STATE_HOME="$work/state" \
    --setenv=TERMINAL=foot -- "$binary" >"$log" 2>&1 &
runner=$!
for _ in {1..250}
do
    kill -0 "$runner"
    if grep -q 'FirstPresent' "$log"
    then
        break
    fi
    sleep 0.1
done
grep -q 'FirstPresent' "$log"
# A failed exec leaves the query editable and the history untouched.
wtype -s 400 -d 30 hksbroken -s 300 -k Return
for _ in {1..100}
do
    if grep -Fq 'event=activation_failed' "$log"
    then
        break
    fi
    sleep 0.1
done
grep -F 'event=activation_failed' "$log"
if grep -q 'app:hksbroken' "$work/state/hks-shell/recent-apps" 2>/dev/null
then
    echo 'Failed launch entered recent history' >&2
    exit 1
fi
# Install after startup. Finding this entry requires the live catalogue update.
mv "$work/hksprobe.pending" "$work/data/applications/hksprobe.desktop"
# Replace the installed binary with the search surface still visible.
# The old, now-unlinked worker must still be able to create a scope.
pid=$(systemctl --user show --property=MainPID --value "$unit")
socket="$XDG_RUNTIME_DIR/hks-shell.sock"
inode=$(stat -c %i "$socket")
[[ "$binary" -ef "/proc/$pid/exe" ]]
cp target/debug/hks-shell "$binary.next"
mv -fT "$binary.next" "$binary"
sleep 1.2
[[ ! "$binary" -ef "/proc/$pid/exe" ]]
# wtype creates a fresh virtual keyboard on every invocation. Give the
# launcher time to bind it, then edit and submit with that same keyboard.
erase=()
for _ in {1..9}
do
    erase+=(-k BackSpace)
done
wtype -s 400 "${erase[@]}" -s 200 -d 30 hksprobe -s 300 -k Return
for _ in {1..150}
do
    if [[ -f "$work/ready" ]] && grep -Fxq 'app:hksprobe' "$work/state/hks-shell/recent-apps" 2>/dev/null
    then
        break
    fi
    sleep 0.1
done
if [[ ! -f "$work/ready" ]]
then
    echo 'Terminal did not start after editing the failed query' >&2
    exit 1
fi
cat "$work/group"
grep -Eq '/[^/]+\.scope$' "$work/group"
grep -Fx 'app:hksprobe' "$work/state/hks-shell/recent-apps"
# Closing the launcher should replace the service image, keep its PID
# and listener, and continue to accept hotkeys on the same socket.
for _ in {1..120}
do
    [[ "$binary" -ef "/proc/$pid/exe" ]] && break
    sleep 0.1
done
[[ "$binary" -ef "/proc/$pid/exe" ]]
[[ "$inode" == "$(stat -c %i "$socket")" ]]
"$binary"
for _ in {1..150}
do
    if [[ $(grep -c FirstPresent "$log") -ge 2 ]]
    then
        break
    fi
    sleep 0.1
done
[[ $(grep -c FirstPresent "$log") -ge 2 ]]
echo 'Replaced installed daemon in place and reopened via the original socket'
systemctl --user is-active --quiet "$unit"
systemctl --user stop "$unit"
wait "$runner" || true
touch "$work/stop"
for _ in {1..50}
do
    if [[ -f "$work/survived" ]]
    then
        echo 'Terminal application survived stopping the launcher service'
        exit 0
    fi
    sleep 0.1
done
exit 1
