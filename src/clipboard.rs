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
    let one_line = text.split_whitespace().collect::<Vec<_>>().join(" ");
    if one_line.chars().count() > 80 {
        one_line.chars().take(79).collect::<String>() + "…"
    } else {
        one_line
    }
}
