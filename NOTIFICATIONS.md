# Notification banners (first implementation)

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
by ID, close signals, timeout, three visible cards, queued notifications,
suppress-sound, current alert sound configuration, opening/closing fade,
fractional scale and backdrop blur when compositor support is available.

Settings → Notifications contains global enable and sound switches (saved in
config.toml and read without restarting the daemon). Python 3.11+ is required.

Not yet implemented: notification history/center, per-app settings, Focus/DND,
inline image-data hints, rich markup, and per-card transitions for a live stack.
The renderer is created when notifications arrive and exits when the stack
empties; GPU startup latency and memory need measurement on real Wayland.
