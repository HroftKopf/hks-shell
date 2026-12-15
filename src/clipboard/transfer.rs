//! Read a single selection without blocking the next Wayland event. Only the
//! receiving end is nonblocking, so owners can still write normally.

use rustix::event::{PollFd, PollFlags, Timespec, poll};
use rustix::fs::{OFlags, fcntl_setfl};
use std::fs::File;
use std::io::{self, Read};
use std::os::fd::OwnedFd;
use std::time::{Duration, Instant};

const DEADLINE: Duration = Duration::from_secs(2);

pub(super) struct Transfer {
    pub reader: File,
    bytes: Vec<u8>,
    limit: usize,
    deadline: Instant,
}

impl Transfer {
    pub fn new(reader: impl Into<OwnedFd>, limit: usize) -> io::Result<Self> {
        let reader = File::from(reader.into());
        fcntl_setfl(&reader, OFlags::NONBLOCK)?;
        Ok(Self {
            reader,
            bytes: Vec::new(),
            limit,
            deadline: Instant::now() + DEADLINE,
        })
    }

    pub fn timeout(&self) -> Timespec {
        let left = self.deadline.saturating_duration_since(Instant::now());
        Timespec {
            tv_sec: left.as_secs() as _,
            tv_nsec: left.subsec_nanos() as _,
        }
    }

    /// Only EOF completes a transfer. Never publish a prefix on cancellation,
    /// timeout, size overflow or a temporarily empty pipe.
    pub fn receive(&mut self) -> io::Result<Option<Vec<u8>>> {
        if Instant::now() >= self.deadline {
            return Err(io::ErrorKind::TimedOut.into());
        }
        let remaining = self.limit + 1 - self.bytes.len();
        let result = (&self.reader)
            .take(remaining as u64)
            .read_to_end(&mut self.bytes);
        if self.bytes.len() > self.limit {
            return Err(io::ErrorKind::InvalidData.into());
        }
        match result {
            Ok(_) => Ok(Some(std::mem::take(&mut self.bytes))),
            Err(error) if error.kind() == io::ErrorKind::WouldBlock => Ok(None),
            Err(error) => Err(error),
        }
    }

    /// Only used by the independent, explicit paste worker.
    pub fn wait(mut self) -> Option<Vec<u8>> {
        loop {
            if let Some(bytes) = self.receive().ok()? {
                return Some(bytes);
            }
            let mut fds = [PollFd::new(&self.reader, PollFlags::IN)];
            match poll(&mut fds, Some(&self.timeout())) {
                Ok(_) | Err(rustix::io::Errno::INTR) => {}
                Err(_) => return None,
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{Write, pipe};

    #[test]
    fn only_a_complete_bounded_transfer_is_returned() {
        let (reader, mut writer) = pipe().unwrap();
        let mut transfer = Transfer::new(reader, 4).unwrap();
        assert_eq!(transfer.receive().unwrap(), None);
        writer.write_all(b"ab").unwrap();
        assert_eq!(transfer.receive().unwrap(), None);
        writer.write_all(b"cd").unwrap();
        assert_eq!(transfer.receive().unwrap(), None);
        drop(writer);
        assert_eq!(transfer.wait().unwrap(), b"abcd");
    }

    #[test]
    fn size_and_time_limits_discard_partial_data() {
        let (reader, mut writer) = pipe().unwrap();
        let mut transfer = Transfer::new(reader, 4).unwrap();
        writer.write_all(b"abcd").unwrap();
        assert!(transfer.receive().unwrap().is_none());
        writer.write_all(b"e").unwrap();
        assert_eq!(
            transfer.receive().unwrap_err().kind(),
            io::ErrorKind::InvalidData
        );
        let (reader, mut writer) = pipe().unwrap();
        let mut transfer = Transfer::new(reader, 4).unwrap();
        writer.write_all(b"xyz").unwrap();
        assert!(transfer.receive().unwrap().is_none());
        transfer.deadline = Instant::now();
        assert!(transfer.wait().is_none());
    }
}
