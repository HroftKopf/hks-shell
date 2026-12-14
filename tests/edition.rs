use std::process::{Command, Output};

fn run_headless(flag: &str) -> Output {
    // Hide the desktop session and user configuration from the child process.
    Command::new(env!("CARGO_BIN_EXE_hks-shell"))
        .env_clear()
        .arg(flag)
        .output()
        .expect("run the built hks-shell binary")
}

#[test]
fn reports_edition_without_wayland() {
    let output = run_headless("--edition");
    let expected = if cfg!(feature = "launcher-only") {
        "launcher\n"
    } else {
        "full\n"
    };
    assert!(output.status.success(), "{output:?}");
    assert_eq!(output.stdout, expected.as_bytes());
}

#[cfg(feature = "launcher-only")]
#[test]
fn launcher_rejects_shell_entry_points_before_startup() {
    for flag in [
        "--settings",
        "--notification-center",
        "--notification-view",
        "--glass-lab",
        "--glass-lab-flat",
        "--glass-lab-scene",
        "--scene-preview",
    ] {
        let output = run_headless(flag);
        assert_eq!(output.status.code(), Some(2), "{flag}: {output:?}");
        assert!(
            String::from_utf8_lossy(&output.stderr).contains("Full Shell"),
            "{flag}: {output:?}"
        );
    }
}

#[cfg(not(any(feature = "launcher-only", feature = "lab")))]
#[test]
fn full_rejects_lab_before_startup() {
    for flag in [
        "--glass-lab",
        "--glass-lab-flat",
        "--glass-lab-scene",
        "--scene-preview",
    ] {
        let output = run_headless(flag);
        assert_eq!(output.status.code(), Some(2), "{flag}: {output:?}");
        assert!(
            String::from_utf8_lossy(&output.stderr).contains("--features lab"),
            "{flag}: {output:?}"
        );
    }
}
