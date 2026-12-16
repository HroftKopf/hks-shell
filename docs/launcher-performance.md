# Launcher performance

## Release comparison

Run this from a clean checkout in a Wayland terminal with Python 3.11+ and the
[build prerequisites](../INSTALL.md#requirements). Both builds use the locked
production profile. No install or daemon restart is required.

```bash
python3 -B scripts/profile_release.py
```

This opens the panel 101 times per edition on the active monitor. Keep focus
on the same output. Use `--expected-scale 1.2` to check a particular scale or
`--cycles 5 --idle-seconds 2` for a short run. `--edition full` and
`--edition launcher` select one edition. `--binary` requires one of those
flags. The script prints the directory containing four JSON files by default.
Use `--output` with a new directory outside the indexed tree for a stable
destination.

Each edition starts two isolated processes. The `cold` process skips GPU
prewarm and opens once. The `default` process prewarms, keeps its renderer,
opens 100 times and samples idle CPU for 20 seconds. Each process requests
its own Mesa and NVIDIA shader cache directories. The OS page cache is shared
and drivers may have other caches. Compare cold first opens separately from
setup time and the 99 reopens. The scripted session excludes the notification
bridge, so Full measurements cover the launcher process alone.

The reports include a SHA-256 digest and byte size for the actual executable.
`checkout_revision` belongs to the profiler. CI saves the two source revisions
in separate `.sha` files. The [release workflow](../.github/workflows/release-check.yml)
compares both revisions within a single VM per edition. Its temporary home
contains 100,000 empty files in 1,000 directories. Each pair uses headless
Sway, software Vulkan and scale 1.2. The workflow retains numeric reports
for 30 days. Compare the [headless runs](release-0.1.0.md#headless-release-measurements)
separately from the [NVIDIA desktop runs](release-0.1.0.md#nvidia-desktop-measurements).

## Desktop profile

Run this from the checkout in a Linux Wayland session with Python 3, Cargo and
the usual build dependencies. The default run builds the full edition in
release mode, opens and closes the panel **100 times on screen**, then
measures idle CPU for 20 seconds. The command prints a summary and writes
a local JSON report to a unique file under `/tmp`.

```sh
python3 scripts/profile_launcher.py
```

For a quick check, try a short run first. For a comparison with GPU retention
disabled, use the same display, driver, scale and build for both runs.

```sh
python3 scripts/profile_launcher.py --cycles 5 --idle-seconds 5
HKS_GPU_PREWARM=0 python3 scripts/profile_launcher.py --cycles 5 --idle-seconds 5
HKS_PERSIST_GPU=0 python3 scripts/profile_launcher.py --cycles 5 --idle-seconds 5
```

Use `--launcher-only` for the launcher edition, `--binary PATH` for an existing
build of this revision, or `--output PATH` for a new report filename.
The test process connects to the current Wayland display using a private
runtime directory. It uses the real home index, icon theme, clipboard monitor
and launcher config. It skips keyboard focus, pointer input, sounds and the
notification bridge. The script waits for indexing and the actual visible
and hidden events, then terminates only its child, including on interruption.
The report contains numeric timings, counters, edition and selected render settings.
`checkout_revision` identifies the profiler checkout when Git is available.
It cannot verify an externally supplied binary or detect uncommitted changes. Filenames, queries and clipboard contents stay out of it.

### Reading a report

- `setup_ms` covers child startup, indexing and GPU prewarm. The default daemon
  submits one compact frame to a temporary offscreen target before it opens any
  window. This triggers driver work that can be deferred until the first draw.
  The profiler waits for this GPU work before recording setup time. A normal
  daemon submits asynchronously, so a hotkey pressed immediately at startup can
  still overlap that work. `HKS_GPU_PREWARM=0` skips the warmup and retains the
  renderer after first use. `HKS_PERSIST_GPU=0` disables both.
  `setup_parts_ms` times the background file walk and GPU prewarm separately.
  They can overlap. Their sum need not equal total startup time.
- `first_open_ms` measures the first call to `show()` through the first successful
  client present. `Reopen` covers subsequent openings. The daemon normally
  prewarms the GPU. The first buffer can still be transparent. Key delivery,
  physical display time and the rest of the animation fall outside this interval.
- `first_cycle_ms` lists the first sample of each recorded stage in cycle one.
  `Refresh` includes `Layout`, the time spent updating the renderer's UI state
  and text buffers. The default offscreen warmup also prepares the empty search
  layout. An unchanged logical size allows reuse on attachment.
- `Frame` includes acquisition, rendering, submission and presentation on the
  client thread. `Prepare` measures wall time from a successful acquire through
  command submission. `Present` may include waiting for the compositor.
  These stages overlap other timers and should never be summed blindly.
  `PresentInterval` covers consecutive animated submissions, with intervals over
  100 ms recorded under `PresentGap`. The corresponding callback metrics require
  `HKS_FRAME_CALLBACKS=1`. GPU timings require adapter timestamp support.
  The script pools individual samples across cycles before calculating percentiles.
- `surface_events` groups surface configurations by reason (initial creation,
  reattachment, scale, canvas, or an outdated acquisition). A successful
  `configure_outdated` allows one immediate retry. `outdated_recovered` counts
  successful immediate acquisitions and `outdated_deferred` counts a second
  Outdated in the same frame. Timeouts, occlusion and validation retries return
  to the event loop. Each acquire is timed separately from reconfiguration.
  A frame may now include two acquisitions. An acquisition without a present
  does not establish that a display refresh was missed.
- `outdated_before_first_present` counts reconfigurations before the first
  successful presentation of each opening. `ReopenWithOutdated` and
  `ReopenNoOutdated` split subsequent opens by this condition. Reconfigurations
  during the rest of the animation or dismissal cannot move an opening into
  the first group. Compare the group counts as well as their p95s.
- `cpu_percent` uses the daemon's user and system ticks, where 100% is one CPU
  core. `tick_percent` shows the resolution of this sample. Use longer idle
  periods when the result is below one tick.
- `active.cpu_ms_per_cycle` divides the daemon CPU time between each opening
  request and its hidden event by the number of cycles. `active.cpu_percent`
  uses the corresponding wall time. This includes the visible memory sample
  during cycle one. Pauses between cycles are excluded. Software rendering
  can consume multiple CPU cores.
- `pss_mib` apportions shared pages, while `rss_mib` counts them in full.
  On kernels exposing the breakdown, `pss_anon_mib`, `pss_file_mib` and
  `pss_shmem_mib` describe anonymous, file-backed and shared memory pages.
  `idle_pss_by_mapping_mib` groups per-mapping PSS from a separate idle
  read of Linux smaps if available. The labels use paths locally and expose
  only fixed categories. GPU device nodes and memfd mappings have their own
  groups. A library mapping may include copy-on-write pages.
  Rounding per mapping can underestimate the total. The groups overlap the
  previous breakdown and do not measure graphics memory.
  `gpu_mib` comes from the launcher's PID in NVIDIA's process list. It stays
  null when unavailable. Compare hidden values after warmup and at the end,
  including the open file descriptor count. A change alone cannot establish
  a leak. The report covers the launcher process only.
- CPU/GPU profiling adds work. Headless CI checks both editions under Sway
  with software Vulkan, using 100 cycles on pushes to `perf/*` branches and
  two elsewhere. Performance branches also run two cycles with GPU prewarming
  disabled and a separate Mesa shader cache. These checks enforce lifecycle
  correctness. Measure hardware performance on the desktop.

### Comparing queue waits with displayed frames

The isolated profiler requests Wayland `wp_presentation` feedback immediately
before each successful submission when the compositor supports it. A regular
launcher never binds this protocol. Set `HKS_PRESENTATION_FEEDBACK=0` for a
control run without the extra Wayland traffic. Keep scale, refresh rate, GPU
settings and workload fixed for comparisons.

- `presentation.longest_present` identifies the slowest client call by cycle,
  phase and one-based submission number. It includes preparation time for
  that same submission. The client counters above 16 and 33 ms include all
  submissions. These thresholds describe elapsed time only.
- With feedback enabled, `displayed` and `discarded` reflect terminal events
  from the compositor. `unconfirmed` counts submissions still lacking an answer
  at the end of the run. A discarded update can occur during unmapping.
- `display_intervals_ms` uses differences between compositor timestamps
  within each opening or closing animation. Confirmed discards can extend an
  interval. Missing reports, steady frames and transitions between phases or
  cycles break the sequence. A compositor may estimate the presentation time.
  The reported refresh period, if nonzero, is a prediction.
- `over_1_5_refresh_periods` counts intervals longer than 1.5 times the
  refresh period reported for the later submission. Its denominator is
  `intervals_with_refresh`. Both fields are absent if no positive refresh
  periods are reported. This flags uneven pacing without classifying every
  discard or extended interval as a dropped frame.
- Compare `longest_display_interval` with `longest_present` and the preceding
  and following intervals. A blocked client can have queued frames still
  reaching the display. This trace cannot attribute a stall to a specific
  driver or process. Missing protocol support preserves client measurements.
  No absolute timestamps or paths are saved in the JSON report.

## Launcher icon memory

The daemon warms the 32 px row bitmap for each application one at a time.
For large PNGs (at least 64 × 64 pixels worth of decoded RGBA and less than
half that size encoded), it keeps the original PNG bytes for other scales.
The warm path checks for a ready atlas bitmap before rebuilding any source.

A focused comparison against `b03ef7f` used 327 installed PNG files from
the hicolor and Adwaita application directories on one CPU core in release
mode. The table shows medians across three runs. All four pixel-buffer
checksums matched for 27, 32, 41 and 54 px.

| Operation | Baseline | Optimized |
| --- | ---: | ---: |
| Retained raster sources plus warm 32 px buffers | 12.86 MiB | 3.36 MiB |
| Read all 327 warm 32 px buffers and hash pixels | 0.482 ms | 0.482 ms |
| Return 40 cached color glyphs | 11.61 µs | 4.44 µs |
| First resize of all 327 to 27 px | 46.95 ms | 59.94 ms |

The extra decode affects previously unseen sizes and cache eviction. These
figures describe the fixture's image payload and CPU work. Desktop PSS also
includes the index, fonts, driver allocations and the rest of the daemon.

## On-disk file worker

Run the following manual tests with space for 100,000 empty files and 1,000
directories in the temporary filesystem. A child test process indexes that
directory as its home. The parent removes the fixture on return.

```bash
cargo test --locked --release --bin hks-shell file_worker_latency -- --ignored --nocapture
cargo test --locked --release --no-default-features --features launcher-only --bin hks-shell file_worker_latency -- --ignored --nocapture
```

The test submits 4,000 obsolete requests and a final unique filename while
the worker starts. It checks the returned name and measures common and
specific searches after indexing. Each series has a warmup and 51 timed
requests. The observer polls at 50 µs intervals. Results include queueing,
matching, metadata reads and delivery to the observer. They exclude UI
polling, layout and the next frame. The test also checks the order, stable
IDs and scores of repeated results.

## Repeating the file search benchmark

Run this opt-in benchmark on an idle machine with the release profile.

```sh
cargo test --locked --release --bin hks-shell file_index_latency -- --ignored --nocapture
```

The benchmark builds an in-memory index of 100,000 synthetic paths with Latin and Cyrillic names. It skips the home directory walk. Each case warms up once, then reports the median and p95 of 51 calls to the file provider. Result rows include metadata lookups for the synthetic paths, which normally miss. The timings exclude directory traversal, other search providers, text layout and presentation. CI checks the returned rows and ordering separately from this timing test.

## Measurements

The table shows the median of three run medians on one Linux x86-64 CPU core (Xeon Platinum 8573C, Rust 1.100.1, release). The baseline was `5984988` with the same workload adapted to its index constructor. Each baseline run alternated with an optimized run.

| Operation | Baseline | Optimized |
| --- | ---: | ---: |
| Browse first 80 files | 22.655 ms | 0.100 ms |
| Search for `a` | 2.306 ms | 0.995 ms |
| Search for `prj` | 1.970 ms | 0.711 ms |
| Search for `зам` | 1.913 ms | 0.720 ms |
| Filter by `.pdf` | 1.226 ms | 0.649 ms |
| Search for `re` in one indexed directory | 10.903 ms | 0.630 ms |
| File entries, strings, paths and browse order | 21.65 MiB | 12.38 MiB |

This table predates directory sharing. Memory totals use the entry storage and string allocations reported by the index. They exclude the directory set, allocator overhead and the remainder of the process. Set `HKS_MEMORY_PROFILE=1` to see separate file and directory counters for a real home directory.

The background indexer now selects the first 80 files in stable alphabetical order once. Browsing still refreshes file details. A byte mask rejects impossible matches before Unicode scoring. Collisions still go through the full matcher.

### Shared directory paths

The home index keeps one parent path per directory, shared with the directory
lookup table. A file keeps its original basename only when the lowercase UTF-8
key would lose information. Full paths are assembled for the winning rows.

A separate on-disk fixture contained 100,000 files in 8,764 directories with
repeated long paths. Five alternating release runs compared the previous
layout with shared directories. The sum of the four index byte counters fell
from 20.22 to 10.88 MiB. Median PSS of the isolated file-provider test process
went from 31.29 to 19.28 MiB. The same 12 queries produced identical result
checksums in all runs. Actual savings depend on path lengths, capitalization
and the number of files per directory. Measure the complete daemon separately.

### Compact file table

The index and explicit scope cache pool normalized search keys, extensions
and original Unix names. Each file stores byte ranges and a directory index.
Only result rows reconstruct paths. On the same size disk fixture in a new
set of five paired release runs, the four index counters fell from 10.88 to
7.20 MiB. Median isolated file-provider PSS went from 18.88 to 11.03 MiB.
Median index construction took 92.4 and 81.7 ms respectively. All 12 query
checksums matched in every pair. Individual search times varied. For example,
the median for `re` went from 1.357 to 1.025 ms, while `.pdf` went from
0.692 to 0.724 ms. These measurements exclude the renderer.

## Clipboard history

Run the release benchmark with synthetic text only.

```sh
cargo test --release --locked --bin hks-shell clipboard_history_latency -- --ignored --nocapture
```

The benchmark builds 50 log entries of 256 KiB each. The 12.5 MiB of
original text stays in history. Each result references that text, even if a
later clipboard update changes the order of the list. Unicode lowercase matching
uses reusable bounded scratch space for ordinary queries. Longer patterns expand
the buffer to twice the pattern size. A cross-block match uses its lowercased
byte position for ranking. The timing figures below predate Unicode matching.

In six paired release runs, the median search time for a match at the end of
each log fell from 3.71 to 0.69 ms. Searching for an absent term took 0.90
and 0.70 ms respectively. With two simultaneous result lists, additional
anonymous PSS fell from about 25 MiB to below the resolution of this test.
These figures cover an isolated search process. They exclude clipboard I/O,
GPU rendering and the cost of the history itself.

## Rendering and idle behavior

With 80 result icons, a 540 × 607 logical panel at scale 1.2 and eight vertical clip bands, the number of custom glyphs passed to Glyphon fell from 640 to 10. The CPU time to prepare that icon batch fell from 29.56 µs to 6.75 µs in a headless Mesa llvmpipe test. This measures a single preparation step. Full frame time, presentation intervals and GPU memory require a desktop session.

The hidden launcher's main loop uses a one-second maintenance timer. Wayland and IPC file descriptors stay armed for immediate wakeup. Visible caret and animation deadlines are unchanged. The launcher reloads its config on open and checks for changes while visible.

Clipboard history uses one persistent Wayland connection on a worker thread.
The worker has no idle timer. It requests plain text from the same regular
selection offer whose MIME list it checked. It ignores primary selection,
marked secrets, binary data and invalid UTF-8. A new selection cancels any
unfinished read. Transfers have a two-second deadline and a 1 MiB limit.

The UI takes the latest history snapshot when opening or during its existing
maintenance tick. Snapshots share the entry strings. `SlowClipboard` measures
the UI cost of applying the snapshot and any completed Ctrl+V request.
The private Sway check in CI offers text with a limited read count to verify
that an idle launcher leaves the next read available for an explicit paste.

For desktop comparisons, keep the same compositor, scale, frame scheduling options and driver. Use `HKS_PROFILE=1` and, on adapters with timestamp support, `HKS_GPU_PROFILE=1`. Compare opening, typing, scrolling, closing mid-scroll and reopening separately.

## Release-profile experiment

The default release profile remains unchanged until measurements justify a switch.
The opt-in `release-tuned` candidate uses ThinLTO and four codegen units.
Compare the same launcher-only source on the same machine and compositor:

```bash
bash scripts/compare_release_profiles.sh
```

This produces separate build times, binary sizes and profiler JSON reports.
The separate Release profile experiment workflow runs the comparison on a
headless Mesa runner. Its numbers are useful for regression checks, but they
are not a substitute for native NVIDIA/Niri measurements. Build times include
incremental cache effects; use a clean target directory for cold-build comparisons.

### First comparison (2026-12-15)

[Release profile experiment #1](https://github.com/HroftKopf/hks-shell/actions/runs/49456772198),
commit `1895120`, launcher-only, headless Sway/Mesa Vulkan, 20 open/close
cycles and a five-second idle sample per profile.

| Metric | release | release-tuned |
| --- | ---: | ---: |
| Build wall time | 128 s | 108 s |
| Binary size | 19,265,792 B | 17,930,072 B |
| Idle PSS | 172.82 MiB | 129.33 MiB |
| Daemon setup including indexing | 2249.394 ms | 283.623 ms |
| First open to client present | 3.930 ms | 3.714 ms |
| Reopen median | 4.318 ms | 5.377 ms |
| Reopen p95 | 7.223 ms | 7.792 ms |
| Display interval p95 | 16.2490 ms | 16.2491 ms |
| Idle CPU (five-second sample) | 0.000% | 0.200% |
| Reattachments | 20 | 20 |

Both profiles completed the workload. ThinLTO reduced binary size by 6.9%.
The observed idle PSS reduction of 25.2% and setup-time reduction are not
isolated compiler effects: the profiles were run sequentially on one runner
and may share driver/shader caches and other warmed state. Reopening was
slower in the tuned run; the display interval was essentially unchanged.

Decision: keep `release-tuned` opt-in. Repeat with isolated cold caches and
alternating profile order, including real NVIDIA/Niri measurements, before
changing the production release profile.
