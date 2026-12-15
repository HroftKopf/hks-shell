//! Per-opening search state, independent of the compositor and GPU.

use crate::search::{Mode, SearchResult};
use std::ops::Range;
use std::time::{Duration, Instant};

const DOUBLE_CLICK_TIME: Duration = Duration::from_millis(400);
const DOUBLE_CLICK_DISTANCE: f32 = 5.0;

#[derive(Clone, Copy)]
struct TextClick {
    time: Instant,
    x: f32,
    y: f32,
}

impl TextClick {
    fn near(self, x: f32, y: f32) -> bool {
        (self.x - x).hypot(self.y - y) <= DOUBLE_CLICK_DISTANCE
    }
}

pub(super) struct LauncherState {
    /// Current search query text.
    pub(super) query: String,
    /// Text cursor position as a byte offset into `query` (always on a char
    /// boundary). Insert/delete/left/right act here; the caret draws at it.
    pub(super) cursor: usize,
    pub(super) selection_anchor: Option<usize>,
    pub(super) text_drag: bool,
    last_text_click: Option<TextClick>,
    word_drag: Option<Range<usize>>,
    /// Active search scope (Apps/Files), switched with Tab.
    pub(super) mode: Mode,
    pub(super) results: Vec<SearchResult>,
    /// Rows kept mounted purely for rendering while the panel collapses (so a
    /// cleared query tweens shut with its rows, not an empty box). Non-empty
    /// only during a collapse; `results` is what input/target height act on.
    pub(super) render_rows: Vec<SearchResult>,
    pub(super) collapsing: bool,
    pub(super) selected: usize,
    /// Row index the browse "recent | all" divider line is drawn before, or
    /// `None` when there's no separator (the marker row is stripped from the
    /// list so it takes no space; the line sits on the row boundary instead).
    pub(super) separator_before: Option<usize>,
    /// Inline `in:<dir>` completion. `ghost_tail` is the dim suffix drawn after
    /// the query; `ghost_accept` is the full query text `→` (at line end) fills
    /// in. Both cleared when no completion applies.
    pub(super) ghost_tail: String,
    pub(super) ghost_accept: Option<String>,
}

impl Default for LauncherState {
    fn default() -> Self {
        Self {
            query: String::new(),
            cursor: 0,
            selection_anchor: None,
            text_drag: false,
            last_text_click: None,
            word_drag: None,
            mode: Mode::All,
            results: Vec::new(),
            render_rows: Vec::new(),
            collapsing: false,
            selected: 0,
            separator_before: None,
            ghost_tail: String::new(),
            ghost_accept: None,
        }
    }
}

impl LauncherState {
    /// Retain the query and row allocations across repeated opens.
    pub(super) fn reset(&mut self) {
        self.query.clear();
        self.cursor = 0;
        self.selection_anchor = None;
        self.cancel_text_drag();
        self.mode = Mode::All;
        self.results.clear();
        self.render_rows.clear();
        self.collapsing = false;
        self.selected = 0;
        self.separator_before = None;
        self.ghost_tail.clear();
        self.ghost_accept = None;
    }

    /// Movement and deletion must use the same UTF-8 byte boundaries.
    pub(super) fn adjacent_cursor(&self, dir: i32) -> usize {
        if dir < 0 {
            self.query[..self.cursor]
                .char_indices()
                .next_back()
                .map_or(0, |(i, _)| i)
        } else {
            self.query[self.cursor..]
                .char_indices()
                .nth(1)
                .map_or(self.query.len(), |(i, _)| self.cursor + i)
        }
    }
    /// Previous word boundary: skip trailing whitespace, then one run of
    /// word characters or punctuation. Return a UTF-8 byte offset.
    pub(super) fn previous_word(&self) -> usize {
        let prefix = self.query[..self.cursor].trim_end_matches(char::is_whitespace);
        let Some(last) = prefix.chars().next_back() else {
            return 0;
        };
        let is_word = |ch: char| ch.is_alphanumeric() || ch == '_';
        let word = is_word(last);
        prefix
            .char_indices()
            .rev()
            .find(|&(_, ch)| ch.is_whitespace() || is_word(ch) != word)
            .map_or(0, |(i, ch)| i + ch.len_utf8())
    }

    pub(super) fn selection_range(&self) -> Option<std::ops::Range<usize>> {
        let anchor = self.selection_anchor?;
        (anchor != self.cursor).then(|| anchor.min(self.cursor)..anchor.max(self.cursor))
    }

    pub(super) fn place_cursor(&mut self, pos: usize, extend: bool) {
        let mut pos = pos.min(self.query.len());
        while !self.query.is_char_boundary(pos) {
            pos -= 1;
        }
        if extend {
            self.selection_anchor.get_or_insert(self.cursor);
        } else {
            self.selection_anchor = None;
        }
        self.cursor = pos;
    }

    pub(super) fn next_word(&self) -> usize {
        let tail = &self.query[self.cursor..];
        let trimmed = tail.trim_start_matches(char::is_whitespace);
        let Some(first) = trimmed.chars().next() else {
            return self.query.len();
        };
        let is_word = |ch: char| ch.is_alphanumeric() || ch == '_';
        let word = is_word(first);
        let start = self.cursor + tail.len() - trimmed.len();
        trimmed
            .char_indices()
            .find(|&(_, ch)| ch.is_whitespace() || is_word(ch) != word)
            .map_or(self.query.len(), |(i, _)| start + i)
    }

    pub(super) fn replace_selection(&mut self, text: &str) {
        self.cancel_text_drag();
        let range = self.selection_range().unwrap_or(self.cursor..self.cursor);
        let start = range.start;
        self.query.replace_range(range, text);
        self.cursor = start + text.len();
        self.selection_anchor = None;
    }

    /// Word or punctuation run at a UTF-8 caret boundary.
    fn word_range_at(&self, pos: usize) -> Range<usize> {
        if self.query.is_empty() {
            return 0..0;
        }
        let mut pos = pos.min(self.query.len());
        while !self.query.is_char_boundary(pos) {
            pos -= 1;
        }
        let class = |ch: char| {
            if ch.is_alphanumeric() || ch == '_' {
                0
            } else if ch.is_whitespace() {
                1
            } else {
                2
            }
        };
        let previous = self.query[..pos].char_indices().next_back();
        let next = self.query[pos..].chars().next();
        // A hit on the right half of the final letter returns the boundary
        // after that letter. Prefer the word on the left at that boundary.
        if let Some((i, ch)) = previous
            && (next.is_none() || (class(ch) == 0 && next.is_some_and(|c| class(c) != 0)))
        {
            pos = i;
        }
        let kind = class(self.query[pos..].chars().next().unwrap_or(' '));
        let start = self.query[..pos]
            .char_indices()
            .rev()
            .find(|&(_, ch)| class(ch) != kind)
            .map_or(0, |(i, ch)| i + ch.len_utf8());
        let end = self.query[pos..]
            .char_indices()
            .find(|&(_, ch)| class(ch) != kind)
            .map_or(self.query.len(), |(i, _)| pos + i);
        start..end
    }

    pub(super) fn begin_text_drag(
        &mut self,
        pos: usize,
        x: f32,
        y: f32,
        now: Instant,
        extend: bool,
    ) {
        let double = !extend
            && self.last_text_click.is_some_and(|click| {
                now.saturating_duration_since(click.time) <= DOUBLE_CLICK_TIME && click.near(x, y)
            });
        self.word_drag = None;
        self.last_text_click = if double || extend {
            None
        } else {
            Some(TextClick { time: now, x, y })
        };
        if double {
            let word = self.word_range_at(pos);
            self.selection_anchor = Some(word.start);
            self.cursor = word.end;
            self.word_drag = Some(word);
        } else {
            self.place_cursor(pos, extend);
            self.selection_anchor.get_or_insert(self.cursor);
        }
        self.text_drag = true;
    }

    pub(super) fn drag_text(&mut self, pos: usize, x: f32, y: f32) {
        if self.last_text_click.is_some_and(|click| !click.near(x, y)) {
            self.last_text_click = None;
        }
        if let Some(word) = self.word_drag.clone() {
            if pos < word.start {
                self.selection_anchor = Some(word.end);
                self.cursor = self.word_range_at(pos).start;
            } else if pos > word.end {
                self.selection_anchor = Some(word.start);
                self.cursor = self.word_range_at(pos).end;
            } else {
                self.selection_anchor = Some(word.start);
                self.cursor = word.end;
            }
        } else {
            self.place_cursor(pos, true);
            if self.selection_range().is_some() {
                self.last_text_click = None;
            }
        }
    }

    pub(super) fn finish_text_drag(&mut self) {
        self.text_drag = false;
        self.word_drag = None;
    }

    pub(super) fn cancel_text_drag(&mut self) {
        self.finish_text_drag();
        self.last_text_click = None;
    }

    /// First selectable row (skips separators / info rows), or 0 if none.
    pub(super) fn first_selectable(&self) -> usize {
        self.results
            .iter()
            .position(|r| r.is_selectable())
            .unwrap_or(0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cursor_offsets_stay_on_utf8_boundaries() {
        let mut state = LauncherState {
            query: "яλ🚀a".into(),
            ..Default::default()
        };
        for (cursor, prev, next) in [(0, 0, 2), (2, 0, 4), (4, 2, 8), (8, 4, 9), (9, 8, 9)] {
            state.cursor = cursor;
            assert_eq!(state.adjacent_cursor(-1), prev);
            assert_eq!(state.adjacent_cursor(1), next);
        }
    }

    #[test]
    fn word_deletion_respects_unicode_and_punctuation() {
        let mut state = LauncherState {
            query: "привет, мир  ".into(),
            ..Default::default()
        };
        state.cursor = state.query.len();
        assert_eq!(&state.query[state.previous_word()..], "мир  ");
        state.cursor = state.previous_word();
        assert_eq!(state.previous_word(), "привет".len());
        state.cursor = state.previous_word();
        assert_eq!(state.previous_word(), 0);
        state.cursor = 0;
        assert_eq!(state.previous_word(), 0);
    }

    #[test]
    fn word_navigation_and_selection_are_utf8_safe() {
        let mut state = LauncherState {
            query: "привет мир 🚀".into(),
            ..Default::default()
        };
        state.place_cursor(state.next_word(), true);
        assert_eq!(&state.query[state.selection_range().unwrap()], "привет");
        state.place_cursor(state.next_word(), true);
        assert_eq!(&state.query[state.selection_range().unwrap()], "привет мир");
        state.replace_selection("да");
        assert_eq!(state.query, "да 🚀");
        assert_eq!(state.cursor, "да".len());
        assert!(state.selection_range().is_none());
        state.place_cursor(state.next_word(), false);
        assert_eq!(state.cursor, state.query.len());
        state.place_cursor(state.previous_word(), true);
        assert_eq!(&state.query[state.selection_range().unwrap()], "🚀");
        state.replace_selection("");
        assert_eq!(state.query, "да ");
    }

    #[test]
    fn double_click_selects_word_and_release_preserves_it() {
        let mut state = LauncherState {
            query: "привет мир".into(),
            ..Default::default()
        };
        let now = Instant::now();
        state.begin_text_drag(4, 70.0, 27.0, now, false);
        state.drag_text(4, 70.0, 27.0);
        state.finish_text_drag();
        state.begin_text_drag(4, 71.0, 27.0, now + Duration::from_millis(150), false);
        assert_eq!(&state.query[state.selection_range().unwrap()], "привет");
        state.drag_text(4, 71.0, 27.0);
        state.finish_text_drag();
        assert_eq!(&state.query[state.selection_range().unwrap()], "привет");
        state.replace_selection("да");
        assert_eq!(state.query, "да мир");
    }

    #[test]
    fn double_click_requires_nearby_press_and_no_previous_drag() {
        let mut state = LauncherState {
            query: "one two".into(),
            ..Default::default()
        };
        let now = Instant::now();
        state.begin_text_drag(1, 50.0, 27.0, now, false);
        state.drag_text(3, 70.0, 27.0);
        state.finish_text_drag();
        state.begin_text_drag(2, 60.0, 27.0, now + Duration::from_millis(100), false);
        assert!(state.selection_range().is_none());
        state.finish_text_drag();
        state.begin_text_drag(5, 95.0, 27.0, now + Duration::from_millis(200), false);
        assert!(state.selection_range().is_none());
        state.finish_text_drag();
        state.begin_text_drag(5, 95.0, 27.0, now + Duration::from_millis(700), false);
        assert!(state.selection_range().is_none());
    }

    #[test]
    fn reopening_clears_query_selection_and_pending_completion() {
        let mut state = LauncherState {
            query: "old".into(),
            cursor: 3,
            selection_anchor: Some(0),
            text_drag: true,
            last_text_click: None,
            word_drag: None,
            mode: Mode::Files,
            selected: 1,
            results: vec![SearchResult::info("No results", None)],
            render_rows: vec![SearchResult::info("old", None)],
            collapsing: true,
            separator_before: Some(1),
            ghost_tail: "tail".into(),
            ghost_accept: Some("oldtail".into()),
        };
        let capacity = state.query.capacity();
        state.reset();
        assert!(state.mode == Mode::All);
        assert!(state.query.is_empty() && state.cursor == 0);
        assert!(state.selection_anchor.is_none() && !state.text_drag);
        assert_eq!(state.query.capacity(), capacity);
        assert!(state.results.is_empty() && state.render_rows.is_empty());
        assert!(!state.collapsing && state.selected == 0);
        assert!(state.separator_before.is_none());
        assert!(state.ghost_tail.is_empty() && state.ghost_accept.is_none());
    }
}
