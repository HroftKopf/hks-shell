//! Exercise the real executable without accessing the host's session, PATH,
//! Wayland or user manager. All subprocesses are short-lived test fixtures.

use std::ffi::OsStr;
use std::fs;
use std::os::unix::ffi::OsStrExt;
use std::os::unix::fs::PermissionsExt;
use std::path::PathBuf;
use std::process::Command;
use std::time::{Duration, Instant};

struct Fixture(PathBuf);

impl Fixture {
    fn new(name: &str) -> Self {
        let path = std::env::temp_dir().join(format!("hks-launch-{}-{name}", std::process::id()));
        fs::create_dir(&path).unwrap();
        Self(path)
    }

    fn script(&self, name: &str, body: &str) {
        let path = self.0.join(name);
        fs::write(&path, format!("#!/bin/sh\nset -eu\n{body}\n")).unwrap();
        fs::set_permissions(path, fs::Permissions::from_mode(0o700)).unwrap();
    }

    fn launch(&self) -> Command {
        let mut cmd = Command::new(env!("CARGO_BIN_EXE_hks-shell"));
        cmd.env_clear()
            .env("PATH", &self.0)
            .env("WAYLAND_DISPLAY", "test-display")
            .current_dir(&self.0)
            .arg("--internal-launch")
            .arg("test app");
        cmd
    }

    fn read(&self, name: &str) -> Vec<u8> {
        let deadline = Instant::now() + Duration::from_secs(5);
        let path = self.0.join(name);
        while !path.exists() {
            assert!(Instant::now() < deadline, "timed out waiting for {name}");
            std::thread::sleep(Duration::from_millis(10));
        }
        fs::read(path).unwrap()
    }
}

impl Drop for Fixture {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

#[test]
fn scoped_exit_failure_never_relaunches_or_interprets_arguments() {
    let f = Fixture::new("scope");
    f.script(
        "systemd-run",
        r#"
        printf '%s\n' "$@" > runner
        while [ "$1" != -- ]; do shift; done
        shift
        export SCOPED=yes
        exec "$@"
    "#,
    );
    f.script(
        "test app",
        r#"
        printf '%s\n' "${SCOPED:-direct}" >> launches
        printf '%s\0' "$@" > args
        /bin/mv args done
        exit 42
    "#,
    );
    let status = f
        .launch()
        .args([
            "two words",
            "",
            "$HOME",
            "$(echo test)",
            "--settings",
            "--edition",
            "--doctor",
        ])
        .arg(OsStr::from_bytes(b"file-\xff"))
        .status()
        .unwrap();
    assert!(status.success());
    assert_eq!(
        f.read("done"),
        b"two words\0\0$HOME\0$(echo test)\0--settings\0--edition\0--doctor\0file-\xff\0"
    );
    assert_eq!(f.read("launches"), b"yes\n");
    assert!(
        f.read("runner")
            .starts_with(b"--user\n--scope\n--quiet\n--expand-environment=no\n--\n")
    );
}

#[test]
fn missing_runner_or_broken_user_bus_uses_a_new_session_once() {
    for name in ["absent", "broken"] {
        let f = Fixture::new(name);
        if name == "broken" {
            f.script("systemd-run", "echo attempted > runner\nexit 1");
        }
        f.script(
            "test app",
            r#"
            # The comm field in /proc/self/stat contains a space.
            read -r pid rest < /proc/self/stat
            set -- ${rest##*) }
            [ "$pid" = "$3" ] && [ "$pid" = "$4" ] || exit 3
            for fd in 0 1 2
            do
                [ /proc/$$/fd/$fd -ef /dev/null ] || exit 4
            done
            printf '%s\n' "$WAYLAND_DISPLAY" >> launches
        "#,
        );
        let output = f.launch().output().unwrap();
        assert!(output.status.success(), "{output:?}");
        assert_eq!(f.0.join("runner").exists(), name == "broken");
        assert_eq!(f.read("launches"), b"test-display\n");
    }
}

#[test]
fn stalled_setup_is_bounded_and_falls_back() {
    let f = Fixture::new("timeout");
    f.script("systemd-run", "exec /bin/sleep 15");
    f.script("test app", "echo fallback >> launches");
    let start = Instant::now();
    assert!(f.launch().status().unwrap().success());
    assert!(start.elapsed() < Duration::from_secs(10));
    assert_eq!(f.read("launches"), b"fallback\n");
}

#[test]
fn abandoned_scope_cannot_start_an_app() {
    let f = Fixture::new("cancelled");
    f.script("test app", "echo unexpected > launches");
    let output = Command::new(env!("CARGO_BIN_EXE_hks-shell"))
        .args(["--internal-scoped", "./test app"])
        .current_dir(&f.0)
        .output()
        .unwrap();
    assert!(!output.status.success());
    assert!(!f.0.join("launches").exists());
}

#[test]
fn exec_failure_is_reported_once_direct_and_scoped() {
    for scoped in [false, true] {
        let f = Fixture::new(if scoped { "scoped-err" } else { "direct-err" });
        if scoped {
            f.script(
                "systemd-run",
                r#"
                while [ "$1" != -- ]; do shift; done
                shift
                exec "$@"
            "#,
            );
        }
        let path = f.0.join("test app");
        fs::write(&path, "#!/nonexistent/hks-interpreter\n").unwrap();
        fs::set_permissions(&path, fs::Permissions::from_mode(0o700)).unwrap();
        let out = f.launch().output().unwrap();
        assert!(!out.status.success());
        assert_eq!(out.stdout, b"E");
    }
}

#[test]
fn rejection_after_go_never_falls_back_to_direct_execution() {
    let f = Fixture::new("after-go");
    f.script(
        "systemd-run",
        r#"
        printf R
        test "$(/bin/dd bs=1 count=1 2>/dev/null)" = G
        printf E
    "#,
    );
    f.script("test app", "echo duplicated > launches");
    let out = f.launch().output().unwrap();
    assert!(!out.status.success());
    assert_eq!(out.stdout, b"E");
    assert!(!f.0.join("launches").exists());
}

#[test]
fn an_unconfirmed_handoff_does_not_count_as_success_or_retry() {
    let f = Fixture::new("unconfirmed");
    f.script(
        "systemd-run",
        r#"
        printf R
        test "$(/bin/dd bs=1 count=1 2>/dev/null)" = G
        exec /bin/sleep 3
    "#,
    );
    f.script("test app", "echo duplicated > launches");
    let out = f.launch().output().unwrap();
    assert!(!out.status.success());
    assert_eq!(out.stdout, b"U");
    assert!(!f.0.join("launches").exists());
}
