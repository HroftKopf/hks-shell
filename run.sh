#!/usr/bin/env bash
set -euo pipefail
bin="$HOME/.local/bin/hks-shell"
if [[ ! -x $bin ]]; then
    echo 'hks-shell is not installed. Run ./install.sh first.' >&2
    exit 1
fi
exec "$bin" "$@"
