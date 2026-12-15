//! Start a user application outside the shell's session and, where possible,
//! its systemd cgroup. The short-lived helper owns the entire handoff, even
//! when the Wayland process exits immediately after accepting the activation.

use std::env;
use std::ffi::{OsStr, OsString};
use std::io::{self, Read, Write};
use std::os::unix::process::CommandExt;
use std::path::Path;
use std::process::{Command, Stdio};

use rustix::event::{PollFd, PollFlags, Timespec, poll};

const LAUNCH: &str = "--internal-launch";
const SCOPED: &str = "--internal-scoped";

pub fn open(path: &Path) -> io::Result<()> {
    spawn(Command::new("xdg-open").arg(path))
}

pub fn application(
    program: &str,
    args: &[String],
    terminal: bool,
    working_dir: Option<&Path>,
) -> io::Result<()> {
    let mut command = if terminal {
        let mut term = terminal_command(env::var_os("TERMINAL"), executable_exists)?;
        term.arg(program);
        term
    } else {
        Command::new(program)
    };
    if let Some(dir) = working_dir {
        command.current_dir(dir);
    }
    spawn(command.args(args))
}

fn spawn(command: &Command) -> io::Result<()> {
    let program = Path::new(command.get_program());
    let resolved = command
        .get_current_dir()
        .filter(|_| program.is_relative() && program.as_os_str().as_encoded_bytes().contains(&b'/'))
        .map(|dir| dir.join(program));
    if !executable_exists(
        resolved
            .as_deref()
            .map_or(command.get_program(), Path::as_os_str),
    ) {
        return Err(io::Error::new(
            io::ErrorKind::NotFound,
            format!("cannot execute {}", command.get_program().to_string_lossy()),
        ));
    }
    // Use this running image even during an atomic installation update.
    let mut helper = Command::new("/proc/self/exe");
    if let Some(dir) = command.get_current_dir() {
        helper.current_dir(dir);
    }
    let child = helper
        .arg(LAUNCH)
        .arg(command.get_program())
        .args(command.get_args())
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .spawn()?;
    crate::reap::reap(child);
    Ok(())
}

/// Dispatch before interpreting any shell switches. The remaining arguments
/// belong to the application, including non-UTF-8 paths and e.g. "--settings".
pub fn run_helper() -> Option<io::Result<()>> {
    let mut args = env::args_os().skip(1);
    let mode = args.next()?;
    if mode != LAUNCH && mode != SCOPED {
        return None;
    }
    let Some(program) = args.next() else {
        return Some(Err(io::Error::other("missing launch command")));
    };
    Some(run(mode == SCOPED, Command::new(program).args(args)))
}

fn run(scoped: bool, command: &mut Command) -> io::Result<()> {
    if scoped {
        // Only a live parent can authorize this attempt. A late scope after
        // a timeout sees EOF and can never run a second copy.
        io::stdout().write_all(b"R")?;
        io::stdout().flush()?;
        let mut go = [0];
        io::stdin().read_exact(&mut go)?;
        if go != *b"G" {
            return Err(io::Error::other("cancelled scope"));
        }
    } else {
        rustix::process::setsid()?;
        if try_scope(command).is_ok() {
            return Ok(());
        }
    }
    // Strip shell-specific settings only at the final exec, so the helper
    // and systemd handoff can still use their own runtime environment.
    // The built-in settings window needs the same Nix runtime as its parent.
    let internal = command.get_program() == "/proc/self/exe"
        && command.get_args().eq([OsStr::new("--settings")]);
    for (key, _) in env::vars_os().filter(|_| !internal) {
        if key.as_encoded_bytes().starts_with(b"HKS_")
            || key == "LD_LIBRARY_PATH"
            || key == "WGPU_BACKEND"
        {
            command.env_remove(key);
        }
    }
    // Either replace the in-scope helper or run directly in the new session.
    // No application inherits the shell's pipes or controlling terminal.
    Err(command
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .exec())
}

fn try_scope(command: &Command) -> io::Result<()> {
    // A previous install can now be unlinked. The launch worker lives until
    // the in-scope helper is ready, so this procfs path remains executable.
    let exe = format!("/proc/{}/exe", std::process::id());
    let mut runner = Command::new("systemd-run");
    runner.args(["--user", "--scope", "--quiet"]);
    // Keep literal dollars in argv. Older systemd versions lack this switch,
    // so only request it for commands which actually need it.
    if std::iter::once(command.get_program())
        .chain(command.get_args())
        .any(|arg| arg.as_encoded_bytes().contains(&b'$'))
    {
        runner.arg("--expand-environment=no");
    }
    let mut child = runner
        .arg("--")
        .arg(exe)
        .arg(SCOPED)
        .arg(command.get_program())
        .args(command.get_args())
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()?;

    // A scope can return the application's own exit code. Decide on fallback
    // solely during setup, never from that exit code. After the go byte the
    // scope owns the app and our helper exits without waiting for it.
    let mut ready = child.stdout.take().unwrap();
    let mut go = child.stdin.take().unwrap();
    let mut fds = [PollFd::new(&ready, PollFlags::IN)];
    let timeout = Timespec {
        tv_sec: 2,
        tv_nsec: 0,
    };
    let mut byte = [0];
    if matches!(poll(&mut fds, Some(&timeout)), Ok(1))
        && ready.read_exact(&mut byte).is_ok()
        && byte == *b"R"
        && go.write_all(b"G").is_ok()
    {
        return Ok(());
    }
    drop(go);
    let _ = child.kill();
    let _ = child.wait();
    Err(io::Error::other("user scope unavailable"))
}

pub fn executable_exists(name: &OsStr) -> bool {
    use rustix::fs::{Access, access};

    let executable = |path: &Path| path.is_file() && access(path, Access::EXEC_OK).is_ok();
    let path = Path::new(name);
    if name.as_encoded_bytes().contains(&b'/') {
        return executable(path);
    }
    env::var_os("PATH")
        .is_some_and(|paths| env::split_paths(&paths).any(|dir| executable(&dir.join(path))))
}

fn terminal_command(
    preferred: Option<OsString>,
    available: impl Fn(&OsStr) -> bool,
) -> io::Result<Command> {
    // TERMINAL is a single executable name or path, never a shell expression.
    const CANDIDATES: &[&str] = &[
        "xdg-terminal-exec",
        "kitty",
        "foot",
        "alacritty",
        "wezterm",
        "ghostty",
        "konsole",
        "gnome-terminal",
        "kgx",
        "x-terminal-emulator",
        "xterm",
    ];
    let name = preferred
        .as_deref()
        .into_iter()
        .chain(CANDIDATES.iter().map(OsStr::new))
        .find(|name| !name.is_empty() && available(name))
        .ok_or_else(|| {
            io::Error::new(
                io::ErrorKind::NotFound,
                "Terminal=true requires a terminal emulator (set TERMINAL)",
            )
        })?;
    let mut command = Command::new(name);
    let flags: &[&str] = match Path::new(name).file_name().and_then(OsStr::to_str) {
        Some("xdg-terminal-exec" | "gnome-terminal" | "kgx" | "foot" | "footclient") => &["--"],
        Some("wezterm") => &["start", "--"],
        _ => &["-e"],
    };
    command.args(flags);
    Ok(command)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn terminal_preference_is_a_single_executable() {
        for (program, flags) in [
            ("/with spaces/kitty", &["-e"][..]),
            ("wezterm", &["start", "--"]),
            ("gnome-terminal", &["--"]),
            ("foot", &["--"]),
            ("alacritty", &["-e"]),
        ] {
            let cmd = terminal_command(Some(program.into()), |_| true).unwrap();
            assert_eq!(cmd.get_program(), program);
            assert!(cmd.get_args().eq(flags.iter().map(OsStr::new)));
        }
    }

    #[test]
    fn missing_preference_uses_xdg_then_available_emulator() {
        let cmd = terminal_command(Some("missing".into()), |name| name != "missing").unwrap();
        assert_eq!(cmd.get_program(), "xdg-terminal-exec");
        assert_eq!(cmd.get_args().collect::<Vec<_>>(), ["--"]);
        let cmd = terminal_command(None, |name| name == "kitty").unwrap();
        assert_eq!(cmd.get_program(), "kitty");
        let err = terminal_command(None, |_| false).unwrap_err();
        assert_eq!(err.kind(), io::ErrorKind::NotFound);
    }
}
