//! Child-process reaper.
//!
//! The launcher is a long-lived daemon that spawns detached children (launched
//! apps, `xdg-open`). `std::process::Child` does *not* `wait()` on drop, so
//! without reaping every launch would leave a zombie until the daemon exits.
//!
//! A single background thread owns all outstanding children and reaps them. It
//! blocks with zero cost while idle (nothing spawned) and, once it holds
//! children, wakes periodically to `try_wait` them — so one long-lived app can't
//! stall the reaping of shorter-lived siblings the way a serial `wait()` loop
//! would.

use std::process::Child;
use std::sync::OnceLock;
use std::sync::mpsc::{RecvTimeoutError, Sender, channel};
use std::time::Duration;

static REAPER: OnceLock<Sender<Child>> = OnceLock::new();

/// How often the reaper polls its outstanding children while it holds any.
const POLL: Duration = Duration::from_secs(2);

/// Hand a freshly spawned child to the reaper thread so it never becomes a
/// zombie. Cheap and non-blocking; starts the thread lazily on first use.
pub fn reap(child: Child) {
    let tx = REAPER.get_or_init(spawn_reaper);
    // If the reaper thread somehow went away, dropping the child is the best we
    // can do; a send error is not worth surfacing.
    let _ = tx.send(child);
}

fn spawn_reaper() -> Sender<Child> {
    let (tx, rx) = channel::<Child>();
    std::thread::Builder::new()
        .name("hks-reaper".into())
        .spawn(move || {
            let mut children: Vec<Child> = Vec::new();
            loop {
                // Block for a new child when idle (no CPU); poll on a timeout
                // while we still hold un-reaped children.
                let recv = if children.is_empty() {
                    rx.recv().map_err(|_| RecvTimeoutError::Disconnected)
                } else {
                    rx.recv_timeout(POLL)
                };
                match recv {
                    Ok(child) => children.push(child),
                    Err(RecvTimeoutError::Timeout) => {}
                    Err(RecvTimeoutError::Disconnected) => break,
                }
                // Drop everything that has already exited.
                children.retain_mut(|c| !matches!(c.try_wait(), Ok(Some(_))));
            }
        })
        .expect("failed to spawn the child reaper thread");
    tx
}
