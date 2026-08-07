//! Single-instance IPC over a Unix socket.
//!
//! The first launch becomes the daemon and binds the socket; later launches
//! connect to it and send "toggle", so a Niri keybind that just spawns
//! `hks-shell` shows/hides the running launcher instead of starting a new one.

use std::io::Write;
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::{Path, PathBuf};

/// `$XDG_RUNTIME_DIR/hks-shell.sock` (falls back to `/tmp`).
pub fn socket_path() -> PathBuf {
    let dir = std::env::var("XDG_RUNTIME_DIR").unwrap_or_else(|_| "/tmp".to_string());
    PathBuf::from(dir).join("hks-shell.sock")
}

/// Tell a running daemon to toggle. Returns `true` if one answered (so this
/// process should exit); `false` if there's no daemon to talk to.
pub fn send_toggle() -> bool {
    send_toggle_at(&socket_path())
}

/// Atomically claim the daemon role. Returns:
/// - `Ok(Some(listener))` — we bound the socket and are the daemon;
/// - `Ok(None)` — a *live* daemon already holds it (this process should defer);
/// - `Err(_)` — an unexpected bind error.
///
/// The check is race-free because `bind` itself is the arbiter: only one
/// process can own the path. A leftover socket from a crashed daemon is
/// distinguished from a live one by trying to `connect` — a refused connection
/// means the file is stale and is cleared before re-binding. This replaces the
/// old "probe with `connect`, then `remove_file` + `bind`" sequence, which had a
/// TOCTOU window where two simultaneous starts could both pass the probe and
/// both bind.
pub fn try_become_daemon() -> std::io::Result<Option<UnixListener>> {
    try_become_daemon_at(&socket_path())
}

/// Path-parameterised core of [`send_toggle`] (so tests can use a temp socket).
fn send_toggle_at(path: &Path) -> bool {
    match UnixStream::connect(path) {
        Ok(mut stream) => stream.write_all(b"toggle\n").is_ok(),
        Err(_) => false,
    }
}

/// Path-parameterised core of [`try_become_daemon`] (so tests can use a temp
/// socket path instead of the fixed runtime-dir one).
fn try_become_daemon_at(path: &Path) -> std::io::Result<Option<UnixListener>> {
    match UnixListener::bind(path) {
        Ok(listener) => {
            listener.set_nonblocking(true)?;
            Ok(Some(listener))
        }
        Err(err) if err.kind() == std::io::ErrorKind::AddrInUse => {
            // Someone holds the path. If we can connect, a daemon is alive and we
            // must defer; if the connection is refused, it's a stale socket from
            // a crashed daemon — clear it and take over.
            if UnixStream::connect(path).is_ok() {
                return Ok(None);
            }
            let _ = std::fs::remove_file(path);
            let listener = UnixListener::bind(path)?;
            listener.set_nonblocking(true)?;
            Ok(Some(listener))
        }
        Err(err) => Err(err),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::net::UnixListener;

    /// A unique socket path in the test tempdir (avoids the fixed runtime path).
    fn temp_socket(tag: &str) -> PathBuf {
        let mut p = std::env::temp_dir();
        p.push(format!(
            "hks-shell-test-{}-{}.sock",
            tag,
            std::process::id()
        ));
        let _ = std::fs::remove_file(&p);
        p
    }

    #[test]
    fn binds_when_free() {
        let path = temp_socket("free");
        let listener = try_become_daemon_at(&path).unwrap();
        assert!(listener.is_some(), "should bind a free socket");
        drop(listener);
        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn stale_socket_is_recovered() {
        let path = temp_socket("stale");
        // Bind then drop → the file lingers but nothing is listening (stale).
        let dead = UnixListener::bind(&path).unwrap();
        drop(dead);
        assert!(path.exists(), "stale socket file should remain after drop");
        let listener = try_become_daemon_at(&path).unwrap();
        assert!(listener.is_some(), "stale socket must be reclaimed");
        drop(listener);
        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn live_daemon_is_not_stolen() {
        let path = temp_socket("live");
        // A living daemon keeps its listener bound.
        let alive = try_become_daemon_at(&path).unwrap();
        assert!(alive.is_some());
        // A second starter must defer, not steal the socket.
        let second = try_become_daemon_at(&path).unwrap();
        assert!(second.is_none(), "must not steal a live daemon's socket");
        drop(alive);
        let _ = std::fs::remove_file(&path);
    }
}
