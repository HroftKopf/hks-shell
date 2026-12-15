//! Read-only checks for the installed edition. Do not initialize App or its workers.
mod probe;
mod session;
#[cfg(full_shell)]
mod shell;

use crate::launch::executable_exists;
use std::ffi::OsStr;
use std::io::{self, Read};
use std::os::unix::fs::OpenOptionsExt;
use std::path::Path;
use std::process::Command;
use std::time::Duration;

pub(crate) const EDITION: &str = if cfg!(full_shell) { "full" } else { "launcher" };

pub(crate) fn command(flag: Option<&OsStr>) -> Option<i32> {
    match flag?.to_str()? {
        "--doctor" => Some(check()),
        "--internal-doctor-wayland" => Some(session::wayland()),
        "--internal-doctor-gpu" => Some(session::gpu()),
        _ => None,
    }
}

#[derive(Default)]
struct Report {
    failures: usize,
    warnings: usize,
}

impl Report {
    fn ok(&self, name: &str, details: &str) {
        println!("[OK] {name}  {details}");
    }

    fn warn(&mut self, name: &str, advice: &str) {
        self.warnings += 1;
        println!("[WARN] {name}  {advice}");
    }

    fn fail(&mut self, name: &str, advice: &str) {
        self.failures += 1;
        println!("[FAIL] {name}  {advice}");
    }

    fn version(&mut self, name: &str, advice: &str) -> bool {
        if !executable_exists(OsStr::new(name)) {
            self.warn(name, advice);
            return false;
        }
        let version = probe::tool(name, &["--version"]);
        match version {
            Ok(output) => self.ok(name, &first_line(&output)),
            Err("timed out") => self.warn(name, "Version check timed out"),
            Err(_) => self.ok(name, "Found, version unavailable"),
        }
        true
    }

    fn child(flag: &str, timeout: u64) -> Result<String, &'static str> {
        probe::run(
            Command::new("/proc/self/exe").arg(flag),
            Duration::from_secs(timeout),
        )
    }
}

// Limit terminal output from version strings, including control characters.
fn first_line(output: &str) -> String {
    let line: String = output
        .lines()
        .next()
        .unwrap_or("")
        .chars()
        .filter(|ch| !ch.is_control())
        .take(100)
        .collect();
    if line.trim().is_empty() {
        "Found, version unavailable".into()
    } else {
        line
    }
}

// Do not block the installer on a FIFO or read an unbounded config.
fn read_config(path: &Path) -> io::Result<String> {
    const MAX: u64 = 1024 * 1024;
    let file = std::fs::File::options()
        .read(true)
        .custom_flags(rustix::fs::OFlags::NONBLOCK.bits() as i32)
        .open(path)?;
    if !file.metadata()?.is_file() {
        return Err(io::Error::other("expected a regular file"));
    }
    let mut text = String::new();
    if file.take(MAX + 1).read_to_string(&mut text)? as u64 > MAX {
        return Err(io::Error::new(
            io::ErrorKind::FileTooLarge,
            "config exceeds 1 MiB",
        ));
    }
    Ok(text)
}

fn check() -> i32 {
    println!("hks-shell {}  edition={EDITION}", env!("CARGO_PKG_VERSION"));
    let mut report = Report::default();
    report.configuration();
    report.session();
    report.launcher();
    #[cfg(full_shell)]
    report.shell();
    println!(
        "Summary  failures={} warnings={}",
        report.failures, report.warnings
    );
    i32::from(report.failures > 0)
}

impl Report {
    fn configuration(&mut self) {
        let Some(path) = crate::config::path() else {
            self.warn(
                "Config",
                "Set HOME or XDG_CONFIG_HOME to use saved settings",
            );
            return;
        };
        match read_config(&path) {
            Ok(text) => {
                let mut unknown = false;
                let parsed: Result<crate::config::Config, _> =
                    serde_ignored::deserialize(toml::Deserializer::new(&text), |_| unknown = true);
                match parsed {
                    Err(e) => {
                        let line = e.span().map(|r| {
                            text.as_bytes()[..r.start.min(text.len())]
                                .iter()
                                .filter(|&&b| b == b'\n')
                                .count()
                                + 1
                        });
                        let at = line.map(|n| format!(" near line {n}")).unwrap_or_default();
                        self.warn(
                            "Config",
                            &format!("Invalid config.toml{at}. Check syntax and value types"),
                        );
                    }
                    Ok(_) if unknown => self.warn(
                        "Config",
                        "Unknown keys in config.toml. Other settings remain usable",
                    ),
                    Ok(_) => self.ok("Config", "Valid config.toml"),
                }
            }
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
                self.ok("Config", "No config.toml, using defaults")
            }
            Err(e) if e.kind() == io::ErrorKind::FileTooLarge => {
                self.warn("Config", "Skipped config.toml larger than 1 MiB")
            }
            Err(_) => self.warn("Config", "Check that config.toml is a readable UTF-8 file"),
        }
    }

    fn launcher(&mut self) {
        self.version("xdg-open", "Install xdg-utils to open files");
        match crate::launch::preferred_terminal() {
            Ok(cmd) => {
                let name = Path::new(cmd.get_program())
                    .file_name()
                    .unwrap_or_default()
                    .to_string_lossy();
                self.ok("Terminal=true", &first_line(&name));
            }
            Err(_) => self.warn(
                "Terminal=true",
                "Install a terminal emulator or set TERMINAL to an executable",
            ),
        }
        if self.version(
            "systemd-run",
            "Optional. Applications can launch directly in a new session",
        ) {
            match probe::tool("systemd-run", &["--help"]) {
                Ok(help) if help.contains("--expand-environment") => {
                    self.ok("--expand-environment", "Literal dollar arguments supported")
                }
                _ => self.warn(
                    "--expand-environment",
                    "Commands with literal dollars may need direct launch",
                ),
            }
            if executable_exists(OsStr::new("systemctl"))
                && probe::tool(
                    "systemctl",
                    &["--user", "show", "--property=Version", "--value"],
                )
                .is_ok_and(|s| !s.trim().is_empty())
            {
                self.ok("User manager", "systemd --user responds");
            } else {
                self.warn(
                    "User manager",
                    "Cannot verify systemd --user. Direct launch remains available",
                );
            }
        }
    }
}
