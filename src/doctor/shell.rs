//! Optional Full Shell integrations. Only read state and query tool capabilities.
use super::{Report, probe::tool};
use crate::launch::executable_exists;
use std::env;
use std::os::unix::fs::FileTypeExt;

impl Report {
    pub(super) fn shell(&mut self) {
        self.notifications();
        self.sound();
        self.displays();
        self.version("swaybg", "Install swaybg to apply wallpapers");
        if !self.version_if_available("zenity") && !self.version_if_available("kdialog") {
            self.warn(
                "Wallpaper picker",
                "Install zenity or kdialog to choose a file",
            );
        }
        if tool(
            "gsettings",
            &["get", "org.gnome.desktop.interface", "color-scheme"],
        )
        .is_ok()
        {
            self.ok("gsettings", "Desktop color scheme readable");
        } else {
            self.warn(
                "gsettings",
                "Check GLib and the GNOME desktop schema for system theme sync",
            );
        }
    }

    fn version_if_available(&mut self, name: &str) -> bool {
        executable_exists(name.as_ref()) && self.version(name, "File picker unavailable")
    }

    fn notifications(&mut self) {
        if self.version(
            "python3",
            "Install Python 3.11+ for notifications and display settings",
        ) {
            if tool(
                "python3",
                &[
                    "-B",
                    "-P",
                    "-c",
                    "import sqlite3, tomllib; from gi.repository import Gio, GLib",
                ],
            )
            .is_ok()
            {
                self.ok(
                    "Python modules",
                    "tomllib, sqlite3, gi.repository.Gio and GLib",
                );
            } else {
                self.warn(
                    "Python modules",
                    "Check Python 3.11+, sqlite3 and PyGObject (python-gobject / python3-gi / python3-gobject)",
                );
            }
        }
        if crate::notifications::bridge_path().is_some_and(|p| p.is_file()) {
            self.ok("Notification bridge", "Found notification-bridge.py");
        } else {
            self.warn(
                "Notification bridge",
                "Reinstall with bash install.sh --full",
            );
        }
        if env::var_os("DBUS_SESSION_BUS_ADDRESS").is_some_and(|s| !s.is_empty())
            || env::var_os("XDG_RUNTIME_DIR").is_some_and(|p| {
                std::path::Path::new(&p)
                    .join("bus")
                    .metadata()
                    .is_ok_and(|m| m.file_type().is_socket())
            })
        {
            self.ok("D-Bus", "Session bus address or socket present");
        } else {
            self.warn("D-Bus", "No session bus detected for notifications");
        }
        self.version(
            "notify-send",
            "Install libnotify for the test notification button",
        );
    }

    fn sound(&mut self) {
        self.version("timeout", "Install coreutils for sound and Niri validation");
        if self.version(
            "pactl",
            "Install libpulse or pulseaudio-utils for the mixer",
        ) {
            match tool("pactl", &["-f", "json", "info"]) {
                Ok(s)
                    if serde_json::from_str::<serde_json::Value>(&s)
                        .is_ok_and(|v| v["server_name"].is_string()) =>
                {
                    self.ok("pactl -f json", "PulseAudio-compatible server responds")
                }
                Ok(_) => self.warn(
                    "pactl -f json",
                    "Invalid server JSON. Check your pactl version",
                ),
                Err(reason) => self.warn(
                    "pactl -f json",
                    &format!("Audio {reason}. Check pactl 16+ and PulseAudio or PipeWire-Pulse"),
                ),
            }
        }
        self.version("pacat", "Install PulseAudio utilities for alert playback");
        self.version(
            "parec",
            "Install PulseAudio utilities for the microphone meter",
        );
    }

    fn displays(&mut self) {
        let niri = self.version("niri", "Niri display controls require the niri command");
        if let Some(bin) = env::var_os("HKS_NIRI_BIN").filter(|p| !p.is_empty())
            && !executable_exists(&bin)
        {
            self.warn(
                "HKS_NIRI_BIN",
                "Configured Niri validator is not executable",
            );
        }
        let socket = env::var_os("NIRI_SOCKET")
            .is_some_and(|path| std::fs::metadata(path).is_ok_and(|m| m.file_type().is_socket()));
        if !socket {
            self.warn(
                "NIRI_SOCKET",
                "No Niri socket. Display controls require a Niri session",
            );
        } else if niri
            && tool("niri", &["msg", "--json", "outputs"]).is_ok_and(|s| {
                serde_json::from_str::<serde_json::Value>(&s).is_ok_and(|v| v.is_object())
            })
        {
            self.ok("NIRI_SOCKET", "Niri display query succeeded");
        } else {
            self.warn(
                "NIRI_SOCKET",
                "Socket present but niri msg could not query outputs",
            );
        }
    }
}
