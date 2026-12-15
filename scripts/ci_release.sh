#!/usr/bin/env bash
# Run only on a disposable CI VM. Pair both revisions on the same CPU and compositor.
set -euo pipefail
[[ ${GITHUB_ACTIONS:-} == true && ${WLR_BACKENDS:-} == headless ]]
cd "$(dirname -- "${BASH_SOURCE[0]}")/.."
edition=$1
case "$edition" in
    launcher) features=(--no-default-features --features launcher-only) ;;
    full) features=() ;;
    *) exit 2 ;;
esac
runtime=$(mktemp -d)
cleanup() {
    if [[ -n ${compositor:-} ]]
    then
        kill "$compositor" 2>/dev/null || true
        wait "$compositor" 2>/dev/null || true
    fi
    rm -rf -- "$runtime"
}
trap cleanup EXIT
reports="$PWD/reports"
mkdir "$reports"
export CARGO_TARGET_DIR="$runtime/target"
for pair in baseline candidate
do
    source_dir="$PWD"
    if [[ "$pair" == baseline ]]
    then
        source_dir="$PWD/baseline"
    else
        # Both packages have the same version. Share dependencies only.
        cargo clean --release --package hks-shell
    fi
    git -C "$source_dir" rev-parse HEAD > "$reports/$pair.sha"
    flags=(--locked --manifest-path "$source_dir/Cargo.toml" --release --bin hks-shell "${features[@]}")
    cargo build "${flags[@]}"
    cp "$CARGO_TARGET_DIR/release/hks-shell" "$runtime/$pair"
    [[ $("$runtime/$pair" --edition) == "$edition" ]]
    for trial in {1..5}
    do
        cargo test "${flags[@]}" file_index_latency -- --ignored --nocapture | tee -a "$reports/$pair-search.txt"
    done
    grep -q 'file_index_latency ... ok' "$reports/$pair-search.txt"
done
! cmp -s "$runtime/baseline" "$runtime/candidate" || exit 1

export XDG_RUNTIME_DIR="$runtime" HOME="$runtime/home"
export XDG_CONFIG_HOME="$runtime/config" XDG_STATE_HOME="$runtime/state" XDG_DATA_HOME="$runtime/data"
mkdir "$HOME" "$XDG_CONFIG_HOME" "$XDG_STATE_HOME" "$XDG_DATA_HOME"
# Create the same real directory tree for each daemon. The separate search
# benchmark above uses synthetic paths and does not include disk traversal.
python3 - <<'PY'
from pathlib import Path
for bucket in range(1000):
    root = Path.home() / f"project-{bucket:04}"
    root.mkdir()
    for i in range(100):
        (root / f"report-{i:02}.pdf").touch()
PY
echo 'output HEADLESS-1 mode 1920x1080 scale 1.2' > "$runtime/sway.conf"
sway -c "$runtime/sway.conf" > "$runtime/sway.log" 2>&1 &
compositor=$!
for _ in {1..150}
do
    display=$(find "$runtime" -maxdepth 1 -type s -name 'wayland-*' -print -quit)
    ipc=$(find "$runtime" -maxdepth 1 -type s -name 'sway-ipc.*.sock' -print -quit)
    if [[ -S "$display" && -S "$ipc" ]]
    then
        break
    fi
    sleep 0.1
done
[[ -S "$display" && -S "$ipc" ]] || { cat "$runtime/sway.log"; exit 1; }
export WAYLAND_DISPLAY="$display" SWAYSOCK="$ipc"
swaymsg output HEADLESS-1 mode 1920x1080 scale 1.2
swaymsg -rt get_outputs | python3 -c '
import json, sys
output = next(o for o in json.load(sys.stdin) if o["name"] == "HEADLESS-1")
print("Output", output["current_mode"], output["scale"])
assert abs(output["scale"] - 1.2) < 0.001
'
"$runtime/candidate" --doctor
for pair in baseline candidate
do
    echo "Measuring $pair $(cat "$reports/$pair.sha")"
    python3 -B scripts/profile_release.py --edition "$edition" --binary "$runtime/$pair" \
        --output "$reports/$pair" --expected-files 100000 --expected-scale 1.2
done
