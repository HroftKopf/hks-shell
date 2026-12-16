# Settings structure

Wallpaper, Notifications and Sound are stabilized for the current phase: do not redesign their pages, change their controls, or replace their underlying functionality as part of unrelated settings work. Shared window chrome and bug fixes remain separate.

Sidebar groups, in display and keyboard order:

- Connectivity & power: Wi-Fi, Bluetooth, Network, Battery.
- Appearance: Appearance, Displays, Wallpaper.
- Shell: Desktop & Dock, Menu Bar, Launcher.
- Alerts: Sound, Notifications, Focus.
- System: General, Accessibility, Language, About.

General owns configuration and links to system information. Launcher owns search, launcher geometry, material, opacity and navigation. Appearance owns the system color scheme, not individual component options.

Next implementation phases: connectivity through NetworkManager / BlueZ; power through UPower; desktop/dock and menu bar when their actual features exist; accessibility and localization with real supported capabilities. No dummy toggles or unsupported settings should be presented as working. Displays persistence and arrangement editing remain follow-up work. Focus scheduling is a separate follow-up, not a rewrite of Notifications.

Mouse side buttons navigate Settings history like browser Back/Forward, using the same action as the header arrows. Both evdev SIDE/EXTRA and BACK/FORWARD are supported on button press; history does not wrap at either end. Navigation stays local to the Settings window and does not interrupt an active slider drag or modal wallpaper crop.

Settings history also accepts evdev keyboard Back/Forward and Alt+Left/Right when a mouse reports navigation as keyboard input. To diagnose missing events, launch the installed Settings binary with HKS_SETTINGS_INPUT_DEBUG=1. The log shows received button/key codes and whether a history move occurred. A compositor binding can consume a button before it reaches the application; no global bindings are changed.

The sidebar account and categories pass under the fixed glass search capsule on scroll. The search retains input priority; the region above its top is clipped. Right pane and the three stabilized pages retain their existing layouts.

The sidebar scrollbar supports left-button dragging (preserving the grab point), clicking its track to move the thumb, and wheel scrolling. Its hit area is wider than its visible thumb; scrolling remains bounded and the shared bottom padding is unchanged.

## Applying changes in Full Shell

Settings follows a `config.toml` symlink and atomically replaces the file
in its destination directory. The file and its directory must both be
writable. A broken or circular link is left untouched. For a read-only
configuration managed by Home Manager, edit the source configuration.
Notification preferences also reload when the linked file is replaced.

The shell saves the selected glass style immediately. A worker validates
the Niri profile while the window remains interactive. Material buttons
become available again when validation finishes. The glass and wallpaper
workers serialize edits to the same Niri configuration. A timeout or
failed validator leaves the current Niri profile in place.

After the new wallpaper starts and the configuration is committed, the
worker sends SIGTERM through a Linux pidfd for the old swaybg instance.
It checks the executable, user, arguments and Wayland session again before
signalling. If a handle is unavailable or the identity changes, the old
process is left alone and Settings reports that it could not confirm exit.
