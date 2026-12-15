# hks-shell v0.1.0 release checklist

**Status — pre-release.** The candidate is on [fix/stabilization](https://github.com/HroftKopf/hks-shell/tree/fix/stabilization).
No tag or merge is part of these checks. Use the same checkout for both editions.

## Changes to verify

- Both editions support application and file search, word selection and
  navigation, clipboard history and calculator results. Desktop IDs respect
  XDG priority, including hidden overrides. Clipboard matching handles Cyrillic.
- Search, directory completion and file metadata reads run in the background.
  New desktop entries can appear without restarting the shell.
- Application launch uses a separate session and tries a systemd user scope.
  Failed launches keep the query open and stay out of recent apps. Successful
  execution does not guarantee that the application will keep running.
- Installed daemons can adopt a replacement executable while hidden.
  Updates preserve configuration and history. The installer runs
  [edition-aware diagnostics](../INSTALL.md#diagnostics).
- Full Shell includes settings, notification history, audio controls and
  integrations for Niri. Launcher-only excludes those components.

## What was checked

The [CI run](https://github.com/HroftKopf/hks-shell/actions/runs/49643141172)
on [12fa485](https://github.com/HroftKopf/hks-shell/commit/12fa48540ad600906140be76d1a230dc6c0027da)
covered strict Clippy, release feature boundaries, Python bridges and Rust
tests with and without the lab feature. The normal Full and Launcher builds
passed 312 and 203 unit tests respectively, plus integration tests.

| Area | Evidence |
| --- | --- |
| Input and outputs | Headless Sway exercised double click and Ctrl+C on two outputs with scales 1 and 1.2. |
| Clipboard | A private selection was read through the Wayland protocol. Unit tests cover marked secrets, size limits and Unicode matching. |
| Launch and update | A missing interpreter failed without a history entry. After editing the query a real terminal app launched in a scope, survived service shutdown and the daemon reopened via the original socket after replacement. |
| Full Shell | The settings and lab windows mapped. A private PulseAudio server answered the JSON probe and exercised mixer subscriptions. |
| Installation | A local release run of `bash scripts/check_install.sh` installed both editions from scratch, switched editions, updated without flags and uninstalled twice. Configuration and recent apps matched byte for byte. |
| Rendering | A local comparison with the pre-refactor `90784ee` snapshot matched 1,000 packed shader parameter blocks and 204 settings scenes with hit-test samples. This compares inputs to rendering. Pixel appearance still needs a desktop check. |

## Release measurements

[Release performance run](https://github.com/HroftKopf/hks-shell/actions/runs/49643141433)
compared [6cffea6](https://github.com/HroftKopf/hks-shell/commit/6cffea6ee99d272ca98689a95dcd6acc172b314f)
before stabilization with [12fa485](https://github.com/HroftKopf/hks-shell/commit/12fa48540ad600906140be76d1a230dc6c0027da).
Each edition had its own Ubuntu 24.04 runner. Compare the two Full columns
with each other and the two Launcher columns with each other. Differences
between runners can overwhelm differences between editions.

Each revision indexed 100,000 files on the same virtual output at 1920×1080,
scale 1.2. Sway used a headless output with Mesa 25.2.8 llvmpipe for software
Vulkan. The client ran one isolated opening without prewarm and 100 normal
open/close cycles, then idled for 20 seconds. The normal runs reused the
renderer on all 100 openings. See the [method](launcher-performance.md#release-comparison)
for process isolation, cache controls and reproduction commands.

| Metric | Full before | Full candidate | Launcher before | Launcher candidate |
| --- | ---: | ---: | ---: | ---: |
| Binary size (bytes) | 21,386,832 | 22,498,216 | 19,311,664 | 19,777,592 |
| First open without prewarm (ms) | 2374.555 | 2164.111 | 1432.012 | 1406.780 |
| Default setup with prewarm (ms) | 2231.357 | 2239.867 | 1400.952 | 1390.973 |
| Index build, overlaps setup (ms) | 57.059 | 49.649 | 42.085 | 47.505 |
| First open after prewarm (ms) | 13.683 | 14.752 | 9.880 | 10.857 |
| Reopen median / p95 (ms) | 6.743 / 7.315 | 6.682 / 7.421 | 4.003 / 4.287 | 4.021 / 4.376 |
| CPU time per cycle (ms) | 543.4 | 543.8 | 299.6 | 303.4 |
| Client prepare median / p95 (ms) | 0.117 / 0.189 | 0.120 / 0.192 | 0.046 / 0.155 | 0.088 / 0.192 |
| Client frame median / p95 (ms) | 16.284 / 19.151 | 16.302 / 19.094 | 16.068 / 16.143 | 16.094 / 16.169 |
| Display interval p95 / max (ms) | 17.0096 / 24.1855 | 17.0103 / 23.8338 | 16.1754 / 16.7237 | 16.2095 / 16.5705 |
| Intervals over 33 ms | 0 | 0 | 0 | 0 |
| Displayed / discarded / unconfirmed | 2200 / 99 / 0 | 2200 / 99 / 0 | 2398 / 100 / 0 | 2397 / 100 / 0 |
| Hidden PSS after 1 / 100 cycles (MiB) | 180.65 / 180.82 | 182.11 / 182.11 | 180.30 / 180.33 | 180.72 / 180.72 |
| Hidden descriptors after 1 / 100 cycles | 6 / 6 | 12 / 12 | 6 / 6 | 12 / 12 |
| Idle CPU over 20 s | 0.050% | 0.000% | 0.050% | 0.000% |
| Idle PSS / RSS (MiB) | 180.82 / 186.03 | 182.11 / 187.19 | 180.33 / 185.66 | 180.89 / 185.98 |

- Reopening p95 increased by 0.106 ms in Full and 0.089 ms in Launcher.
  Launcher preparation p95 went up by 0.037 ms. Neither candidate recorded
  an animation display interval over 33 ms. The virtual output supplied no
  positive refresh period, so these results cannot quantify missed refreshes
  at 180 Hz. Discards can also occur on unmapping.
- Both candidates held 12 open descriptors at every hidden checkpoint.
  Their sampled hidden PSS was stable to two decimals. Idle PSS increased
  by 1.29 MiB in Full and 0.56 MiB in Launcher compared with the earlier build.
  The binaries grew by 5.2% and 2.4% respectively.
- Both idle samples were below one CPU tick (0.05% of one core over 20 s).
  Software rendering contributes to process CPU and PSS. No dedicated VRAM
  measurement was available. The scripted Full session skips its notification bridge.
- The baseline ran first in each pair. The first open is one observation
  per configuration and includes work deferred by the driver. Timings end
  at the first successful client present, which can still be transparent.
  Do not treat this single comparison as proof of a speedup or a leak.

### Synthetic index

Median query time in milliseconds across five release runs of 51 samples per
case on each runner. The provider searched 100,000 synthetic paths. These
calls exclude directory traversal, UI scheduling and presentation.

| Query | Full before | Full candidate | Launcher before | Launcher candidate |
| --- | ---: | ---: | ---: | ---: |
| `browse` | 0.083 | 0.084 | 0.095 | 0.089 |
| `a` | 0.539 | 0.536 | 0.324 | 0.310 |
| `prj` | 0.407 | 0.416 | 0.247 | 0.235 |
| `зам` | 0.316 | 0.312 | 0.198 | 0.189 |
| `.pdf` | 0.349 | 0.340 | 0.208 | 0.200 |
| `no-result-xyz` | 0.098 | 0.097 | 0.035 | 0.033 |
| `in:…/007 re` | 0.407 | 0.399 | 0.238 | 0.224 |

## Search on disk

The [worker test](launcher-performance.md#on-disk-file-worker) ran three times
per edition on a local Linux test host. Each run created 100,000 empty files.
The table reports the median of the three run medians and the median of the
three p95s. The observer sees the worker reply before the next UI tick.

| Query | Full median / p95 | Launcher median / p95 |
| --- | ---: | ---: |
| `report` (25 rows) | 2.483 / 3.718 ms | 2.351 / 3.674 ms |
| `report-0001-01` (1 row) | 0.755 / 0.919 ms | 0.853 / 0.969 ms |

The final request in a burst of 4,001 returned the expected unique filename
on all six runs. Median time from worker startup through indexing and that
reply was 25.88 ms for Full and 23.99 ms for Launcher. These are warm
filesystem measurements on newly created fixtures. Results on an actual
home directory depend on storage, cache state and the directory structure.

## Remaining checks before publishing

- [ ] Run `~/.local/bin/hks-shell --doctor` in the target Niri session. Check
  that the Vulkan adapter is the expected GPU. Review optional warnings.
- [ ] Run `python3 -B scripts/profile_release.py --expected-scale 1.2`
  at 3440×1440 and 180 Hz on the target NVIDIA desktop. Compare active CPU,
  idle PSS, per-process VRAM and presentation intervals across both editions.
  Check opening, scrolling and closing during scrolling by eye. Test both
  themes and glass modes, especially at screen edges and after changing outputs.
- [ ] Complete an independent code review and resolve outstanding findings.
- [ ] Review the current dependency advisory report before tagging.
  The transitive checks warn about `ttf-parser` (RUSTSEC-2026-0192),
  `rustybuzz` (RUSTSEC-2026-0206) and `lru` (RUSTSEC-2026-0253).
  The last concerns panic safety in `LruCache::pop()` via `glyphon`.
  CI reports these warnings separately. A passing run does not resolve them.
- [ ] After approval, merge the reviewed revision, point installation examples
  at the published branch or tag, rerun checks on the final commit and then
  publish the release. Preserve the MIT and Inter OFL notices.

### Review scope

Start with the [changes since the previous audit](https://github.com/HroftKopf/hks-shell/compare/877e93d959fdc41ef0c556ed24cd2ea107100a1f...fix/stabilization).
Use the [complete change set](https://github.com/HroftKopf/hks-shell/compare/main...fix/stabilization)
for the merge review. Record the exact reviewed SHA and any remaining risk.

| Review topic | Where to check |
| --- | --- |
| Desktop priority and clipboard privacy | `src/search/desktop.rs`, `src/clipboard/offer.rs`, `src/clipboard/transfer.rs` |
| Launcher ownership, handoff and failed execution | `src/ipc.rs`, `src/update.rs`, `src/launch.rs`, `tests/launch.rs` |
| Stale results, focus and selection | `src/search/background.rs`, `src/app/activation.rs`, `scripts/check_outputs.sh` |
| Notification replacement and idle timers | `scripts/notification-bridge.py`, `scripts/test_notification_bridge.py` |
| Niri rollback, wallpaper identity and audio | `scripts/display-bridge.py`, `src/system_glass.rs`, `src/wallpaper.rs`, `src/audio/` |
| Read-only diagnostics and release installation | `src/doctor/`, `tests/doctor.rs`, `scripts/check_install.sh` |
