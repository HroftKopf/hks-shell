//! Clipboard integration via wlr-data-control (wl-clipboard-rs): read the
//! current selection to build history, and set it (Enter re-copies; `/c` too).
//! Setting spawns a background thread that serves the selection — no fork.

use std::io::Read;
use std::sync::mpsc::{Receiver, sync_channel};
use std::time::Duration;

use wl_clipboard_rs::copy::{self, MimeType as CopyMime, Options, Source};
use wl_clipboard_rs::paste::{ClipboardType, MimeType, Seat, get_contents};

use crate::search::{Action, ResultSource, SearchResult};

/// One worker and one pending sample. The clipboard owner can take an
/// arbitrary time to send its data, so never read on the Wayland UI thread.
pub fn monitor() -> Receiver<Option<String>> {
    watch(Duration::from_secs(1), current)
}

fn watch(
    interval: Duration,
    mut read: impl FnMut() -> Option<String> + Send + 'static,
) -> Receiver<Option<String>> {
    let (tx, rx) = sync_channel(1);
    std::thread::spawn(move || {
        loop {
            std::thread::sleep(interval);
            if tx.send(read()).is_err() {
                break;
            }
        }
    });
    rx
}

pub fn update_history(history: &mut Vec<String>, updates: &Receiver<Option<String>>) -> bool {
    let mut changed = false;
    for text in updates.try_iter().flatten() {
        if history.first() == Some(&text) {
            continue;
        }
        history.retain(|entry| entry != &text);
        history.insert(0, text);
        history.truncate(50);
        changed = true;
    }
    changed
}

/// Current clipboard text, or `None` if empty / not text / unavailable.
fn current() -> Option<String> {
    match get_contents(ClipboardType::Regular, Seat::Unspecified, MimeType::Text) {
        Ok((mut reader, _mime)) => {
            let mut bytes = Vec::new();
            reader.read_to_end(&mut bytes).ok()?;
            let text = String::from_utf8(bytes)
                .unwrap_or_else(|e| String::from_utf8_lossy(e.as_bytes()).into_owned());
            (!text.trim().is_empty()).then_some(text)
        }
        // Empty clipboard, no text offered, or the protocol is unavailable.
        Err(_) => None,
    }
}

/// Set the clipboard to `text` (served by a background thread until replaced).
pub fn set(text: &str) {
    let source = Source::Bytes(text.as_bytes().into());
    if let Err(err) = copy::copy(Options::new(), source, CopyMime::Text) {
        eprintln!("clipboard set failed: {err}");
    }
}

/// Build a single clipboard result row for `entry` with the given score.
fn clip_row(entry: &str, score: i64) -> SearchResult {
    SearchResult {
        id: None,
        source: ResultSource::Clipboard,
        title: preview(entry),
        subtitle: None,
        icon: Some("filetype:clip".to_string()),
        score,
        action: Action::Copy {
            text: entry.to_string(),
        },
    }
}

/// Matched history rows for the unified All scope / browse mix — no
/// informational row, capped to `limit`. An empty `term` browses (most-recent
/// first); a non-empty term keeps substring matches, scored so earlier and more
/// recent matches rank a little higher (Stage 5 normalises across sources).
pub fn matches(history: &[String], term: &str, limit: usize) -> Vec<SearchResult> {
    let needle = term.to_ascii_lowercase();
    history
        .iter()
        .enumerate()
        .filter_map(|(i, entry)| {
            let recency = (history.len() as i64 - i as i64).max(0);
            let score = if needle.is_empty() {
                recency
            } else {
                let pos = entry.to_ascii_lowercase().find(&needle)?;
                (60 - pos as i64).max(1) + recency
            };
            Some(clip_row(entry, score))
        })
        .take(limit)
        .collect()
}

/// Build result rows from the clipboard history, filtered by `query`.
/// `/all` shows the whole history (unfiltered).
pub fn results(history: &[String], query: &str) -> Vec<SearchResult> {
    let needle = if query.trim() == "/all" {
        String::new()
    } else {
        query.to_ascii_lowercase()
    };
    let mut out: Vec<SearchResult> = history
        .iter()
        .filter(|entry| needle.is_empty() || entry.to_ascii_lowercase().contains(&needle))
        .map(|entry| clip_row(entry, 0))
        .collect();

    if out.is_empty() {
        let msg = if history.is_empty() {
            "Clipboard history is empty"
        } else {
            "No matches"
        };
        out.push(SearchResult::info(msg, Some("filetype:clip")));
    }
    out
}

/// Single-line preview of a clip: collapse whitespace and truncate.
fn preview(text: &str) -> String {
    let mut chars = text
        .split_whitespace()
        .enumerate()
        .flat_map(|(i, word)| (i != 0).then_some(' ').into_iter().chain(word.chars()));
    let mut line: String = chars.by_ref().take(80).collect();
    if chars.next().is_some() {
        line.pop();
        line.push('…');
    }
    line
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_stalled_selection_does_not_block_history() {
        let (ready, started) = sync_channel(1);
        let (resume, gate) = sync_channel(0);
        let updates = watch(Duration::ZERO, move || {
            ready.send(()).ok()?;
            gate.recv().ok()?;
            Some("selection".into())
        });
        started.recv_timeout(Duration::from_secs(5)).unwrap();
        let mut history = vec!["previous".into()];
        assert!(!update_history(&mut history, &updates));
        assert_eq!(history, ["previous"]);
        resume.send(()).unwrap();
        started.recv_timeout(Duration::from_secs(5)).unwrap();
        assert!(update_history(&mut history, &updates));
        assert_eq!(history, ["selection", "previous"]);
    }

    #[test]
    fn samples_are_deduplicated_and_bounded() {
        let (tx, rx) = sync_channel(64);
        let mut history = Vec::new();
        for n in 0..55 {
            tx.send(Some(n.to_string())).unwrap();
        }
        tx.send(Some("9".into())).unwrap();
        assert!(update_history(&mut history, &rx));
        assert_eq!(history.len(), 50);
        assert_eq!(history[0], "9");
        assert_eq!(history[1], "54");
        assert_eq!(history.iter().filter(|s| *s == "9").count(), 1);
        tx.send(None).unwrap();
        tx.send(Some("9".into())).unwrap();
        assert!(!update_history(&mut history, &rx));
    }

    #[test]
    fn preview_truncates_at_unicode_boundaries_and_collapses_whitespace() {
        assert_eq!(preview("  one\n two\t три "), "one two три");
        assert_eq!(preview(&"Ж".repeat(80)), "Ж".repeat(80));
        assert_eq!(preview(&"Ж".repeat(81)), format!("{}…", "Ж".repeat(79)));
    }
}
