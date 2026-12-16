//! Only a private XDG runtime directory may host the daemon socket.
//! Serialize the entire bind / stale-socket recovery, including simultaneous
//! hotkeys after a crash. A live daemon keeps its listener across an upgrade.

use std::fs::{self, File, OpenOptions};
use std::io::{self, Read, Write};
use std::os::fd::{AsFd, BorrowedFd, OwnedFd};
use std::os::unix::fs::{FileTypeExt, MetadataExt, OpenOptionsExt};
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use rustix::event::{PollFd, PollFlags, Timespec};

const TOGGLE: &[u8] = b"toggle\n";
const MAX_CLIENTS: usize = 32;

pub(crate) fn socket_path(runtime: Option<PathBuf>) -> io::Result<PathBuf> {
    let dir = runtime.filter(|d| d.is_absolute()).ok_or_else(|| {
        io::Error::other("XDG_RUNTIME_DIR must be set to an absolute, private directory")
    })?;
    let meta = dir.symlink_metadata()?;
    if !meta.is_dir()
        || meta.uid() != rustix::process::geteuid().as_raw()
        || meta.mode() & 0o077 != 0
    {
        return Err(io::Error::other(
            "XDG_RUNTIME_DIR must be a private directory owned by this user (0700)",
        ));
    }
    Ok(dir.join("hks-shell.sock"))
}

fn bind_or_notify(path: &Path, toggle: bool) -> io::Result<Option<UnixListener>> {
    let lock = OpenOptions::new()
        .create(true)
        .truncate(false)
        .write(true)
        .mode(0o600)
        .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK)
        .open(path.with_extension("lock"))?;
    lock.lock()?;
    let listener = match UnixListener::bind(path) {
        Ok(listener) => listener,
        Err(err) if err.kind() == io::ErrorKind::AddrInUse => {
            let meta = path.symlink_metadata()?;
            if !meta.file_type().is_socket() || meta.uid() != rustix::process::geteuid().as_raw() {
                return Err(err);
            }
            match UnixStream::connect(path) {
                Ok(mut stream) => {
                    if toggle {
                        stream.write_all(TOGGLE)?;
                    }
                    return Ok(None);
                }
                Err(e) if e.kind() == io::ErrorKind::ConnectionRefused => {
                    fs::remove_file(path)?;
                    UnixListener::bind(path)?
                }
                Err(e) => return Err(e),
            }
        }
        Err(err) => return Err(err),
    };
    listener.set_nonblocking(true)?;
    Ok(Some(listener))
}

struct Client {
    stream: UnixStream,
    data: [u8; 8],
    used: usize,
    since: Instant,
}

pub struct Server {
    listener: UnixListener,
    clients: Vec<Client>,
}

impl Server {
    pub fn start(hidden: bool, inherited: bool) -> io::Result<Option<Self>> {
        let path = socket_path(std::env::var_os("XDG_RUNTIME_DIR").map(PathBuf::from))?;
        let listener = if inherited {
            // exec passes the listener as stdin. Clone with CLOEXEC, then
            // detach stdin before any other processes or threads are started.
            let listener = UnixListener::from(io::stdin().as_fd().try_clone_to_owned()?);
            rustix::stdio::dup2_stdin(File::open("/dev/null")?)?;
            if listener.local_addr()?.as_pathname() != Some(&path) {
                return Err(io::Error::other("unexpected inherited launcher socket"));
            }
            listener.set_nonblocking(true)?;
            listener
        } else {
            let Some(listener) = bind_or_notify(&path, !hidden)? else {
                return Ok(None);
            };
            listener
        };
        Ok(Some(Self {
            listener,
            clients: Vec::new(),
        }))
    }

    pub fn handoff(&self) -> io::Result<OwnedFd> {
        self.listener.as_fd().try_clone_to_owned()
    }

    pub fn idle(&self) -> bool {
        self.clients.is_empty()
    }

    pub fn wait(
        &self,
        wayland: PollFd<'_>,
        search: Option<BorrowedFd<'_>>,
        timeout: &Timespec,
    ) -> (PollFlags, bool, bool) {
        let mut fds = [
            wayland,
            PollFd::new(&self.listener, PollFlags::IN),
            search.map_or_else(
                || PollFd::new(&self.listener, PollFlags::empty()),
                |fd| PollFd::from_borrowed_fd(fd, PollFlags::IN),
            ),
        ];
        if self.clients.is_empty() {
            crate::wayland_io::wait(&mut fds, timeout);
            (
                fds[0].revents(),
                fds[1].revents().contains(PollFlags::IN),
                fds[2].revents().contains(PollFlags::IN),
            )
        } else {
            let mut all = Vec::from(fds);
            all.extend(
                self.clients
                    .iter()
                    .map(|c| PollFd::new(&c.stream, PollFlags::IN)),
            );
            crate::wayland_io::wait(&mut all, timeout);
            (
                all[0].revents(),
                true,
                all[2].revents().contains(PollFlags::IN),
            )
        }
    }

    /// Keep a fragmented command for the next poll. Silent peers never hold
    /// up Wayland dispatch and each connection can send at most one toggle.
    pub fn drain(&mut self) -> usize {
        for _ in 0..MAX_CLIENTS {
            let Ok((stream, _)) = self.listener.accept() else {
                break;
            };
            if self.clients.len() < MAX_CLIENTS && stream.set_nonblocking(true).is_ok() {
                self.clients.push(Client {
                    stream,
                    data: [0; 8],
                    used: 0,
                    since: Instant::now(),
                });
            }
        }
        let mut toggles = 0;
        self.clients.retain_mut(|client| {
            match client.stream.read(&mut client.data[client.used..]) {
                Ok(0) => return false,
                Ok(n) => client.used += n,
                Err(e) if e.kind() == io::ErrorKind::WouldBlock => {}
                Err(_) => return false,
            }
            let bytes = &client.data[..client.used];
            if bytes == TOGGLE {
                toggles += 1;
                return false;
            }
            TOGGLE.starts_with(bytes) && client.since.elapsed() < Duration::from_secs(1)
        });
        toggles
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::fs::{DirBuilderExt, symlink};

    struct Runtime(PathBuf);
    impl Runtime {
        fn new(tag: &str) -> Self {
            let path = std::env::temp_dir().join(format!("hks-ipc-{}-{tag}", std::process::id()));
            fs::DirBuilder::new().mode(0o700).create(&path).unwrap();
            Self(path)
        }

        fn socket(&self) -> PathBuf {
            socket_path(Some(self.0.clone())).unwrap()
        }
    }
    impl Drop for Runtime {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn rejects_missing_shared_or_redirected_runtime() {
        let dir = Runtime::new("paths");
        assert!(socket_path(None).is_err());
        assert!(socket_path(Some("relative".into())).is_err());
        let shared = dir.0.join("shared");
        fs::create_dir(&shared).unwrap();
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(&shared, fs::Permissions::from_mode(0o755)).unwrap();
        assert!(socket_path(Some(shared)).is_err());
        let link = dir.0.join("link");
        symlink(&dir.0, &link).unwrap();
        assert!(socket_path(Some(link)).is_err());
    }

    #[test]
    fn preserves_non_socket_files() {
        let runtime = Runtime::new("file");
        let path = runtime.socket();
        fs::write(&path, "keep").unwrap();
        assert!(bind_or_notify(&path, true).is_err());
        assert_eq!(fs::read_to_string(path).unwrap(), "keep");
    }

    #[test]
    fn one_owner_after_concurrent_stale_socket_recovery() {
        let runtime = Runtime::new("race");
        let path = runtime.socket();
        drop(UnixListener::bind(&path).unwrap());
        let barrier = std::sync::Barrier::new(8);
        let owners = std::thread::scope(|scope| {
            let threads: Vec<_> = (0..8)
                .map(|_| {
                    scope.spawn(|| {
                        barrier.wait();
                        bind_or_notify(&path, false).unwrap()
                    })
                })
                .collect();
            threads
                .into_iter()
                .filter_map(|t| t.join().unwrap())
                .collect::<Vec<_>>()
        });
        assert_eq!(owners.len(), 1);
        assert!(bind_or_notify(&path, true).unwrap().is_none());
        let mut server = Server {
            listener: owners.into_iter().next().unwrap(),
            clients: Vec::new(),
        };
        assert_eq!(server.drain(), 1);
    }

    #[test]
    fn silent_fragmented_and_invalid_peers_do_not_block_hotkeys() {
        let runtime = Runtime::new("slow");
        let path = runtime.socket();
        let listener = bind_or_notify(&path, false).unwrap().unwrap();
        let mut server = Server {
            listener,
            clients: Vec::new(),
        };
        let mut slow = UnixStream::connect(&path).unwrap();
        let mut partial = UnixStream::connect(&path).unwrap();
        partial.write_all(b"tog").unwrap();
        assert!(bind_or_notify(&path, true).unwrap().is_none());
        assert_eq!(server.drain(), 1);
        slow.write_all(b"invalid").unwrap();
        partial.write_all(b"gle\n").unwrap();
        assert_eq!(server.drain(), 1);
        assert!(server.idle());
    }
}
