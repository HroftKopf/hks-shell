#!/usr/bin/env bash
# Keep the minimum compiler version in Cargo.toml, not in two separate places.
set -euo pipefail
repo=$(cd -- "$(dirname -- "${BASH_SOURCE[0]}")/.." && pwd)
required=$(sed -nE 's/^rust-version = "([0-9]+\.[0-9]+)".*/\1/p' "$repo/Cargo.toml")
if [[ ! $required =~ ^([0-9]+)\.([0-9]+)$ ]]; then
    echo 'Could not read the supported Rust version from Cargo.toml.' >&2
    exit 1
fi
min_major=${BASH_REMATCH[1]}
min_minor=${BASH_REMATCH[2]}
if ! version=$(rustc --version) || [[ ! $version =~ ^rustc\ ([0-9]+)\.([0-9]+)\.([0-9]+) ]]; then
    echo 'Rust compiler unavailable. Install a supported toolchain first.' >&2
    exit 1
fi
major=${BASH_REMATCH[1]}
minor=${BASH_REMATCH[2]}
if (( 10#$major < 10#$min_major || (10#$major == 10#$min_major && 10#$minor < 10#$min_minor) )); then
    printf 'Rust %s or newer is required; found %s.\n' "$required" "$version" >&2
    exit 1
fi
