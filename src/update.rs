//! Replace an installed, idle daemon in place. The service PID, cgroup and
//! listening socket stay live. Development binaries and profilers opt out.

use std::env;
use std::fs::{File, Metadata, OpenOptions};
use std::io::{self, Read};
use std::os::fd::AsRawFd;
use std::os::unix::fs::{MetadataExt, OpenOptionsExt};
use std::os::unix::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

use crate::ipc::Server;

pub const PROBE: &str = "--internal-handoff-version";
pub const VERSION: &str = "hks-shell-ipc-v1";
pub const RESUME: &str = "--internal-resume";

#[derive(Clone, Copy, PartialEq, Eq)]
struct Image(u64, u64);

fn identity(meta: &Metadata) -> Image {
    Image(meta.dev(), meta.ino())
}

pub struct Installation {
    path: PathBuf,
    running: Image,
    rejected: Option<Image>,
}

impl Installation {
    pub fn detect() -> Option<Self> {
        if crate::perf::scripted() {
            return None;
        }
        let home = PathBuf::from(env::var_os("HOME")?);
        let data = env::var_os("XDG_DATA_HOME")
            .filter(|value| !value.is_empty())
            .map(PathBuf::from)
            .unwrap_or_else(|| home.join(".local/share"));
        let path = env::current_exe().ok()?;
        let installed = [
            home.join(".local/bin/hks-shell"),
            data.join("hks-shell/hks-shell-bin"),
        ];
        if !installed
            .iter()
            .any(|target| target.canonicalize().is_ok_and(|p| p == path))
        {
            return None;
        }
        Some(Self {
            path,
            running: identity(&std::fs::metadata("/proc/self/exe").ok()?),
            rejected: None,
        })
    }

    /// Check once per idle tick. A failed install must not cause a retry loop.
    pub fn replacement(&mut self) -> Option<File> {
        let meta = self.path.symlink_metadata().ok()?;
        let id = identity(&meta);
        if id == self.running || self.rejected == Some(id) {
            return None;
        }
        self.rejected = Some(id);
        match verified_image(&self.path, id) {
            Ok(file) => Some(file),
            Err(error) => {
                log::warn!(
                    "ignoring incompatible replacement at {}: {error}",
                    self.path.display()
                );
                None
            }
        }
    }
}

fn executable(file: &File) -> Command {
    // Both the probe and exec must address the exact inode we verified, even
    // if a second installation wins the race with the first.
    Command::new(format!("/proc/self/fd/{}", file.as_raw_fd()))
}

fn verified_image(path: &Path, expected: Image) -> io::Result<File> {
    let file = OpenOptions::new()
        .read(true)
        .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK)
        .open(path)?;
    let meta = file.metadata()?;
    if identity(&meta) != expected
        || !meta.is_file()
        || meta.uid() != rustix::process::geteuid().as_raw()
        || meta.mode() & 0o6022 != 0
        || meta.mode() & 0o100 == 0
    {
        return Err(io::Error::other(
            "unexpected executable owner, permissions or inode",
        ));
    }
    // Older versions understand --edition and exit without touching IPC.
    check_protocol(executable(&file), Duration::from_secs(2))?;
    Ok(file)
}

fn check_protocol(mut command: Command, timeout: Duration) -> io::Result<()> {
    let mut child = command
        .args([PROBE, "--edition"])
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()?;
    let start = Instant::now();
    let status = loop {
        match child.try_wait() {
            Ok(Some(status)) => break status,
            Ok(None) if start.elapsed() < timeout => {
                std::thread::sleep(Duration::from_millis(10));
            }
            result => {
                let _ = child.kill();
                let _ = child.wait();
                return Err(result
                    .err()
                    .unwrap_or_else(|| io::ErrorKind::TimedOut.into()));
            }
        }
    };
    // Never block on an inherited pipe or buffer an unbounded response.
    let mut stdout = child.stdout.take().unwrap();
    rustix::fs::fcntl_setfl(&stdout, rustix::fs::OFlags::NONBLOCK)?;
    let mut reply = [0; 64];
    let len = stdout.read(&mut reply)?;
    if !status.success() || reply[..len].trim_ascii() != VERSION.as_bytes() {
        return Err(io::Error::other("unsupported daemon handoff"));
    }
    Ok(())
}

pub fn resume(file: File, server: &Server) -> io::Result<()> {
    let listener = server.handoff()?;
    let error = executable(&file)
        .arg0("hks-shell")
        .args([RESUME, "--daemon"])
        .args(crate::reap::pending())
        .stdin(Stdio::from(listener))
        .exec();
    // exec only returns on failure. Don't leave a listener on stdin.
    rustix::stdio::dup2_stdin(File::open("/dev/null")?)?;
    Err(error)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::fs::{PermissionsExt, symlink};

    #[test]
    fn terminates_a_stalled_probe() {
        let mut command = Command::new("/bin/sh");
        command.args(["-c", "exec sleep 30"]);
        let error = check_protocol(command, Duration::from_millis(50)).unwrap_err();
        assert_eq!(error.kind(), io::ErrorKind::TimedOut);
    }

    #[test]
    fn refuses_unsafe_or_incompatible_replacements() {
        let dir = env::temp_dir().join(format!("hks-upgrade-{}", std::process::id()));
        std::fs::create_dir(&dir).unwrap();
        let path = dir.join("app");
        std::fs::write(&path, "broken image").unwrap();
        let id = identity(&path.metadata().unwrap());
        assert!(verified_image(&path, id).is_err());
        let link = dir.join("link");
        symlink(&path, &link).unwrap();
        assert!(verified_image(&link, id).is_err());
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o777)).unwrap();
        assert!(verified_image(&path, id).is_err());
        std::fs::copy("/bin/true", &path).unwrap();
        assert!(verified_image(&path, id).is_err());
        std::fs::remove_dir_all(dir).unwrap();
    }
}
