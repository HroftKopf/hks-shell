# hks-shell v0.1.0 release checklist

**Status — release record and publication checklist.** The reviewed candidate
was prepared on `fix/stabilization`. Publication is complete only when
`v0.1.0` points to the approved revision and a GitHub Release is published.
Use the same checkout for both editions.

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

The [CI run](https://github.com/HroftKopf/hks-shell/actions/runs/49699748781)
on [9e6b640](https://github.com/HroftKopf/hks-shell/commit/9e6b64002af198cae5ebe24a3ce6e0874e32d98e)
covered strict Clippy and edition checks with and without the lab feature.
The production Full and Launcher builds passed 315 and 206 unit tests
respectively, plus integration tests. All 40 Python tests passed. See the
[branch CI runs](https://github.com/HroftKopf/hks-shell/actions/workflows/ci.yml?query=branch%3Afix%2Fstabilization)
for subsequent revisions.

| Area | Evidence |
| --- | --- |
| Input and outputs | Headless Sway exercised double click and Ctrl+C on two outputs with scales 1 and 1.2. |
| Clipboard | A private selection was read through the Wayland protocol. Unit tests cover marked secrets, size limits and Unicode matching. |
| Launch and update | A missing interpreter failed without a history entry. After editing the query a real terminal app launched in a scope, survived service shutdown and the daemon reopened via the original socket after replacement. |
| Full Shell | The settings and lab windows mapped. A private PulseAudio server answered the JSON probe and exercised mixer subscriptions. |
| Installation | A local release run of `bash scripts/check_install.sh` installed both editions from scratch, switched editions, updated without flags and uninstalled twice. Configuration and recent apps matched byte for byte. |
| Rendering | A local comparison with the pre-refactor `90784ee` snapshot matched 1,000 packed shader parameter blocks and 204 settings scenes with hit-test samples. This compares inputs to rendering. Pixel appearance still needs a desktop check. |

## Latest stabilization verification

[CI at 6b11308](https://github.com/HroftKopf/hks-shell/actions/runs/49899680651)
passed all five jobs: Full, Launcher-only, Rust 1.97, formatting/Python, and
the dependency advisory report. The Full production test run reported 339
passed unit tests (7 ignored) and 13 passed integration tests, with additional
headless checks. This is not a new independent review or a guarantee of runtime
compatibility on every compositor.

The [December 16 review follow-up](review-2026-12-16.md) records the current
N1–N14 fixes and desktop benchmarks. Typed clipboard searches now use a
separate cancellable worker; the user reported the follow-up working locally,
but did not supply the new numerical benchmark output. Do not present the
previous 417.905 ms collision measurement as a measurement of this revision.
A rare earlier visibility failure and Present stall were not reproduced in
one later successful run; diagnostic tracing is available if they recur.

## NVIDIA desktop measurements

The four desktop reports identify profiler checkout
[0c03a052b221](https://github.com/HroftKopf/hks-shell/commit/0c03a052b22122ad3e30b403bab92015cff869fc).
These measurements predate the final review fixes. The test desktop ran
Arch Linux and Niri on a Ryzen 5 5600X and RTX 3060 at 3440×1440, 180 Hz,
scale 1.2. The index contained 100,000 files in 8,782 directories.

Each edition used the same binary for one opening without prewarm and a
separate 100-cycle run with prewarm followed by 20 seconds idle. Both used
GPU persistence and Wayland presentation feedback. Fixed canvas, frame
callbacks, low memory and the wgpu backend had no environment overrides.
The scripted workload covers the launcher process. It skips keyboard focus,
pointer input, sounds and the notification bridge.

| Metric | Full | Launcher-only |
| --- | ---: | ---: |
| Binary size (bytes) | 22,504,624 | 19,784,656 |
| Setup without prewarm / index (ms) | 935.040 / 931.034 | 264.527 / 105.881 |
| First open without prewarm (ms) | 493.420 | 484.572 |
| Default setup with prewarm (ms) | 696.449 | 753.018 |
| Index / GPU prewarm within setup (ms) | 113.275 / 430.856 | 122.887 / 464.279 |
| First open after prewarm (ms) | 7.402 | 7.386 |
| 99 reopens, median / p95 / max (ms) | 10.305 / 13.818 / 28.673 | 12.917 / 15.093 / 24.443 |
| Active CPU (% of one core) | 12.58% | 12.74% |
| CPU time per cycle (ms) | 45.3 | 46.3 |
| GPU effect total, median / p95 (ms) | 0.425 / 0.680 | 0.534 / 0.715 |
| Hidden PSS after 1 / 25 / 100 cycles (MiB) | 100.354 / 101.885 / 101.885 | 98.657 / 100.157 / 100.155 |
| Idle PSS / RSS (MiB) | 101.885 / 210.227 | 100.157 / 208.676 |
| Hidden / visible VRAM (MiB) | 16 / 28 | 16 / 28 |
| Hidden / visible file descriptors | 42 / 50 | 42 / 50 |

First open measures the time from `show()` to the first successful client
present. The buffer may still be transparent. Prewarming shifts work into
setup, where indexing and GPU work can overlap. Each first open is a single
observation. Index times varied considerably, and the processes shared the
OS page cache. These numbers cannot establish a total startup speedup.

Both editions reused the renderer on all 100 openings. Hidden PSS changed
by less than 0.01 MiB between cycles 25 and 100. Neither process accrued a
CPU tick during the idle sample (resolution 0.05% of one core). Both recovered
every outdated surface acquisition immediately (64 in Full, 43 in Launcher).
All 99 reopens in each edition were classified as `ReopenNoOutdated`.

### Wayland presentation feedback

The compositor reported a 5.5555 ms refresh period. The intervals below
measure consecutive displayed frames within the same opening or closing
animation. They exclude steady frames and pauses between cycles.

| Metric | Full | Launcher-only |
| --- | ---: | ---: |
| Submitted / displayed / discarded / unconfirmed | 6,189 / 6,058 / 131 / 0 | 6,216 / 6,092 / 124 / 0 |
| Display interval median / p95 (ms) | 5.555 / 5.610 | 5.555 / 5.612 |
| Display interval p99 / max (ms) | 11.109 / 11.182 | 11.105 / 27.778 |
| Intervals over 1.5 refresh periods | 137 of 5,858 (2.34%) | 95 of 5,892 (1.61%) |
| Intervals over 16 ms / over 33 ms | 0 / 0 | 2 / 0 |

Most intervals fit close to one refresh. Launcher-only had its longest gap
during opening in cycle 76. Discards can occur on unmapping, so the discard
count alone cannot quantify animation stutter.

<details>
<summary>Executable SHA-256 digests and reproduction</summary>

Each digest matched across the two runs of that edition.

- Full `11d944c7ddced0ae5de5817c6dea52e91e2d4c9dc3cd31841012e11d4737f974`
- Launcher-only `a67161a3262696afffe0b527addaf39b655ef90059e78de170768536d921f3f6`

Run `python3 -B scripts/profile_release.py --expected-scale 1.2` on the
target output. See [the measurement method](launcher-performance.md#release-comparison)
for cache controls and the distinction between the checkout and executable.

</details>

## Headless release measurements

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

## Review findings

The [changes since the desktop measurements](https://github.com/HroftKopf/hks-shell/compare/0c03a052b22122ad3e30b403bab92015cff869fc...fix/stabilization)
include the fixes below. Independent sign-off on the full change set is
still pending.

- **Compositor disconnect.** Ignoring failed Wayland reads and flushes
  allowed the daemon to spin after the compositor exited. The launcher
  and auxiliary windows now report a session error and exit. A temporary
  write stall enables writable events only until the buffer drains.
  [Socket tests](../src/wayland_io.rs) cover both cases. The final CI
  lifecycle check stops the private Sway compositor with the daemon idle.
- **Launch during an update.** Pressing Escape could hide the launcher and
  allow the old daemon to exec its replacement before collecting a helper
  reply. The daemon now waits for the result or timeout. The
  [Wayland test](../scripts/check_launch.sh) delays a real systemd scope,
  closes the launcher and checks recent apps, usage, file permissions,
  PID and socket identity.
- **History storage.** Empty or relative state paths could put search data in
  the working directory. Search and notification history now require an
  absolute root or an absolute home fallback. The ranking store uses the
  same exclusive temporary file and mode 0600 as recent apps on each save.
  A collision leaves the previous file intact. Existing data in an invalid
  location is neither imported nor deleted. Counters at the maximum value
  stay saturated when a result is selected again.
- **SVG dependencies.** The icon loader supplied no fonts to the SVG parser.
  Disabling SVG text support removed [rustybuzz](https://rustsec.org/advisories/RUSTSEC-2026-0206.html)
  from the lockfile. UI text still uses Glyphon. The same rasterizer produced
  byte-identical RGBA output for 45 bundled and 1,117 system SVGs at 27, 32,
  41 and 54 px. A unit test checks that bundled icons render visible pixels.

### Remaining dependency advisories

Both warnings remain visible in CI. Recheck the locked graph and the
[advisory report](../.github/workflows/ci.yml) on the revision to be tagged.

- [RUSTSEC-2026-0253](https://rustsec.org/advisories/RUSTSEC-2026-0253.html)
  affects `lru` 0.16.4 if a key destructor panics in `LruCache::pop()`.
  The only dependent, `glyphon` 0.12.0, evicts via `pop_lru()` in
  `text_atlas.rs`. This calls a separate removal path. Its `GlyphonCacheKey`
  is `Copy` and has no destructor. The review found no affected call path
  in this graph. The fix starts at 0.18.2, outside Glyphon's 0.16 range.
  Recheck when updating Glyphon or adding a cache user.
- [RUSTSEC-2026-0192](https://rustsec.org/advisories/RUSTSEC-2026-0192.html)
  lists `ttf-parser` 0.25.1 as unmaintained with no patched version. It
  remains in Glyphon's text path through `cosmic-text` and `fontdb`.
  Track an upstream migration and retest text rendering when upgrading.

## Final independent review

The December 17 review of `56d082a` returned **GO** with no P0/P1 and about
80% confidence in the checked paths. All five CI jobs on that SHA passed
([run 49901636782](https://github.com/HroftKopf/hks-shell/actions/runs/49901636782)).
The audit independently checked the installer on Rust 1.97. It did not
have a real Niri/GPU session. See the [review follow-up](review-2026-12-16.md)
for the optional P2-1 Enter fix and the deferred 0.1.1 backlog. Verify the
new code and exact release SHA before publishing.

## Remaining checks before publishing

- [x] Record both desktop profiles at 3440×1440, 180 Hz and scale 1.2 on
  checkout `0c03a052b221`. See [NVIDIA desktop measurements](#nvidia-desktop-measurements).
- [x] Review the three original advisories, remove the unused dependency and
  document the two remaining warnings.
- [x] Full install and `~/.local/bin/hks-shell --doctor` on `8584910` in the
  target Niri session: zero failures and zero warnings. NVIDIA RTX 3060,
  Vulkan, Niri 26.04, clipboard, systemd user scopes, D-Bus and audio probes OK.
- [ ] Check opening, scrolling and closing during scrolling by eye. Test both
  themes and glass modes, especially at screen edges and after changing outputs.
- [ ] Verify file/clipboard search, rapid typing and Enter, extra index roots,
  notification action delivery, audio and live theme changes in real Niri.
- [x] Independent installer smoke tests on audited `56d082a` (Rust 1.97).
- [x] Full installation on follow-up `8584910` in the target session.
- [ ] Repeat edition-switch/uninstall checks on the final publication revision
  if required; the installer code is unchanged since the audited revision.
- [x] Independent review of `56d082a`: GO; no P0/P1.
- [x] Follow-up Enter change: CI on `8584910` passed all five jobs
  ([run 49911445144](https://github.com/HroftKopf/hks-shell/actions/runs/49911445144)).
- [ ] Explicit desktop confirmation of rapid typing/Enter after that change.
  Remaining non-blocking findings are recorded for 0.1.1.
- [x] Advisory check on `8584910`: the same two documented warnings, no
  new findings in the report. Recheck on the publication revision.
- [x] Prepare CHANGELOG for the planned December 17, 2026 release and update
  installation examples to the release tag. Adjust the date if publication
  takes place later.
- [ ] After approval, fast-forward main, verify CI/advisories on the exact
  tag target and publish v0.1.0. Preserve the MIT and Inter OFL notices.

### Review scope

Start with the [changes since the previous audit](https://github.com/HroftKopf/hks-shell/compare/877e93d959fdc41ef0c556ed24cd2ea107100a1f...fix/stabilization).
Use the [complete change set](https://github.com/HroftKopf/hks-shell/compare/main...fix/stabilization)
for the merge review. Record the exact reviewed SHA and any remaining risk.

| Review topic | Where to check |
| --- | --- |
| Desktop priority and clipboard privacy | `src/search/desktop.rs`, `src/clipboard/offer.rs`, `src/clipboard/transfer.rs` |
| Launcher ownership, handoff and failed execution | `src/ipc.rs`, `src/update.rs`, `src/launch.rs`, `tests/launch.rs` |
| Search history and permissions | `src/state.rs`, `src/search/usage.rs`, `src/search/recent.rs` |
| Stale results, focus and selection | `src/search/background.rs`, `src/app/activation.rs`, `scripts/check_outputs.sh` |
| Notification replacement and idle timers | `scripts/notification-bridge.py`, `scripts/test_notification_bridge.py` |
| Niri rollback, wallpaper identity and audio | `scripts/display-bridge.py`, `src/system_glass.rs`, `src/wallpaper.rs`, `src/audio/` |
| Read-only diagnostics and release installation | `src/doctor/`, `tests/doctor.rs`, `scripts/check_install.sh` |
