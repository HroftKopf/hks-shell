# Launcher performance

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

Memory totals use the entry storage and string allocations reported by the index. They exclude the directory set, allocator overhead and the remainder of the process. Set `HKS_MEMORY_PROFILE=1` to see separate file and directory counters for a real home directory.

The background indexer now selects the first 80 files in stable alphabetical order once. Browsing still refreshes file details. A byte mask rejects impossible matches before Unicode scoring. Collisions still go through the full matcher.

## Rendering and idle behavior

With 80 result icons, a 540 × 607 logical panel at scale 1.2 and eight vertical clip bands, the number of custom glyphs passed to Glyphon fell from 640 to 10. The CPU time to prepare that icon batch fell from 29.56 µs to 6.75 µs in a headless Mesa llvmpipe test. This measures a single preparation step. Full frame time, presentation intervals and GPU memory require a desktop session.

The hidden launcher's main loop uses a one-second maintenance timer. Wayland and IPC file descriptors stay armed for immediate wakeup. Visible caret and animation deadlines are unchanged. The launcher reloads its config on open and checks for changes while visible. A single worker polls clipboard text once per second with one queued sample. A stalled selection owner can delay subsequent clipboard updates. The UI continues processing input, and the `SlowClipboard` diagnostic measures the UI work of applying completed samples.

For desktop comparisons, keep the same compositor, scale, frame scheduling options and driver. Use `HKS_PROFILE=1` and, on adapters with timestamp support, `HKS_GPU_PROFILE=1`. Compare opening, typing, scrolling, closing mid-scroll and reopening separately.
