#!/usr/bin/env bash
set -euo pipefail
url=${HKS_REPO_URL:-https://github.com/HroftKopf/hks-shell.git}
dest=${HKS_DEST:-$HOME/hks-shell}
if ! command -v git >/dev/null; then
    echo 'Install git using your package manager and run again.' >&2
    exit 1
fi
if [[ -d "$dest/.git" ]]; then
    git -C "$dest" pull --ff-only
else
    git clone -- "$url" "$dest"
fi
exec bash "$dest/install.sh" "$@"
