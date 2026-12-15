//! Run the installed CLI entry point against a private, headless profile.
//! No tools, sockets or settings from the user's session are inherited.
use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::PathBuf;
use std::process::Command;

struct Profile(PathBuf);

impl Profile {
    fn new(name: &str) -> Self {
        let path = std::env::temp_dir().join(format!("hks-doctor-{}-{name}", std::process::id()));
        fs::create_dir(&path).unwrap();
        fs::set_permissions(&path, fs::Permissions::from_mode(0o700)).unwrap();
        Self(path)
    }

    fn script(&self, name: &str, body: &str) {
        let path = self.0.join(name);
        fs::write(&path, format!("#!/bin/sh\nset -eu\n{body}\n")).unwrap();
        fs::set_permissions(path, fs::Permissions::from_mode(0o700)).unwrap();
    }

    fn command(&self) -> Command {
        let mut cmd = Command::new(env!("CARGO_BIN_EXE_hks-shell"));
        cmd.current_dir(&self.0)
            .env_clear()
            .env("HOME", &self.0)
            .env("PATH", &self.0)
            .env("XDG_RUNTIME_DIR", &self.0)
            .env("TERMINAL", "fixture-terminal");
        cmd
    }

    fn doctor(&self) -> String {
        let out = self.command().arg("--doctor").output().unwrap();
        assert_eq!(out.status.code(), Some(1), "{out:?}");
        let report = String::from_utf8(out.stdout).unwrap();
        assert!(report.contains("[OK] XDG_RUNTIME_DIR"));
        assert!(report.contains("[FAIL] Wayland"));
        assert!(report.contains("Summary  failures="));
        assert!(!self.0.join("hks-shell.sock").exists());
        assert!(!self.0.join("hks-shell.lock").exists());
        report
    }
}

impl Drop for Profile {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

#[test]
fn headless_diagnostics_are_read_only_and_edition_aware() {
    let dir = Profile::new("headless");
    let file = dir.0.join(".config/hks-shell/config.toml");
    fs::create_dir_all(file.parent().unwrap()).unwrap();
    let invalid = "theme = 'secret-fixture-value\n";
    fs::write(&file, invalid).unwrap();
    dir.script("fixture-terminal", "echo launched > terminal-ran");
    dir.script("systemd-run", "echo legacy");
    dir.script("pactl", "echo garbage");
    dir.script("python3", "test \"$1\" = --version && echo fixture");
    let report = dir.doctor();
    assert!(report.contains("[WARN] Config"));
    assert!(!report.contains("secret-fixture-value"));
    assert_eq!(fs::read_to_string(file).unwrap(), invalid);
    assert!(report.contains("[WARN] --expand-environment"));
    assert!(report.contains("[OK] Terminal=true  fixture-terminal"));
    assert!(!dir.0.join("terminal-ran").exists());
    if cfg!(full_shell) {
        assert!(report.contains("edition=full"));
        assert!(report.contains("[WARN] Python modules"));
        assert!(report.contains("[WARN] pactl -f json"));
        assert!(report.contains("[WARN] NIRI_SOCKET"));
    } else {
        assert!(report.contains("edition=launcher"));
        for name in ["python3", "Notification bridge", "pactl", "NIRI_SOCKET"] {
            assert!(!report.contains(name));
        }
    }
}

#[test]
fn probes_real_capabilities_instead_of_trusting_versions() {
    let dir = Profile::new("capabilities");
    dir.script(
        "systemd-run",
        r#"test "$1" = --help && echo --expand-environment"#,
    );
    dir.script(
        "systemctl",
        r#"test "$*" = '--user show --property=Version --value' && echo 257"#,
    );
    dir.script(
        "pactl",
        r#"test "$*" = '-f json info' && echo '{"server_name":"fixture"}'"#,
    );
    dir.script("kdialog", "echo fixture");
    let report = dir.doctor();
    assert!(report.contains("[OK] Config"));
    assert!(!dir.0.join(".config/hks-shell").exists());
    assert!(report.contains("[OK] --expand-environment"));
    assert!(report.contains("[OK] User manager"));
    assert!(report.contains("[WARN] Terminal=true"));
    if cfg!(full_shell) {
        assert!(report.contains("[OK] pactl -f json"));
        assert!(report.contains("[OK] kdialog"));
        assert!(!report.contains("[WARN] Wallpaper picker"));
    }
}

#[cfg(full_shell)]
#[test]
fn settings_explains_a_missing_wayland_session() {
    let dir = Profile::new("settings");
    let out = dir.command().arg("--settings").output().unwrap();
    assert_eq!(out.status.code(), Some(1), "{out:?}");
    let log = String::from_utf8(out.stderr).unwrap();
    assert!(log.contains("event=wayland_failed"), "{log}");
    assert!(log.contains("--doctor"));
    assert!(!log.contains("panicked"));
}
