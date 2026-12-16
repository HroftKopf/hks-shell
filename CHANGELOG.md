# Changelog

## 0.1.0 — 2026-12-17

First public release of hks-shell, with two installation editions.

### Launcher (both editions)

- Native Wayland application and file launcher with All, Apps, Files and
  Clipboard scopes, recent items, inline calculator and keyboard navigation.
- Background file indexing, optional explicit index roots and asynchronous
  clipboard matching with latest-query cancellation.
- Local in-memory clipboard history; 50 distinct plain-text entries of up to
  1 MiB, with privacy-hint filtering and bounded search representations.
- GPU-rendered glass, animated transitions, theme settings and native
  fractional-scale support.
- Resident daemon, desktop entry updates, application launch scopes,
  installer diagnostics and safe installed-binary replacement.

### Full Shell

- Native settings, display/wallpaper and sound controls, and a notification
  service with action activation token support where the compositor provides it.

### Compatibility and known limitations

- Linux/Wayland only; Niri is the reference compositor. Optional protocols
  affect glass and clipboard availability. Rust 1.97 is the checked floor.
- File indexing is bounded and intentionally skips nested mounts and symlinks;
  explicit roots and directory scopes are available.
- Enter during asynchronous search is queued for the current query, cancelled
  by deliberate interaction, and expires rather than launching a stale row.
- Rare desktop presentation/visibility failures remain under observation;
  the profiler now reports their diagnostic context.
- Two documented dependency advisories remain visible in CI.
- Large mixed-case Unicode clipboard histories can delay search results,
  although matching runs outside the UI thread and obsolete work is cancelled.
- If the notification bridge itself exits, restarting the launcher daemon
  may be necessary. The notification banner renderer is a separate process.
- The uninstaller preserves user data and requires the daemon to be stopped
  separately. Additional recovery improvements are scheduled for 0.1.1.
- The release checklist and independent review follow-up track evidence,
  manual checks and deferred maintenance:
  [release checklist](docs/release-0.1.0.md),
  [review follow-up](docs/review-2026-12-16.md).
