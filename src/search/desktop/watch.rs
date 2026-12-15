//! Keep one ordered XDG catalogue. Subscribe before scanning so a concurrent
//! package install schedules another pass even during an existing rebuild.

use super::{DesktopAppProvider, current_desktops, default_paths, get_languages_from_env};
use rustix::event::{PollFd, PollFlags, Timespec, poll};
use rustix::fs::inotify::{self, CreateFlags, ReadFlags, WatchFlags};
use std::collections::{HashMap, HashSet};
use std::ffi::OsString;
use std::io;
use std::mem::MaybeUninit;
use std::os::fd::OwnedFd;
use std::os::unix::ffi::OsStrExt;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::Duration;

pub(in crate::search) struct Updates {
    latest: Arc<Mutex<Option<DesktopAppProvider>>>,
    _lifetime: io::PipeWriter,
}

impl Updates {
    pub fn start() -> (DesktopAppProvider, Option<Self>) {
        Self::watch(default_paths().collect())
    }

    fn watch(roots: Vec<PathBuf>) -> (DesktopAppProvider, Option<Self>) {
        let locales = get_languages_from_env();
        let desktops = current_desktops();
        let load = move |roots: &[PathBuf]| {
            DesktopAppProvider::load_from_paths(roots.iter().cloned(), &locales, &desktops)
        };
        let mut watches = Watches::arm(&roots).ok();
        let initial = load(&roots);
        let Ok((stop, lifetime)) = io::pipe() else {
            return (initial, None);
        };
        let latest = Arc::new(Mutex::new(None));
        let out = latest.clone();
        let worker = std::thread::Builder::new()
            .name("hks-apps".into())
            .spawn(move || {
                loop {
                    // A watch-limit error degrades to a slow background rescan.
                    let mut fds = vec![PollFd::new(&stop, PollFlags::IN)];
                    let timeout = if let Some(w) = &watches {
                        fds.push(PollFd::new(&w.fd, PollFlags::IN));
                        None
                    } else {
                        Some(Timespec {
                            tv_sec: 60,
                            tv_nsec: 0,
                        })
                    };
                    match poll(&mut fds, timeout.as_ref()) {
                        Err(rustix::io::Errno::INTR) => continue,
                        Err(_) => break,
                        Ok(_) if !fds[0].revents().is_empty() => break,
                        Ok(_) => {}
                    }
                    if let Some(w) = &watches {
                        if !w.changed() {
                            continue;
                        }
                        // Coalesce the close/rename burst of a package transaction.
                        std::thread::sleep(Duration::from_millis(100));
                    }
                    watches = Watches::arm(&roots).ok();
                    let next = load(&roots);
                    let old = out.lock().unwrap().replace(next);
                    drop(old);
                }
            });
        (
            initial,
            worker.ok().map(|_| Self {
                latest,
                _lifetime: lifetime,
            }),
        )
    }

    pub fn take(&self) -> Option<DesktopAppProvider> {
        self.latest.lock().unwrap().take()
    }
}

struct Watches {
    fd: OwnedFd,
    directories: HashSet<i32>,
    // For a missing root, watch its nearest existing ancestor, filtering out
    // unrelated activity in HOME or the XDG data directory.
    missing: HashMap<i32, HashSet<OsString>>,
}

impl Watches {
    fn arm(roots: &[PathBuf]) -> io::Result<Self> {
        let mut watches = Self {
            fd: inotify::init(CreateFlags::CLOEXEC | CreateFlags::NONBLOCK)?,
            directories: HashSet::new(),
            missing: HashMap::new(),
        };
        for root in roots {
            let Some(parent) = root.ancestors().find(|p| p.is_dir()) else {
                continue;
            };
            if parent == root {
                watches.tree(root)?;
            } else if let Some(next) = root.strip_prefix(parent).ok().and_then(|p| p.iter().next())
            {
                let wd = watches.add(parent)?;
                watches
                    .missing
                    .entry(wd)
                    .or_default()
                    .insert(next.to_owned());
                // An installer could have created it before add_watch.
                if parent.join(next).is_dir() {
                    return Err(io::ErrorKind::Interrupted.into());
                }
            }
        }
        Ok(watches)
    }

    fn add(&self, dir: &Path) -> io::Result<i32> {
        let flags = WatchFlags::ONLYDIR
            | WatchFlags::CREATE
            | WatchFlags::DELETE
            | WatchFlags::MOVE
            | WatchFlags::MOVE_SELF
            | WatchFlags::DELETE_SELF
            | WatchFlags::CLOSE_WRITE
            | WatchFlags::ATTRIB;
        Ok(inotify::add_watch(&self.fd, dir, flags)?)
    }

    fn tree(&mut self, root: &Path) -> io::Result<()> {
        let mut dirs = vec![root.to_owned()];
        while let Some(dir) = dirs.pop() {
            let wd = self.add(&dir)?;
            if !self.directories.insert(wd) {
                continue;
            }
            for entry in std::fs::read_dir(dir)?.flatten() {
                if entry.file_type().is_ok_and(|t| t.is_dir()) {
                    dirs.push(entry.path());
                }
            }
        }
        Ok(())
    }

    fn changed(&self) -> bool {
        let mut buf = [MaybeUninit::uninit(); 4096];
        let mut reader = inotify::Reader::new(&self.fd, &mut buf);
        loop {
            let event = match reader.next() {
                Ok(event) => event,
                Err(rustix::io::Errno::AGAIN) => return false,
                Err(rustix::io::Errno::INTR) => continue,
                Err(_) => return true,
            };
            // Includes queue overflow, unmount and removal of the watched root.
            let Some(file) = event.file_name() else {
                return true;
            };
            let name = std::ffi::OsStr::from_bytes(file.to_bytes());
            if self
                .missing
                .get(&event.wd())
                .is_some_and(|names| names.contains(name))
                || (self.directories.contains(&event.wd())
                    && (event.events().contains(ReadFlags::ISDIR)
                        || file.to_bytes().ends_with(b".desktop")))
            {
                return true;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;
    use std::time::Instant;

    #[test]
    fn watches_late_roots_nested_installs_renames_and_hidden_overrides() {
        let dir = std::env::temp_dir().join(format!("hks-watch-{}", std::process::id()));
        fs::create_dir(&dir).unwrap();
        let lower = dir.join("system");
        let higher = dir.join("user/applications");
        let sub = lower.join("tools");
        fs::create_dir_all(&lower).unwrap();
        let (initial, updates) = Updates::watch(vec![higher.clone(), lower]);
        assert!(initial.apps.is_empty());
        let updates = updates.unwrap();
        let wait = |want: Option<&str>| {
            let start = Instant::now();
            loop {
                if let Some(next) = updates.take()
                    && next.apps.first().map(|a| a.name.as_str()) == want
                {
                    break;
                }
                assert!(
                    start.elapsed() < Duration::from_secs(5),
                    "missing update {want:?}"
                );
                std::thread::sleep(Duration::from_millis(10));
            }
        };
        let entry =
            |name| format!("[Desktop Entry]\nType=Application\nName={name}\nExec=/bin/true\n");
        fs::create_dir(&sub).unwrap();
        let app = sub.join("launch.desktop");
        fs::write(&app, entry("First")).unwrap();
        wait(Some("First"));
        fs::write(sub.join("tmp"), entry("Updated")).unwrap();
        fs::rename(sub.join("tmp"), &app).unwrap();
        wait(Some("Updated"));
        fs::create_dir_all(&higher).unwrap();
        let mask = higher.join("tools-launch.desktop");
        fs::write(&mask, format!("{}Hidden=true\n", entry("Mask"))).unwrap();
        wait(None);
        fs::remove_file(mask).unwrap();
        wait(Some("Updated"));
        fs::remove_file(app).unwrap();
        wait(None);
        drop(updates);
        fs::remove_dir_all(dir).unwrap();
    }
}
