#!/usr/bin/env bash
# Only Ubuntu archives supply our build dependencies. Ignore unrelated
# third-party repositories on hosted runners, without modifying APT files.
set -euo pipefail
[[ ${GITHUB_ACTIONS:-} == true ]]
sources=/etc/apt/sources.list.d/ubuntu.sources
if [[ ! -s "$sources" ]]
then
    sources=/etc/apt/sources.list
fi
sudo apt-get -o Dir::Etc::sourcelist="$sources" -o Dir::Etc::sourceparts=- update
