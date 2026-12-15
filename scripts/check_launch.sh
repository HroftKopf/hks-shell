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
        tail -80 "$log" || true
        cat "$work/app.log" 2>/dev/null || true
    fi
}
trap cleanup EXIT

mkdir -p "$work/data/applications"
cat > "$work/data/applications/hksprobe.desktop" <<EOF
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

# Starting the launcher as a service lets the test stop its entire cgroup.
# A child which only called setsid() would be killed along with it.
systemd-run --user --quiet --unit="$unit" --collect --wait --pipe \
    --setenv=HOME="$HOME" --setenv=WAYLAND_DISPLAY="$WAYLAND_DISPLAY" \
    --setenv=LANG=C.UTF-8 --setenv=WGPU_BACKEND=vulkan --setenv=HKS_PROFILE=1 \
    --setenv=XDG_DATA_HOME="$work/data" --setenv=XDG_STATE_HOME="$work/state" \
    --setenv=TERMINAL=foot -- "$PWD/target/debug/hks-shell" >"$log" 2>&1 &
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
wtype -s 400 -d 30 hksprobe -s 300 -k Return
for _ in {1..150}
do
    [[ -f "$work/ready" ]] && break
    sleep 0.1
done
cat "$work/group"
grep -Eq '/[^/]+\.scope$' "$work/group"
grep -Fx 'app:hksprobe' "$work/state/hks-shell/recent-apps"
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
