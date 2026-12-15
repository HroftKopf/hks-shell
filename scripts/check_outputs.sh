#!/usr/bin/env bash
# Run only against the private headless Sway instance in CI.
set -euo pipefail
[[ ${GITHUB_ACTIONS:-} == true && ${WLR_BACKENDS:-} == headless ]]
[[ "$WAYLAND_DISPLAY" == "$XDG_RUNTIME_DIR"/wayland-* ]]
export SWAYSOCK
SWAYSOCK=$(find "$XDG_RUNTIME_DIR" -type s -name 'sway-ipc.*.sock' -print -quit)
[[ -S "$SWAYSOCK" ]]
work=$(mktemp -d "$XDG_RUNTIME_DIR/outputs.XXXXXX")
log="$work/launcher.log"
mkdir -p "$work/home"
swaymsg create_output
swaymsg output HEADLESS-1 mode 1280x720 position 0 0 scale 1
swaymsg output HEADLESS-2 mode 1920x1080 position 1280 0 scale 1.2
swaymsg focus output HEADLESS-1

launcher_env=(HOME="$work/home" XDG_RUNTIME_DIR="$work" XDG_DATA_HOME="$work/data"
    XDG_CONFIG_HOME="$work/config" XDG_STATE_HOME="$work/state" HKS_LOG=debug HKS_PROFILE=1)
env "${launcher_env[@]}" target/debug/hks-shell >"$log" 2>&1 &
pid=$!
cleanup() {
    local rc=$?
    kill "$pid" 2>/dev/null || true
    wait "$pid" || true
    if (( rc != 0 ))
    then
        swaymsg -t get_outputs
        tail -100 "$log"
    fi
}
trap cleanup EXIT

check_output() {
    local number=$1 geometry=$2 click=$3 word=$4
    for _ in {1..200}
    do
        kill -0 "$pid"
        if grep -Fq "event=launcher_output $geometry" "$log" && [[ $(grep -c FirstPresent "$log") -ge $number ]]
        then
            break
        fi
        sleep 0.1
    done
    grep -F "event=launcher_output $geometry" "$log"
    [[ $(grep -c FirstPresent "$log") -ge $number ]]
    wtype -s 450 -d 30 "$word second" -s 450
    HKS_TEST_CLICK="$click" cargo test --offline --locked --config 'profile.dev.package."*".opt-level=0' \
        "${features[@]}" --test wayland_pointer -- --ignored --exact double_click
    wtype -s 400 -M ctrl -k c -m ctrl -s 400
    [[ $(timeout 3 wl-paste -n) == "$word" ]]
    echo "Verified double click and Ctrl+C on output $number"
}

features=("$@")
# Hit the first word 90 logical pixels from the left of the 540 x 54 bar.
check_output 1 'width=1280 height=720 top=324' 460,351 helloworld
wtype -s 400 -k Escape
sleep 1
swaymsg focus output HEADLESS-2
env "${launcher_env[@]}" target/debug/hks-shell
check_output 2 'width=1600 height=900 top=405' 1900,432 secondmonitor
grep -F 'event=preferred_scale raw=144 ' "$log"
