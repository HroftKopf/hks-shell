//! Clipboard integration via wlr-data-control (wl-clipboard-rs): read the
//! current selection to build history, and set it (Enter re-copies; `/c` too).
//! Setting spawns a background thread that serves the selection — no fork.

use std::io::Read;

use wl_clipboard_rs::copy::{self, MimeType as CopyMime, Options, Source};
use wl_clipboard_rs::paste::{ClipboardType, MimeType, Seat, get_contents};

use crate::search::{Action, ResultSource, SearchResult};

/// Current clipboard text, or `None` if empty / not text / unavailable.
pub fn current() -> Option<String> {
    match get_contents(ClipboardType::Regular, Seat::Unspecified, MimeType::Text) {
        Ok((mut reader, _mime)) => {
            let mut bytes = Vec::new();
            reader.read_to_end(&mut bytes).ok()?;
            let text = String::from_utf8_lossy(&bytes).into_owned();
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
        .map(|entry| SearchResult {
            // Clipboard rows are ephemeral — never persisted to usage history.
            id: None,
            source: ResultSource::Clipboard,
            title: preview(entry),
            subtitle: None,
            icon: Some("filetype:clip".to_string()),
            score: 0,
            action: Action::Copy {
                text: entry.clone(),
            },
        })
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
    let one_line = text.split_whitespace().collect::<Vec<_>>().join(" ");
    if one_line.chars().count() > 80 {
        one_line.chars().take(79).collect::<String>() + "…"
    } else {
        one_line
    }
}
