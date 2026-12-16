//! Only this worker walks directories, stats ranked files and reads recent
//! items. Keep one pending request and one reply, regardless of typing speed.

use super::{
    FileProvider, Mode, Scope, SearchProvider, SearchRequest, SearchResult, files, recent,
};
use rustix::event::{EventfdFlags, PollFd, PollFlags, Timespec, eventfd, poll};
use std::os::fd::{AsFd, BorrowedFd, OwnedFd};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, mpsc};
use std::time::{Duration, Instant};

const INDEX_AGE: Duration = Duration::from_secs(60);

#[derive(Default)]
pub(super) struct Snapshot {
    pub rows: Vec<SearchResult>,
    pub recent_files: Vec<SearchResult>,
    pub recent_apps: String,
    pub completion: Option<(String, String)>,
}

struct Request {
    query: SearchRequest,
    browse: bool,
}

impl Request {
    fn run(self, files: &mut FileProvider, indexed: &mut Instant, home: Option<&Path>) -> Snapshot {
        let q = self.query;
        let mut result = Snapshot::default();
        if let Scope::Suggest(partial) = q.scope {
            result.completion = files::complete_dir(&partial).map(|name| (partial, name));
            return result;
        }
        if self.browse && matches!(q.mode, Mode::Apps | Mode::All) {
            result.recent_apps = recent::read_apps();
        }
        if !files.supports(q.mode) {
            return result;
        }
        // Rebuild only on demand. A daemon left hidden does no periodic walks.
        if indexed.elapsed() >= INDEX_AGE {
            *files = FileProvider::new(home);
            *indexed = Instant::now();
        }
        if self.browse {
            result.rows = files.all();
            result.recent_files =
                recent::recent_files_capped(if q.mode == Mode::All { 2 } else { 8 });
        } else {
            result.rows = files.search(&q);
        }
        result
    }
}

#[derive(Default)]
struct Mailbox {
    revision: u64,
    request: Option<Request>,
    reply: Option<Snapshot>,
}

impl Mailbox {
    fn replace(&mut self, request: Option<Request>) {
        self.revision = self.revision.wrapping_add(1);
        self.request = request;
        self.reply = None;
    }

    fn publish(&mut self, revision: u64, reply: Snapshot) {
        if self.revision == revision {
            self.reply = Some(reply);
        }
    }
}

pub(super) struct Worker {
    inbox: Arc<Mutex<Mailbox>>,
    wake: mpsc::SyncSender<()>,
    ready: Arc<OwnedFd>,
}

impl Worker {
    pub fn spawn() -> Self {
        let inbox = Arc::new(Mutex::new(Mailbox::default()));
        let requests = inbox.clone();
        let ready = Arc::new(
            eventfd(0, EventfdFlags::CLOEXEC | EventfdFlags::NONBLOCK)
                .expect("create search reply eventfd"),
        );
        let notify = ready.clone();
        let (wake, rx) = mpsc::sync_channel(1);
        std::thread::Builder::new()
            .name("hks-files".into())
            .spawn(move || {
                let home = std::env::var_os("HOME").map(PathBuf::from);
                let mut files = FileProvider::new(home.as_deref());
                let mut indexed = Instant::now();
                while rx.recv().is_ok() {
                    let (revision, request) = {
                        let mut slot = requests.lock().unwrap();
                        (slot.revision, slot.request.take())
                    };
                    if let Some(request) = request {
                        let reply = request.run(&mut files, &mut indexed, home.as_deref());
                        let mut slot = requests.lock().unwrap();
                        if slot.revision == revision {
                            slot.publish(revision, reply);
                            let _ = rustix::io::write(&*notify, &1u64.to_ne_bytes());
                        }
                    }
                }
            })
            .expect("start file search worker");
        Self { inbox, wake, ready }
    }

    pub fn submit(&self, mode: Mode, raw: &str) -> bool {
        let browse = raw.trim().is_empty();
        let needed = matches!(mode, Mode::All | Mode::Files) || (mode == Mode::Apps && browse);
        let request = needed.then(|| Request {
            query: SearchRequest::build(mode, raw),
            browse,
        });
        self.inbox.lock().unwrap().replace(request);
        if !needed {
            return false;
        }
        // If a notification is already queued it will take the latest request.
        !matches!(
            self.wake.try_send(()),
            Err(mpsc::TrySendError::Disconnected(_))
        )
    }

    pub fn cancel(&self) {
        self.inbox.lock().unwrap().replace(None);
    }

    pub fn ready_fd(&self) -> BorrowedFd<'_> {
        self.ready.as_fd()
    }

    pub fn drain_ready(&self) {
        let mut bytes = [0u8; 8];
        while rustix::io::read(&*self.ready, &mut bytes[..]).is_ok() {}
    }

    // Only Enter uses this bounded wait; normal typing never waits for I/O.
    pub fn wait_ready(&self, budget: Duration) {
        let start = Instant::now();
        loop {
            self.drain_ready();
            if self.inbox.lock().unwrap().reply.is_some() {
                return;
            }
            let remaining = budget.saturating_sub(start.elapsed());
            if remaining.is_zero() {
                return;
            }
            let timeout = Timespec {
                tv_sec: remaining.as_secs() as _,
                tv_nsec: remaining.subsec_nanos() as _,
            };
            let mut fds = [PollFd::new(&*self.ready, PollFlags::IN)];
            match poll(&mut fds, Some(&timeout)) {
                Ok(0) => return,
                Ok(_) | Err(rustix::io::Errno::INTR) => {}
                Err(_) => return,
            }
        }
    }

    pub fn take(&self) -> Option<Snapshot> {
        self.inbox.lock().unwrap().reply.take()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reindexes_on_demand_and_resolves_unindexed_directories() {
        use std::fs;

        let dir = std::env::temp_dir().join(format!("hks-files-{}", std::process::id()));
        fs::create_dir(&dir).unwrap();
        let hidden = dir.join(".work");
        fs::create_dir(&hidden).unwrap();
        fs::write(hidden.join("probe.md"), "hidden").unwrap();
        let mut files = FileProvider::new(Some(&dir));
        let query = |raw: &str, age: Duration, files: &mut FileProvider| {
            let mut indexed = Instant::now() - age;
            Request {
                query: SearchRequest::build(Mode::Files, raw),
                browse: false,
            }
            .run(files, &mut indexed, Some(&dir))
        };
        let path = dir.join("probe.txt");
        fs::write(&path, "new").unwrap();
        assert!(query("probe", Duration::ZERO, &mut files).rows.is_empty());
        let refreshed = query("probe", INDEX_AGE, &mut files);
        assert_eq!(refreshed.rows.len(), 1);
        assert_eq!(refreshed.rows[0].title, "probe.txt");
        fs::remove_file(path).unwrap();
        assert!(query("probe", INDEX_AGE, &mut files).rows.is_empty());

        let partial = format!("{}/.wo", dir.display());
        let suggestion = query(&format!("in:{partial}"), Duration::ZERO, &mut files);
        assert_eq!(
            suggestion.completion,
            Some((partial, hidden.display().to_string()))
        );
        let scoped = query(
            &format!("in:{} probe", hidden.display()),
            Duration::ZERO,
            &mut files,
        );
        assert_eq!(scoped.rows[0].title, "probe.md");
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn only_latest_query_can_publish_even_after_retyping_or_closing() {
        let mut slot = Mailbox::default();
        let request = |text| {
            Some(Request {
                query: SearchRequest::build(Mode::Files, text),
                browse: false,
            })
        };
        slot.replace(request("old"));
        let old = slot.revision;
        slot.replace(request("new"));
        slot.replace(request("old"));
        slot.publish(old, Snapshot::default());
        assert!(slot.reply.is_none());
        assert_eq!(slot.request.take().unwrap().query.term, "old");
        let current = slot.revision;
        slot.publish(current, Snapshot::default());
        assert!(slot.reply.is_some());
        slot.replace(None);
        slot.publish(current, Snapshot::default());
        assert!(slot.reply.is_none());
    }
}
