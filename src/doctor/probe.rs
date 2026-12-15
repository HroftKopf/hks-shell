//! Run each diagnostic in a separate process group with bounded output and time.
//! A stalled Wayland socket or driver must not stall the installer.
use rustix::fs::{OFlags, fcntl_setfl};
use rustix::process::{Pid, Signal, kill_process_group};
use std::io::{self, Read};
use std::os::unix::process::CommandExt;
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

const OUTPUT_LIMIT: usize = 64 * 1024;

pub(super) fn run(command: &mut Command, limit: Duration) -> Result<String, &'static str> {
    let mut child = command
        .process_group(0)
        .env_remove("WAYLAND_SOCKET")
        .env("LC_ALL", "C")
        .stdin(Stdio::null())
        .stderr(Stdio::null())
        .stdout(Stdio::piped())
        .spawn()
        .map_err(|_| "could not start")?;
    let mut stdout = child.stdout.take().expect("piped stdout");
    let deadline = Instant::now() + limit;
    let mut bytes = Vec::new();
    let result = (|| {
        fcntl_setfl(&stdout, OFlags::NONBLOCK).map_err(|_| "pipe error")?;
        let mut status = None;
        let mut buf = [0; 8192];
        loop {
            if Instant::now() >= deadline {
                return Err("timed out");
            }
            match stdout.read(&mut buf) {
                Ok(n) if n > 0 => {
                    if bytes.len() + n > OUTPUT_LIMIT {
                        return Err("output too large");
                    }
                    bytes.extend_from_slice(&buf[..n]);
                    continue;
                }
                Err(e) if e.kind() == io::ErrorKind::Interrupted => continue,
                Err(e) if e.kind() != io::ErrorKind::WouldBlock => return Err("read failed"),
                _ => {}
            }
            if let Some(success) = status {
                return if success {
                    Ok(String::from_utf8_lossy(&bytes).into_owned())
                } else {
                    Err("probe failed")
                };
            }
            status = child
                .try_wait()
                .map_err(|_| "wait failed")?
                .map(|s| s.success());
            if status.is_none() {
                std::thread::sleep(Duration::from_millis(10));
            }
        }
    })();
    // Never signal a PID that has already been reaped.
    if result.is_err() && matches!(child.try_wait(), Ok(None)) {
        let _ = kill_process_group(Pid::from_child(&child), Signal::KILL);
        let _ = child.kill();
        let _ = child.wait();
    }
    result
}

pub(super) fn tool(name: &str, args: &[&str]) -> Result<String, &'static str> {
    if !crate::launch::executable_exists(name.as_ref()) {
        return Err("not found");
    }
    run(Command::new(name).args(args), Duration::from_secs(2))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn stalled_and_noisy_probes_are_bounded() {
        let start = Instant::now();
        assert_eq!(
            run(
                Command::new("/bin/sleep").arg("8"),
                Duration::from_millis(50)
            ),
            Err("timed out")
        );
        assert!(start.elapsed() < Duration::from_secs(3));
        assert_eq!(tool("/usr/bin/yes", &[]), Err("output too large"));
    }
}
