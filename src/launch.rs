//! Start a user application outside the shell's session and, where possible,
//! its systemd cgroup. The short-lived helper owns the entire handoff, even
//! when the Wayland process exits immediately after accepting the activation.

use std::env;
use std::ffi::{OsStr, OsString};
use std::io::{self, Read, Write};
use std::os::fd::AsFd;
use std::os::unix::process::CommandExt;
use std::path::Path;
use std::process::{ChildStdout, Command, Stdio};
use std::time::{Duration, Instant};

use rustix::event::{PollFd, PollFlags, Timespec, poll};

const LAUNCH: &str = "--internal-launch";
const SCOPED: &str = "--internal-scoped";
const UNCONFIRMED: &str = "Launch unconfirmed. Check whether the app opened.";

/// EOF means the helper replaced its image. A failed exec sends a single
/// byte. Never wait for the application's own exit status on the UI thread.
pub struct Pending {
    reply: ChildStdout,
    started: Instant,
}

impl Pending {
    pub fn poll(&mut self) -> Option<Result<(), &'static str>> {
        let mut fds = [PollFd::new(&self.reply, PollFlags::IN)];
        let zero = Timespec {
            tv_sec: 0,
            tv_nsec: 0,
        };
        match poll(&mut fds, Some(&zero)) {
            Ok(0) | Err(rustix::io::Errno::INTR)
                if self.started.elapsed() < Duration::from_secs(5) =>
            {
                None
            }
            Ok(1) => {
                let mut byte = [0];
                Some(match self.reply.read(&mut byte) {
                    Ok(0) => Ok(()),
                    Ok(1) if byte == *b"E" => {
                        Err("Launch failed. Check the executable and its interpreter.")
                    }
                    _ => Err(UNCONFIRMED),
                })
            }
            _ => Some(Err(UNCONFIRMED)),
        }
    }
}

pub fn open(path: &Path) -> Result<Pending, &'static str> {
    if !executable_exists(OsStr::new("xdg-open")) {
        return Err("Cannot open file. Install xdg-utils (xdg-open).");
    }
    spawn(Command::new("xdg-open").arg(path))
}

fn available(program: &OsStr, working_dir: Option<&Path>) -> bool {
    let path = Path::new(program);
    if path.is_relative()
        && program.as_encoded_bytes().contains(&b'/')
        && let Some(base) = working_dir
    {
        return executable_exists(base.join(path).as_os_str());
    }
    executable_exists(program)
}

pub fn application(
    program: &str,
    args: &[String],
    terminal: bool,
    working_dir: Option<&Path>,
) -> Result<Pending, &'static str> {
    if let Some(dir) = working_dir
        && (!dir.is_dir() || rustix::fs::access(dir, rustix::fs::Access::EXEC_OK).is_err())
    {
        return Err("Launch failed. Check the working directory (Path).");
    }
    // A terminal can start successfully even when its payload is missing.
    if !available(program.as_ref(), working_dir) {
        return Err("Launch failed. Program missing or not executable.");
    }
    let mut command = if terminal {
        let mut term =
            preferred_terminal().map_err(|_| "No terminal. Install one or set TERMINAL.")?;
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

fn spawn(command: &Command) -> Result<Pending, &'static str> {
    // Use this running image even during an atomic installation update.
    let mut helper = Command::new("/proc/self/exe");
    if let Some(dir) = command.get_current_dir() {
        helper.current_dir(dir);
    }
    let mut child = helper
        .arg(LAUNCH)
        .arg(command.get_program())
        .args(command.get_args())
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .spawn()
        .map_err(|_| "Could not start launch helper. Check permissions.")?;
    let reply = child.stdout.take().expect("piped launch status");
    crate::reap::reap(child);
    Ok(Pending {
        reply,
        started: Instant::now(),
    })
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
    // The failed-exec path may already have redirected stdout to /dev/null.
    // The duplicate is close-on-exec and never reaches the application.
    let mut status = match io::stdout().as_fd().try_clone_to_owned() {
        Ok(fd) => std::fs::File::from(fd),
        Err(e) => {
            let _ = io::stdout().write_all(b"E");
            return Some(Err(e));
        }
    };
    let result = run(mode == SCOPED, Command::new(program).args(args));
    if let Err(error) = &result {
        let code = if error.kind() == io::ErrorKind::TimedOut {
            b"U"
        } else {
            b"E"
        };
        let _ = status.write_all(code);
    }
    Some(result)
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
        match try_scope(command) {
            Ok(Scope::Launched) => return Ok(()),
            Ok(Scope::ExecFailed) => return Err(io::Error::other("scoped exec failed")),
            Ok(Scope::Unconfirmed) => return Err(io::ErrorKind::TimedOut.into()),
            Err(_) => {} // Scope setup failed before ownership transferred.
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

enum Scope {
    Launched,
    ExecFailed,
    Unconfirmed,
}

fn try_scope(command: &Command) -> io::Result<Scope> {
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
    // scope owns the app. Only the exec acknowledgement matters.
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
        // Past this point fallback is forbidden, even on an execution error.
        // Some systemd wrappers keep stdout open. Bound the acknowledgement
        // wait independently of the already successful scope handoff.
        let mut fds = [PollFd::new(&ready, PollFlags::IN)];
        if !matches!(poll(&mut fds, Some(&timeout)), Ok(1)) {
            return Ok(Scope::Unconfirmed);
        }
        return Ok(match ready.read(&mut byte) {
            Ok(0) => Scope::Launched,
            Ok(1) if byte == *b"E" => Scope::ExecFailed,
            _ => Scope::Unconfirmed,
        });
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

pub(crate) fn preferred_terminal() -> io::Result<Command> {
    terminal_command(env::var_os("TERMINAL"), executable_exists)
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

    #[test]
    fn checks_terminal_payload_and_desktop_working_directory() {
        let missing = "/nonexistent/hks-no-such-entry";
        assert!(
            application(missing, &[], true, None)
                .err()
                .unwrap()
                .contains("executable")
        );
        assert!(
            application("/bin/sh", &[], false, Some(Path::new(missing)))
                .err()
                .unwrap()
                .contains("Path")
        );
        assert!(available("./sh".as_ref(), Some(Path::new("/bin"))));
        assert!(!available("./missing".as_ref(), Some(Path::new("/bin"))));
    }
}
