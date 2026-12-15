#!/usr/bin/env bash
# The mixer test only touches a private null sink on the disposable CI runner.
set -euo pipefail
[[ ${GITHUB_ACTIONS:-} == true ]]
work=$(mktemp -d)
export XDG_RUNTIME_DIR="$work"
export PULSE_RUNTIME_PATH="$work/pulse"
mkdir -m 700 "$PULSE_RUNTIME_PATH"
pulseaudio -n --daemonize=no --exit-idle-time=-1 --use-pid-file=no \
    --load="module-native-protocol-unix socket=$work/hks-test-pulse" \
    --load="module-null-sink sink_name=hks_ci" >"$work/server.log" 2>&1 &
server=$!
cleanup() {
    local rc=$?
    if [[ -n ${player:-} ]]
    then
        kill "$player" 2>/dev/null || true
        wait "$player" || true
    fi
    kill "$server" 2>/dev/null || true
    wait "$server" || true
    if (( rc != 0 ))
    then
        tail -40 "$work/server.log"
    fi
    rm -rf "$work"
}
trap cleanup EXIT
export PULSE_SERVER="unix:$work/hks-test-pulse"
for _ in {1..100}
do
    kill -0 "$server"
    if pactl -f json list sinks 2>/dev/null | grep -q hks_ci
    then
        break
    fi
    sleep 0.1
done
pactl set-default-sink hks_ci
# There is no compositor in this step. The independent audio probe should
# still report a working server and valid JSON without changing its state.
target/debug/hks-shell --doctor > "$work/doctor.log" || test "$?" -eq 1
grep -F '[OK] pactl -f json' "$work/doctor.log"
pacat --playback --device=hks_ci --client-name=hks-ci-music --stream-name=hks-ci-tone </dev/zero &
player=$!
for _ in {1..100}
do
    kill -0 "$player"
    if pactl -f json list sink-inputs | grep -q hks-ci-tone
    then
        break
    fi
    sleep 0.1
done
HKS_TEST_AUDIO=1 cargo test --offline --locked --config 'profile.dev.package."*".opt-level=0' \
    --bin hks-shell audio::tests::private_pulse_events -- --ignored --exact --nocapture
