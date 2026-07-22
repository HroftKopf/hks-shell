//! Single-instance IPC over a Unix socket.
//!
//! The first launch becomes the daemon and binds the socket; later launches
//! connect to it and send "toggle", so a Niri keybind that just spawns
//! `hks-shell` shows/hides the running launcher instead of starting a new one.

use std::io::Write;
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::PathBuf;

/// `$XDG_RUNTIME_DIR/hks-shell.sock` (falls back to `/tmp`).
pub fn socket_path() -> PathBuf {
    let dir = std::env::var("XDG_RUNTIME_DIR").unwrap_or_else(|_| "/tmp".to_string());
    PathBuf::from(dir).join("hks-shell.sock")
}

/// Whether a daemon is currently listening.
pub fn daemon_alive() -> bool {
    UnixStream::connect(socket_path()).is_ok()
}

/// Tell a running daemon to toggle. Returns `true` if one answered (so this
/// process should exit); `false` if there's no daemon to talk to.
pub fn send_toggle() -> bool {
    match UnixStream::connect(socket_path()) {
        Ok(mut stream) => stream.write_all(b"toggle\n").is_ok(),
        Err(_) => false,
    }
}

/// Bind the daemon socket (clearing a stale file first) as a non-blocking
/// listener. Only call once it's established that no live daemon exists.
pub fn bind_listener() -> std::io::Result<UnixListener> {
    let path = socket_path();
    let _ = std::fs::remove_file(&path); // stale socket from a previous run
    let listener = UnixListener::bind(&path)?;
    listener.set_nonblocking(true)?;
    Ok(listener)
}
