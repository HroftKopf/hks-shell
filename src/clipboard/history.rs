//! The worker owns history. A burst of copies replaces a single pending
//! snapshot. The launcher only moves Arc handles, never the clipboard bytes.

use super::Clip;
use std::sync::{Arc, Mutex};

const MAX_ENTRIES: usize = 50;
pub(super) const MAX_BYTES: usize = 1024 * 1024;

#[derive(Clone, Default)]
pub(super) struct Updates(Arc<Mutex<Option<Vec<Clip>>>>);

impl Updates {
    pub fn take(&self) -> Option<Vec<Clip>> {
        self.0.lock().unwrap().take()
    }
}

#[derive(Default)]
pub(super) struct History {
    clips: Vec<Clip>,
    pub updates: Updates,
}

impl History {
    pub fn record(&mut self, bytes: Vec<u8>) {
        if bytes.len() > MAX_BYTES || bytes.contains(&0) {
            return;
        }
        let Ok(text) = String::from_utf8(bytes) else {
            return;
        };
        if text.trim().is_empty() {
            return;
        }
        let clip = match self.clips.iter().position(|entry| entry.as_str() == text) {
            Some(0) => return,
            Some(i) => self.clips.remove(i),
            None => super::clip(text),
        };
        self.clips.insert(0, clip);
        self.clips.truncate(MAX_ENTRIES);
        let snapshot = self.clips.clone();
        *self.updates.0.lock().unwrap() = Some(snapshot);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bursts_keep_the_latest_fifty_and_share_text() {
        let mut history = History::default();
        for n in 0..55 {
            history.record(n.to_string().into_bytes());
        }
        let clips = history.updates.take().unwrap();
        assert_eq!(clips.len(), 50);
        assert_eq!(clips[0].as_str(), "54");
        assert_eq!(clips[49].as_str(), "5");
        history.record(b"54".to_vec());
        assert!(history.updates.take().is_none());
        history.record(b"9".to_vec());
        let next = history.updates.take().unwrap();
        assert_eq!(next.len(), 50);
        assert_eq!(next[1].as_str(), "54");
        assert!(Arc::ptr_eq(&clips[45], &next[0]));
        assert_eq!(next.iter().filter(|s| s.as_str() == "9").count(), 1);
    }

    #[test]
    fn rejects_binary_empty_and_oversized_entries() {
        let mut history = History::default();
        for bytes in [
            b" \n".to_vec(),
            vec![0xff],
            b"a\0b".to_vec(),
            vec![b'a'; MAX_BYTES + 1],
        ] {
            history.record(bytes);
        }
        assert!(history.updates.take().is_none());
        history.record(vec![b'a'; MAX_BYTES]);
        assert_eq!(history.updates.take().unwrap()[0].len(), MAX_BYTES);
    }
}
