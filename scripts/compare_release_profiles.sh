#!/usr/bin/env bash
# Compare two release profiles using identical source, features and workload.
set -euo pipefail
cd "$(dirname "${BASH_SOURCE[0]}")/.."
reports=${1:-$(mktemp -d)}
mkdir -p "$reports"
reports=$(cd "$reports" && pwd)
target_dir="$PWD/target"
for profile in release release-tuned
do
    echo "=== $profile ==="
    start=$SECONDS
    cargo build --locked --profile "$profile" --target-dir "$target_dir" --bin hks-shell --no-default-features --features launcher-only
    printf 'Build wall seconds: %s\n' "$((SECONDS-start))"
    binary="$target_dir/$profile/hks-shell"
    printf 'Binary bytes: %s\n' "$(stat -c %s "$binary")"
    python3 -B scripts/profile_launcher.py --binary "$binary" \
        --cycles "${HKS_COMPARE_CYCLES:-20}" --idle-seconds "${HKS_COMPARE_IDLE:-5}" \
        --output "$reports/$profile.json"
done
printf 'Reports: %s\n' "$reports"
