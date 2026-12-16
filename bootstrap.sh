#!/usr/bin/env bash
set -euo pipefail
url=${HKS_REPO_URL:-https://github.com/HroftKopf/hks-shell.git}
dest=${HKS_DEST:-$HOME/hks-shell}
tag=${HKS_RELEASE_TAG:-v0.1.0}
if ! command -v git >/dev/null; then
    echo 'Install git using your package manager and run again.' >&2
    exit 1
fi
# Bootstrap only published releases; never silently install the default branch.
git check-ref-format "refs/tags/$tag" || exit 2
if ! git ls-remote --exit-code --tags "$url" "refs/tags/$tag" >/dev/null; then
    printf 'Release %s is unavailable. Use the documented development install instead.\n' "$tag" >&2
    exit 1
fi
if [[ -d "$dest/.git" ]]; then
    if [[ -n $(git -C "$dest" status --porcelain) ]]; then
        echo 'Existing checkout has local changes. Refusing to modify it.' >&2
        exit 1
    fi
    git -C "$dest" fetch --no-tags "$url" "refs/tags/$tag:refs/tags/$tag"
    if [[ $(git -C "$dest" rev-parse HEAD) != $(git -C "$dest" rev-parse "refs/tags/$tag^{commit}") ]]; then
        printf 'Existing checkout is not at %s. Select the release manually or use a new HKS_DEST.\n' "$tag" >&2
        exit 1
    fi
else
    git clone --branch "$tag" --single-branch -- "$url" "$dest"
fi
exec bash "$dest/install.sh" "$@"
