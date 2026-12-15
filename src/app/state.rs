//! Per-opening search state, independent of the compositor and GPU.

use crate::search::{Mode, SearchResult};

pub(super) struct LauncherState {
    /// Current search query text.
    pub(super) query: String,
    /// Text cursor position as a byte offset into `query` (always on a char
    /// boundary). Insert/delete/left/right act here; the caret draws at it.
    pub(super) cursor: usize,
    pub(super) selection_anchor: Option<usize>,
    pub(super) text_drag: bool,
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
        self.text_drag = false;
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
        let range = self.selection_range().unwrap_or(self.cursor..self.cursor);
        let start = range.start;
        self.query.replace_range(range, text);
        self.cursor = start + text.len();
        self.selection_anchor = None;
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
    fn reopening_clears_query_selection_and_pending_completion() {
        let mut state = LauncherState {
            query: "old".into(),
            cursor: 3,
            selection_anchor: Some(0),
            text_drag: true,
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
