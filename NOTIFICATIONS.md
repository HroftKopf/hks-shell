# Notifications

The existing hks-shell launcher daemon starts an optional Python 3 / Gio bridge
for the standard session-bus org.freedesktop.Notifications interface. It does
not replace an existing daemon. The bridge handles protocol/lifetime; the Rust
binary renders a separate, keyboard-noninteractive Wayland overlay using the
existing wgpu GroupRenderer. No Python GUI or extra Cargo dependencies.

Arch: sudo pacman -S --needed python-gobject libnotify
Debian: sudo apt install python3-gi libnotify-bin
Fedora: sudo dnf install python3-gobject libnotify

Install using the usual install.sh, restart the hks-shell launcher daemon,
and run notify-send "hks-shell" "Notification test". If another notification
daemon owns the name, stop it explicitly before restarting hks-shell.

Supported: text, app icons, default action, up to three action buttons, replace
by ID, close signals, timeout, one to three visible cards (newest retained),
suppress-sound, current alert sound configuration, independent opening (180 ms),
closing (120 ms), stack reflow (160 ms) and hover (80 ms) animations,
fractional scale and contour-scoped backdrop blur when supported.

Settings → Notifications contains global and per-application policies plus a
local history center. Python 3.11+ is required. Focus also exposes Do Not Disturb.

Not yet implemented: scheduled Focus profiles, inline image-data hints,
rich markup, history grouping and replay of expired actions.
The renderer is created when notifications arrive and exits when the stack
empties; GPU startup latency and memory need measurement on real Wayland.

## Appearance

The banner material and motion are inspired by Apple's Human Interface Guidelines:
https://developer.apple.com/design/human-interface-guidelines/notifications
https://developer.apple.com/design/human-interface-guidelines/materials
https://developer.apple.com/design/human-interface-guidelines/motion
The numerical timings and geometry are original approximations, not measured macOS constants.
Set `[notifications] reduce_motion = true` to remove sliding; the existing
`[glass] reduce_transparency = true` uses the more opaque material. Without
compositor blur the material falls back to a denser fill for legibility.
If Niri applies a generic layer shadow or rectangular blur, use the notification
namespace rule in the installed niri.kdl fragment. The installer does not modify
user compositor configuration.


## Notification preferences and history

Global settings include banner position, default timeout (only when the app
requests the server default), maximum visible banners, sound, text previews,
Do Not Disturb, history and reduced motion. Per-app policies apply to a merged catalog of visible XDG desktop entries,
Niri windows, previously observed notifications and configured applications.
Desktop IDs and unambiguous exact aliases connect the catalog to D-Bus senders;
existing legacy policy keys are retained when possible.
Do Not Disturb and disabled banners suppress popups but can retain history;
disabled applications do not retain message history. Transient notifications
are not stored. History is local, unencrypted, limited to 100 entries; the
app registry is limited to 128 entries. Both persist under XDG_STATE_HOME
(default ~/.local/state/hks-shell), with owner-only files.

Open the local notification center with `hks-shell --notification-center`.
The history tab shows up to 100 stored messages and supports Clear all while
the daemon is running. It does not replay expired D-Bus actions. Clicking the
position, timeout and count buttons cycles their values. Changes to policies
are read by the daemon without restart after upgrading both binary and bridge.

Show message previews controls banner title/body visibility, not local history.
Disable Keep history to stop storing future messages; Clear all removes existing history.

When the visible limit is reached, a new banner immediately replaces the oldest
active banner. The older notification remains in History if permitted by its
history policy. There is no hidden banner backlog; evicted banners do not return.

Top-corner stacks grow downward; bottom-corner stacks grow upward. Entrance,
exit and reflow motion are mirrored vertically for bottom anchors. Blur and
pointer hit regions follow the same animated card geometry.

Applications has its own search field. The bridge refreshes installed apps in
a background worker when GIO reports a change. On Niri it subscribes to
`EventStream` through `NIRI_SOCKET`. Only window IDs and application IDs are
retained. A disconnect clears running entries and triggers a reconnect with
backoff. Installed, configured and previously seen apps remain available.

The bridge watches the configuration and history-clear request using GIO.
It arms a one-shot timer for the next banner expiry or renderer retry. With
working monitors and no outstanding deadlines it has no periodic tick.
Installed and running entries do not consume the 128-entry observed-app history
limit. Settings controls only notifications received through the standard D-Bus
interface, not in-game or app-internal popups.

### Notification image hints

The bridge supports `image-path` and the standard RGB/RGBA `image-data` tuple.
Raw images are validated (8-bit, up to 1024×1024, at most 4 MiB), reduced to
128 px thumbnails, and kept in a private temporary directory while banners are
active. The cache is capped at 64 distinct images per active banner session;
if it is full or the image is invalid, the application icon is used instead.
Raw images are not stored in notification history.
