//! Shared nonblocking I/O for the launcher, auxiliary windows and clipboard.
//! dispatch_pending() alone does not report a broken compositor connection.
use rustix::event::{PollFd, PollFlags, Timespec, poll};
use std::io;
use wayland_client::Connection;
use wayland_client::backend::{ReadEventsGuard, WaylandError};

/// Only request writable events while the outgoing buffer is full. Watching
/// them continuously would wake the hidden daemon on every poll.
pub(crate) fn prepare(conn: &Connection) -> Result<PollFd<'_>, WaylandError> {
    let interest = match conn.flush() {
        Ok(()) => PollFlags::IN,
        Err(WaylandError::Io(e)) if e.kind() == io::ErrorKind::WouldBlock => {
            PollFlags::IN | PollFlags::OUT
        }
        Err(e) => return Err(e),
    };
    Ok(PollFd::new(conn, interest))
}

/// The next loop recomputes the remaining frame budget after a signal.
pub(crate) fn wait(fds: &mut [PollFd<'_>], timeout: &Timespec) {
    match poll(fds, Some(timeout)) {
        Ok(_) | Err(rustix::io::Errno::INTR) => {}
        Err(e) => crate::diagnostics::wayland_failure("poll", e),
    }
}

pub(crate) fn read(guard: ReadEventsGuard, ready: PollFlags) -> Result<(), WaylandError> {
    if ready.contains(PollFlags::IN) {
        match guard.read() {
            Ok(_) => return Ok(()),
            Err(WaylandError::Io(e)) if e.kind() == io::ErrorKind::WouldBlock => {}
            Err(e) => return Err(e),
        }
    }
    // A hangup can also be reported without readable data. On timeout or
    // write readiness alone, dropping the guard cancels the prepared read.
    if ready.intersects(PollFlags::HUP | PollFlags::ERR | PollFlags::NVAL) {
        return Err(io::Error::from(io::ErrorKind::BrokenPipe).into());
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{Read, Write};
    use std::os::unix::net::UnixStream;
    use wayland_client::{delegate_noop, protocol::wl_callback::WlCallback};

    struct Client;
    delegate_noop!(Client: ignore WlCallback);

    fn ready(mut fd: PollFd<'_>) -> PollFlags {
        let now = Timespec {
            tv_sec: 0,
            tv_nsec: 0,
        };
        wait(std::slice::from_mut(&mut fd), &now);
        fd.revents()
    }

    #[test]
    fn compositor_disconnect_reaches_the_caller() {
        let (client, peer) = UnixStream::pair().unwrap();
        let conn = Connection::from_socket(client).unwrap();
        let fd = prepare(&conn).unwrap();
        let guard = conn.prepare_read().unwrap();
        drop(peer);
        assert!(read(guard, ready(fd)).is_err());
    }

    #[test]
    fn blocked_flush_wakes_once_and_returns_to_idle() {
        let (mut client, mut peer) = UnixStream::pair().unwrap();
        client.set_nonblocking(true).unwrap();
        let mut size = 0;
        loop {
            match client.write(&[0; 4096]) {
                Ok(0) => panic!("socket closed"),
                Ok(n) => size += n,
                Err(e) if e.kind() == io::ErrorKind::WouldBlock => break,
                Err(e) => panic!("{e}"),
            }
        }
        let conn = Connection::from_socket(client).unwrap();
        let queue = conn.new_event_queue::<Client>();
        let _callback = conn.display().sync(&queue.handle(), ());
        let fd = prepare(&conn).unwrap();
        let guard = conn.prepare_read().unwrap();
        peer.read_exact(&mut vec![0; size]).unwrap();
        let flags = ready(fd);
        assert_eq!(flags, PollFlags::OUT);
        read(guard, flags).unwrap();
        assert!(ready(prepare(&conn).unwrap()).is_empty());
        peer.set_nonblocking(true).unwrap();
        assert!(peer.read(&mut [0; 64]).unwrap() > 0);
    }
}
