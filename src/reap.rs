//! A single background thread reaps detached children without blocking the
//! Wayland loop. Keep only the PIDs so a daemon exec can resume waiting for
//! still-running direct launches, including apps started without systemd.

use rustix::process::{Pid, WaitOptions, waitpid};
use std::process::Child;
use std::sync::{Condvar, Mutex, Once};
use std::time::Duration;

static START: Once = Once::new();
static CHILDREN: Mutex<Vec<Pid>> = Mutex::new(Vec::new());
static WAKE: Condvar = Condvar::new();
const POLL: Duration = Duration::from_secs(2);

pub fn reap(child: Child) {
    track(Pid::from_child(&child));
}

fn track(pid: Pid) {
    START.call_once(|| {
        std::thread::Builder::new()
            .name("hks-reaper".into())
            .spawn(reap_loop)
            .expect("failed to spawn the child reaper thread");
    });
    let mut children = CHILDREN.lock().unwrap();
    children.push(pid);
    WAKE.notify_one();
}

fn running(pid: Pid) -> bool {
    // Only wait on this specific direct child. Other components own their
    // own subprocesses and must be able to collect their exit status.
    matches!(
        waitpid(Some(pid), WaitOptions::NOHANG),
        Ok(None) | Err(rustix::io::Errno::INTR)
    )
}

fn reap_loop() {
    let mut children = CHILDREN.lock().unwrap();
    loop {
        children.retain(|pid| running(*pid));
        children = if children.is_empty() {
            WAKE.wait(children).unwrap()
        } else {
            WAKE.wait_timeout(children, POLL).unwrap().0
        };
    }
}

pub fn pending() -> Vec<String> {
    CHILDREN
        .lock()
        .unwrap()
        .iter()
        .map(|pid| pid.as_raw_pid().to_string())
        .collect()
}

pub fn resume(ids: impl Iterator<Item = String>) {
    for id in ids {
        if let Ok(value) = id.parse::<i32>()
            && value > 0
            && let Some(pid) = Pid::from_raw(value)
            && running(pid)
        {
            track(pid);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::process::{Command, Stdio};

    #[test]
    fn resumes_waiting_for_a_live_child_only() {
        let mut child = Command::new("/bin/cat")
            .stdin(Stdio::piped())
            .spawn()
            .unwrap();
        let id = child.id().to_string();
        resume(["-1".into(), "0".into(), "invalid".into(), id.clone()].into_iter());
        assert_eq!(pending(), [id]);
        drop(child.stdin.take());
        let deadline = std::time::Instant::now() + POLL * 3;
        while !pending().is_empty() {
            assert!(std::time::Instant::now() < deadline);
            WAKE.notify_one();
            std::thread::sleep(Duration::from_millis(10));
        }
        assert_eq!(child.wait().unwrap_err().raw_os_error(), Some(libc::ECHILD));
    }
}
