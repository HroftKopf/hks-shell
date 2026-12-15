//! Clipboard integration via wlr-data-control (wl-clipboard-rs): read the
//! current selection to build history, and set it (Enter re-copies; `/c` too).
//! Setting spawns a background thread that serves the selection — no fork.

use std::io::Read;
use std::sync::Arc;
use std::sync::mpsc::{Receiver, sync_channel};
use std::time::Duration;

use wl_clipboard_rs::copy::{self, MimeType as CopyMime, Options, Source};
use wl_clipboard_rs::paste::{ClipboardType, MimeType, Seat, get_contents, get_mime_types};

use crate::search::{Action, ResultSource, SearchResult};

/// History and every result snapshot share the received String, including
/// while the old and new lists coexist on a query change.
pub type Clip = Arc<String>;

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

pub fn update_history(history: &mut Vec<Clip>, updates: &Receiver<Option<String>>) -> bool {
    let mut changed = false;
    for text in updates.try_iter().flatten() {
        let clip = match history.iter().position(|entry| entry.as_str() == text) {
            Some(0) => continue,
            Some(i) => history.remove(i),
            None => Arc::new(text),
        };
        history.insert(0, clip);
        history.truncate(50);
        changed = true;
    }
    changed
}

/// Current clipboard text, or `None` if empty / not text / unavailable.
fn current() -> Option<String> {
    const MAX_HISTORY_BYTES: u64 = 1024 * 1024;
    // The polling API makes separate connections for MIME inspection and
    // reading. Check again afterwards; the event-driven monitor must eventually
    // inspect and receive from the same offer to eliminate this race.
    if !history_offer_allowed() {
        return None;
    }
    let (reader, _) =
        get_contents(ClipboardType::Regular, Seat::Unspecified, MimeType::Text).ok()?;
    let text = read_history_text(reader, MAX_HISTORY_BYTES)?;
    history_offer_allowed().then_some(text)
}

fn history_offer_allowed() -> bool {
    get_mime_types(ClipboardType::Regular, Seat::Unspecified).is_ok_and(|types| {
        !types.iter().any(|mime| {
            mime.eq_ignore_ascii_case("x-kde-passwordManagerHint")
                || mime.eq_ignore_ascii_case("application/x-kde-passwordManagerHint")
        })
    })
}

fn read_history_text(reader: impl Read, limit: u64) -> Option<String> {
    let mut bytes = Vec::new();
    reader.take(limit + 1).read_to_end(&mut bytes).ok()?;
    if bytes.len() as u64 > limit {
        return None;
    }
    let text = String::from_utf8_lossy(&bytes).into_owned();
    (!text.trim().is_empty()).then_some(text)
}

/// Read the live selection for Ctrl+V on a background thread. Unlike history,
/// this is an explicit user action and does not rely on a stale sample.
pub fn read_query_async() -> Receiver<Option<String>> {
    let (tx, rx) = sync_channel(1);
    std::thread::spawn(move || {
        let text = get_contents(ClipboardType::Regular, Seat::Unspecified, MimeType::Text)
            .ok()
            .and_then(|(reader, _)| read_query_text(reader));
        let _ = tx.send(text);
    });
    rx
}

fn read_query_text(reader: impl Read) -> Option<String> {
    const MAX_QUERY_PASTE: u64 = 16 * 1024;
    let mut bytes = Vec::new();
    reader
        .take(MAX_QUERY_PASTE + 1)
        .read_to_end(&mut bytes)
        .ok()?;
    if bytes.len() as u64 > MAX_QUERY_PASTE {
        return None;
    }
    let text = String::from_utf8_lossy(&bytes);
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
        eprintln!("clipboard set failed: {err}");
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
fn matcher(lower: &str) -> impl FnMut(&str) -> Option<usize> + '_ {
    let finder = memchr::memmem::Finder::new(lower);
    let len = lower.len();
    let width = (8 * 1024).max(len.saturating_mul(2));
    let mut scratch = Vec::new();
    move |mut text| {
        if len == 0 {
            return Some(0);
        }
        let mut offset = 0;
        scratch.clear();
        while !text.is_empty() {
            let mut end = text.len().min(width);
            while !text.is_char_boundary(end) {
                end -= 1;
            }
            let (block, rest) = text.split_at(end);
            if block.is_ascii() {
                scratch.extend(block.bytes().map(|b| b.to_ascii_lowercase()));
            } else {
                for ch in block.chars().flat_map(char::to_lowercase) {
                    let mut buf = [0; 4];
                    scratch.extend_from_slice(ch.encode_utf8(&mut buf).as_bytes());
                }
            }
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
    fn history_rejects_oversized_entries_without_truncating() {
        assert_eq!(read_history_text(&b"abcd"[..], 4).as_deref(), Some("abcd"));
        assert!(read_history_text(&b"abcde"[..], 4).is_none());
        assert!(read_history_text(&b"  "[..], 4).is_none());
    }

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
    fn a_stalled_selection_does_not_block_history() {
        let (ready, started) = sync_channel(1);
        let (resume, gate) = sync_channel(0);
        let updates = watch(Duration::ZERO, move || {
            ready.send(()).ok()?;
            gate.recv().ok()?;
            Some("selection".into())
        });
        started.recv_timeout(Duration::from_secs(5)).unwrap();
        let mut history = vec![Arc::new("previous".to_owned())];
        assert!(!update_history(&mut history, &updates));
        assert_eq!(history.len(), 1);
        assert_eq!(history[0].as_str(), "previous");
        resume.send(()).unwrap();
        started.recv_timeout(Duration::from_secs(5)).unwrap();
        assert!(update_history(&mut history, &updates));
        assert_eq!(history.len(), 2);
        assert_eq!(history[0].as_str(), "selection");
        assert_eq!(history[1].as_str(), "previous");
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
        assert_eq!(history[0].as_str(), "9");
        assert_eq!(history[1].as_str(), "54");
        assert_eq!(history.iter().filter(|s| s.as_str() == "9").count(), 1);
        tx.send(None).unwrap();
        tx.send(Some("9".into())).unwrap();
        assert!(!update_history(&mut history, &rx));
    }

    #[test]
    fn search_and_activation_share_the_complete_history_entry() {
        let original = format!("{}\n   конец  ", "INFO\t".repeat(50_000));
        let clip = Arc::new(original.clone());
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
                assert_eq!(find(&text), lowercase(&text).find(&lower));
            }
            assert_eq!(find(""), "".find(&lower));
        }
    }

    #[test]
    fn mixed_case_cyrillic_is_found_in_both_search_modes() {
        let clips = [Arc::new("ПрИвЕт мир ЁЖ".to_owned())];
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
            .map(|s| Arc::new(s.to_owned()))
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
