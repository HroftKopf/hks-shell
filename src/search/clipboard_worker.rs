//! One latest-only clipboard query, independent of file indexing and the UI.

use super::{Mode, SearchResult};
use crate::clipboard::{self, Clip};
use std::os::fd::OwnedFd;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, mpsc};

struct Request {
    revision: u64,
    mode: Mode,
    term: String,
    history: Vec<Clip>,
}

#[derive(Default)]
struct Mailbox {
    request: Option<Request>,
    reply: Option<Vec<SearchResult>>,
}

pub(super) struct Worker {
    revision: Arc<AtomicU64>,
    mailbox: Arc<Mutex<Mailbox>>,
    wake: mpsc::SyncSender<()>,
}

impl Worker {
    pub(super) fn spawn(ready: Arc<OwnedFd>) -> Self {
        let revision = Arc::new(AtomicU64::new(0));
        let mailbox = Arc::new(Mutex::new(Mailbox::default()));
        let current = Arc::clone(&revision);
        let inbox = Arc::clone(&mailbox);
        let (wake, rx) = mpsc::sync_channel(1);
        std::thread::Builder::new()
            .name("hks-clip-search".into())
            .spawn(move || {
                while rx.recv().is_ok() {
                    let Some(request) = inbox.lock().unwrap().request.take() else {
                        continue;
                    };
                    let cancelled = || current.load(Ordering::Acquire) != request.revision;
                    let rows = if request.mode == Mode::Clipboard {
                        clipboard::results_cancellable(&request.history, &request.term, cancelled)
                    } else {
                        clipboard::matches_cancellable(
                            &request.history,
                            &request.term,
                            5,
                            cancelled,
                        )
                    };
                    let mut slot = inbox.lock().unwrap();
                    if !cancelled() {
                        slot.reply = Some(rows);
                        let _ = rustix::io::write(&*ready, &1u64.to_ne_bytes());
                    }
                }
            })
            .expect("start clipboard search worker");
        Self {
            revision,
            mailbox,
            wake,
        }
    }

    pub(super) fn submit(&self, mode: Mode, term: &str, history: &[Clip]) -> bool {
        {
            let mut slot = self.mailbox.lock().unwrap();
            let revision = self.revision.fetch_add(1, Ordering::AcqRel).wrapping_add(1);
            slot.reply = None;
            slot.request = Some(Request {
                revision,
                mode,
                term: term.to_owned(),
                history: history.to_vec(),
            });
        }
        !matches!(
            self.wake.try_send(()),
            Err(mpsc::TrySendError::Disconnected(_))
        )
    }

    pub(super) fn cancel(&self) {
        let mut slot = self.mailbox.lock().unwrap();
        self.revision.fetch_add(1, Ordering::AcqRel);
        *slot = Mailbox::default();
    }

    pub(super) fn take(&self) -> Option<Vec<SearchResult>> {
        self.mailbox.lock().unwrap().reply.take()
    }
}

impl Drop for Worker {
    fn drop(&mut self) {
        self.cancel();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use rustix::event::{EventfdFlags, eventfd};
    use std::time::{Duration, Instant};

    #[test]
    fn latest_clipboard_query_replaces_pending_work() {
        let ready = Arc::new(eventfd(0, EventfdFlags::CLOEXEC | EventfdFlags::NONBLOCK).unwrap());
        let worker = Worker::spawn(ready);
        let history = [clipboard::clip("ПрИвЕт abcdXbcde".repeat(30_000))];
        assert!(worker.submit(Mode::Clipboard, "abcde", &history));
        assert!(worker.submit(Mode::Clipboard, "привет", &history));
        let deadline = Instant::now() + Duration::from_secs(5);
        let rows = loop {
            if let Some(rows) = worker.take() {
                break rows;
            }
            assert!(Instant::now() < deadline);
            std::thread::sleep(Duration::from_millis(1));
        };
        assert_eq!(rows.len(), 1);
        assert!(rows[0].is_selectable());
        assert!(worker.submit(Mode::All, "abcde", &history));
        worker.cancel();
        assert!(worker.take().is_none());
    }
}
