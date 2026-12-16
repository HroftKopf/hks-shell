//! Passive history follows Wayland selection events. Explicit copy and
//! paste operations remain separate from the history and its privacy filter.

mod history;
mod offer;
mod transfer;
mod wayland;
pub use wayland::Monitor;

use std::sync::Arc;
use std::sync::mpsc::{Receiver, sync_channel};

use wl_clipboard_rs::copy::{self, MimeType as CopyMime, Options, Source};
use wl_clipboard_rs::paste::{ClipboardType, MimeType, Seat, get_contents};

use crate::search::{Action, ResultSource, SearchResult};

/// History and result snapshots share the received text.
pub type Clip = Arc<ClipText>;

pub struct ClipText {
    text: String,
    search: SearchText,
}

enum SearchText {
    Original,
    Ascii,
    Lowercase(String),
}

impl std::ops::Deref for ClipText {
    type Target = String;

    fn deref(&self) -> &Self::Target {
        &self.text
    }
}

/// Construct a shared history entry on the clipboard monitor thread.
/// Normalize non-ASCII text once, keeping the original for copy/preview.
pub fn clip(text: String) -> Clip {
    let search = if text.is_ascii() {
        if text.bytes().any(|b| b.is_ascii_uppercase()) {
            SearchText::Ascii
        } else {
            SearchText::Original
        }
    } else {
        let lower = lowercase(&text);
        if lower == text {
            SearchText::Original
        } else {
            SearchText::Lowercase(lower)
        }
    };
    Arc::new(ClipText { text, search })
}

const MAX_QUERY_PASTE: usize = 16 * 1024;

/// Read the live selection for Ctrl+V on a background thread. Unlike history,
/// this is an explicit user action and does not rely on a stale sample.
pub fn read_query_async() -> Receiver<Option<String>> {
    let (tx, rx) = sync_channel(1);
    std::thread::spawn(move || {
        let text = get_contents(ClipboardType::Regular, Seat::Unspecified, MimeType::Text)
            .ok()
            .and_then(|(reader, _)| transfer::Transfer::new(reader, MAX_QUERY_PASTE).ok())
            .and_then(transfer::Transfer::wait)
            .and_then(|bytes| read_query_text(&bytes));
        let _ = tx.send(text);
    });
    rx
}

fn read_query_text(bytes: &[u8]) -> Option<String> {
    if bytes.len() > MAX_QUERY_PASTE {
        return None;
    }
    let text = String::from_utf8_lossy(bytes);
    let text: String = text
        .chars()
        .filter_map(|ch| {
            if ch.is_whitespace() {
                Some(' ')
            } else if ch.is_control() {
                None
            } else {
                Some(ch)
            }
        })
        .collect();
    (!text.trim().is_empty()).then_some(text)
}

/// Set the clipboard to `text` (served by a background thread until replaced).
pub fn set(text: &str) {
    let source = Source::Bytes(text.as_bytes().into());
    if let Err(err) = copy::copy(Options::new(), source, CopyMime::Text) {
        log::warn!("event=clipboard_write_failed error={err:?}");
    }
}

/// Build a single clipboard result row for `entry` with the given score.
fn clip_row(entry: &Clip, score: i64) -> SearchResult {
    SearchResult {
        id: None,
        source: ResultSource::Clipboard,
        title: preview(entry),
        subtitle: None,
        icon: Some("filetype:clip".to_string()),
        score,
        action: Action::Copy {
            text: Arc::clone(entry),
        },
    }
}

/// Lowercase each Unicode scalar consistently in the query and haystack.
/// This is locale-independent lowercase matching, not full Unicode case folding.
fn lowercase(text: &str) -> String {
    text.chars().flat_map(char::to_lowercase).collect()
}

/// Reuse one searcher and bounded scratch space for every clip in a query.
/// Return the first byte offset in the lowercased text for ranking.
fn matcher(lower: &str) -> impl FnMut(&ClipText) -> Option<usize> + '_ {
    let finder = memchr::memmem::Finder::new(lower);
    let len = lower.len();
    let width = (8 * 1024).max(len.saturating_mul(2));
    let mut scratch = Vec::new();
    move |entry| {
        if len == 0 {
            return Some(0);
        }
        match &entry.search {
            SearchText::Original => return finder.find(entry.text.as_bytes()),
            SearchText::Lowercase(text) => return finder.find(text.as_bytes()),
            SearchText::Ascii => {}
        }
        let mut text = entry.text.as_bytes();
        let mut offset = 0;
        scratch.clear();
        while !text.is_empty() {
            let (block, rest) = text.split_at(text.len().min(width));
            scratch.extend(block.iter().map(u8::to_ascii_lowercase));
            if let Some(pos) = finder.find(&scratch) {
                return Some(offset + pos);
            }
            let discard = scratch.len().saturating_sub(len - 1);
            scratch.copy_within(discard.., 0);
            scratch.truncate(scratch.len() - discard);
            offset += discard;
            text = rest;
        }
        None
    }
}

/// Matched history rows for the unified All scope / browse mix — no
/// informational row, capped to `limit`. An empty `term` browses (most-recent
/// first); a non-empty term keeps substring matches, scored so earlier and more
/// recent matches rank a little higher (Stage 5 normalises across sources).
pub fn matches(history: &[Clip], term: &str, limit: usize) -> Vec<SearchResult> {
    let lower = lowercase(term);
    let mut find = matcher(&lower);
    history
        .iter()
        .enumerate()
        .filter_map(|(i, entry)| {
            let recency = (history.len() as i64 - i as i64).max(0);
            let score = if term.is_empty() {
                recency
            } else {
                let pos = find(entry)?;
                (60 - pos as i64).max(1) + recency
            };
            Some(clip_row(entry, score))
        })
        .take(limit)
        .collect()
}

/// Build result rows from the clipboard history, filtered by `query`.
/// `/all` shows the whole history (unfiltered).
pub fn results(history: &[Clip], query: &str) -> Vec<SearchResult> {
    let lower = if query.trim() == "/all" {
        String::new()
    } else {
        lowercase(query)
    };
    let mut find = matcher(&lower);
    let mut out: Vec<SearchResult> = history
        .iter()
        .filter(|entry| find(entry).is_some())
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
    // Stop after the first extra character even for one very long token.
    let mut line = String::with_capacity(text.len().min(80));
    let mut pending_space = false;
    let mut len = 0;
    for ch in text.chars() {
        if ch.is_whitespace() {
            pending_space = len > 0;
            continue;
        }
        if len + usize::from(pending_space) >= 80 {
            if len == 80 {
                line.pop();
            }
            line.push('…');
            break;
        }
        if pending_space {
            line.push(' ');
            len += 1;
            pending_space = false;
        }
        line.push(ch);
        len += 1;
    }
    line
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn query_paste_is_single_line_and_bounded() {
        assert_eq!(
            read_query_text("Привет\nмир\t!\0".as_bytes()).as_deref(),
            Some("Привет мир !")
        );
        assert!(read_query_text(&b" \n"[..]).is_none());
        assert!(read_query_text(&vec![b'a'; 16 * 1024 + 1][..]).is_none());
    }

    #[test]
    fn search_and_activation_share_the_complete_history_entry() {
        let original = format!("{}\n   конец  ", "INFO\t".repeat(50_000));
        let clip = clip(original.clone());
        let history = [Arc::clone(&clip)];
        let browse = results(&history, " /all ");
        let filtered = results(&history, "info");
        let unified = matches(&history, "коне", 5);
        let selected = filtered[0].clone();
        for row in [&browse[0], &filtered[0], &unified[0], &selected] {
            assert_eq!(row.title.chars().count(), 80);
            let Action::Copy { text } = &row.action else {
                panic!("expected clipboard action");
            };
            assert!(Arc::ptr_eq(text, &clip));
            assert_eq!(text.as_str(), original);
        }
    }

    #[test]
    fn block_search_matches_whole_clip_across_utf8_and_case_boundaries() {
        for needle in ["", "A", "İ", "Яa", "✅cAt", "234", "ß", &"abЙ".repeat(3000)] {
            let lower = lowercase(needle);
            let mut find = matcher(&lower);
            for start in [0, 1, 8189, 8190, 8191, 8192, 16383, 24000, 39115] {
                let text = format!("{}{needle} 1234 ✅Cat 🦀", "x".repeat(start));
                assert_eq!(find(&clip(text.clone())), lowercase(&text).find(&lower));
                let ascii = format!("{}ABCDEF", "x".repeat(start));
                assert_eq!(find(&clip(ascii.clone())), lowercase(&ascii).find(&lower));
            }
            assert_eq!(find(&clip(String::new())), "".find(&lower));
        }
    }

    #[test]
    fn mixed_case_cyrillic_is_found_in_both_search_modes() {
        let clips = [clip("ПрИвЕт мир ЁЖ".to_owned())];
        assert_eq!(matches(&clips, "привет", 5).len(), 1);
        assert!(matches!(
            &results(&clips, "ёж")[0].action,
            Action::Copy { .. }
        ));
        assert_eq!(matches(&clips, "МИР", 5).len(), 1);
        assert_eq!(results(&clips, "missing")[0].title, "No matches");
    }

    #[test]
    fn unified_search_scores_by_first_byte_offset_and_respects_limits() {
        let clips: Vec<Clip> = ["фОО bAr BAR", "BAR", "bar", "other"]
            .map(|s| clip(s.to_owned()))
            .into();
        let hits = matches(&clips, "baR", 2);
        assert_eq!(hits.len(), 2);
        assert_eq!(hits[0].score, 60 - 7 + 4);
        assert_eq!(hits[1].score, 60 + 3);
        assert_eq!(matches(&clips, "Ф", 4).len(), 1);
        assert_eq!(results(&clips, "Бар")[0].title, "No matches");
    }

    #[test]
    fn previews_match_normalized_text_on_both_sides_of_the_cutoff() {
        for length in 76..=83 {
            for tail in ["   ", " xyz", "\t\u{2003}Я", "\n\n🍎", "a"] {
                let text = format!("   {}{tail}", "Ж".repeat(length));
                let normalized = text.split_whitespace().collect::<Vec<_>>().join(" ");
                let expected = if normalized.chars().count() > 80 {
                    format!("{}…", normalized.chars().take(79).collect::<String>())
                } else {
                    normalized
                };
                assert_eq!(preview(&text), expected);
            }
        }
    }

    #[test]
    fn preview_truncates_at_unicode_boundaries_and_collapses_whitespace() {
        assert_eq!(preview("  one\n two\t три "), "one two три");
        assert_eq!(preview(&"Ж".repeat(80)), "Ж".repeat(80));
        assert_eq!(preview(&"Ж".repeat(81)), format!("{}…", "Ж".repeat(79)));
    }
}

#[cfg(test)]
mod bench;

#[cfg(test)]
mod wayland_tests;
