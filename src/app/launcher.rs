//! Search, completion, clipboard updates and result selection.

use super::runtime::{EnterProgress, PendingEnter};
use super::{App, SURFACE_HEIGHT};
use crate::renderer::BAR_H;
use crate::search::{Action, Mode, ResultSource, Scope, SearchRequest, SearchResult};
use std::time::{Duration, Instant};

impl App {
    /// Clear a queued activation on deliberate interaction or loss of focus.
    pub(super) fn cancel_deferred_enter(&mut self) {
        if self.input.clear_enter() {
            self.refresh();
        }
    }

    pub(super) fn enter_selected(&mut self) {
        if self.activation.pending() || self.input.pending_enter.is_some() {
            return;
        }
        let was_expired = std::mem::take(&mut self.input.enter_expired);
        let result = self.launcher.results.get(self.launcher.selected);
        // An already visible app in All can be launched immediately. A
        // calculator or explicitly selected row also need not wait for ranking.
        let immediate = result.is_some_and(|row| {
            row.is_selectable()
                && (self.launcher.selected != 0
                    || row.source == ResultSource::Calculator
                    || (self.launcher.mode == Mode::All && row.source == ResultSource::App))
        });
        if !immediate
            && self.search.pending()
            && matches!(
                self.launcher.mode,
                Mode::All | Mode::Files | Mode::Clipboard
            )
        {
            self.input.pending_enter = Some(PendingEnter::new(
                self.launcher.mode,
                &self.launcher.query,
                Instant::now(),
            ));
            self.refresh();
            return;
        }
        let result = result.filter(|row| row.is_selectable()).cloned();
        if was_expired {
            self.refresh();
        }
        if let Some(result) = result {
            self.activate_result(result);
        }
    }

    fn finish_deferred_enter(&mut self) {
        let Some(request) = &self.input.pending_enter else {
            return;
        };
        let progress = request.progress(
            self.launcher.mode,
            &self.launcher.query,
            self.search.pending(),
            Instant::now(),
        );
        if progress == EnterProgress::Wait {
            return;
        }
        self.input.pending_enter = None;
        self.input.enter_expired = progress == EnterProgress::Expired;
        if progress == EnterProgress::Activate {
            self.launcher.selected = self.launcher.first_selectable();
            let result = self
                .launcher
                .results
                .get(self.launcher.selected)
                .filter(|row| row.is_selectable())
                .cloned();
            self.refresh();
            if let Some(result) = result {
                self.activate_result(result);
            }
        } else {
            self.refresh();
        }
    }

    /// Keyboard navigation snaps the scroll into place immediately.
    pub(super) fn move_selection(&mut self, delta: i32) {
        if self.modes.merging {
            return;
        }
        self.scroll.drag = None;
        let n = self.launcher.results.len() as i32;
        let step = if delta < 0 { -1 } else { 1 };
        // Step in the requested direction, skipping non-selectable rows
        // (separators/info). Bail if there's no selectable row that way.
        let mut i = self.launcher.selected as i32;
        loop {
            i += step;
            if i < 0 || i >= n {
                return;
            }
            if self.launcher.results[i as usize].is_selectable() {
                self.launcher.selected = i as usize;
                break;
            }
        }
        // Restart the selection lift (icon/tile grow + hint slide) from zero.
        self.feedback.sel_grow = 0.0;
        self.feedback.sel_anim = Instant::now();
        self.scroll_into_view();
        self.scroll.offset = self.scroll.target;
        self.refresh();
    }

    /// Persist any pending personal-usage changes. Driven from the idle tick so
    /// disk I/O stays off the Enter → launch path (it's a no-op unless a recent
    /// activation left the store dirty).
    pub fn flush_usage(&mut self) {
        self.search.flush_usage();
    }

    /// Drain completed reads without waiting on the selection owner.
    pub fn tick_clipboard(&mut self, monitor: &crate::clipboard::Monitor) {
        self.tick_paste();
        let Some(history) = monitor.take() else {
            return;
        };
        self.clipboard_history = history;
        if self.launcher.mode == Mode::Clipboard && self.ui.is_some() && !self.mode_chooser_active()
        {
            self.on_query_changed();
        }
    }

    fn tick_paste(&mut self) {
        use std::sync::mpsc::TryRecvError;
        let Some(pending) = &self.input.pending_paste else {
            return;
        };
        let text = match pending.try_recv() {
            Ok(text) => text,
            Err(TryRecvError::Empty) => return,
            Err(TryRecvError::Disconnected) => None,
        };
        self.input.pending_paste = None;
        if self.input.paste_cancelled
            || self.ui.is_none()
            || self.transition.close_anim.is_some()
            || self.modes.tab_input_locked
        {
            return;
        }
        if let Some(text) = text {
            self.launcher.replace_selection(&text);
            self.on_query_changed();
        }
    }

    /// Replace the query with `text`, move the cursor to the end, and re-run the
    /// search — used to accept an inline `in:` completion.
    pub(super) fn fill_query(&mut self, text: String) {
        self.launcher.cancel_text_drag();
        self.launcher.query = text;
        self.launcher.selection_anchor = None;
        self.launcher.cursor = self.launcher.query.len();
        self.on_query_changed();
    }

    /// Prefix completion follows the current keyboard selection. Do not
    /// replace fuzzy queries, explicit filters or clipboard content.
    pub(super) fn result_completion(&self) -> Option<(String, String)> {
        if self.launcher.collapsing
            || self.mode_chooser_active()
            || self.launcher.selection_range().is_some()
            || self.launcher.cursor != self.launcher.query.len()
            || !self.launcher.ghost_tail.is_empty()
            || self.launcher.query.trim().is_empty()
            || self.launcher.query.trim() != self.launcher.query
        {
            return None;
        }
        let req = SearchRequest::build(self.launcher.mode, &self.launcher.query);
        if !matches!(req.scope, Scope::None) || req.extension.is_some() {
            return None;
        }
        let result = self.launcher.results.get(self.launcher.selected)?;
        if !matches!(result.source, ResultSource::App | ResultSource::FileName)
            || !matches!(&result.action, Action::Launch { .. } | Action::Open { .. })
        {
            return None;
        }
        let tail = completion_suffix(&self.launcher.query, &result.title)?;
        Some((tail, result.title.clone()))
    }

    /// Recompute the inline `in:<dir>` completion for the current query. Sets
    /// `ghost_tail` (dim suffix shown after the query) and `ghost_accept` (the
    /// full text `→` fills in), or clears both when no completion applies. Only
    /// active in file-searching modes with the caret at the end of the line.
    pub(super) fn update_ghost(&mut self) {
        self.launcher.ghost_tail = String::new();
        self.launcher.ghost_accept = None;
        if !matches!(self.launcher.mode, Mode::All | Mode::Files)
            || self.launcher.selection_range().is_some()
            || self.launcher.cursor != self.launcher.query.len()
        {
            return;
        }
        let Scope::Suggest(partial) =
            SearchRequest::build(self.launcher.mode, &self.launcher.query).scope
        else {
            return;
        };
        let Some(full) = self.search.completion(&partial) else {
            return;
        };
        // `complete_dir` extends `partial`; the ghost is the added suffix. (A
        // case-insensitive match may not extend it verbatim → no ghost then.)
        let Some(tail) = full.strip_prefix(partial.as_str()) else {
            return;
        };
        if tail.is_empty() {
            return;
        }
        self.launcher.ghost_tail = tail.to_string();
        // Accept drills one level: keep it a still-typing scope (trailing "/")
        // so → can be pressed again; a space then commits the scope. Quote paths
        // with spaces (reopen the quote so it stays in the "typing" state).
        self.launcher.ghost_accept = Some(if full.contains(' ') {
            format!("in:\"{full}/")
        } else {
            format!("in:{full}/")
        });
    }

    /// Compute the result list for the current query + mode (no side effects):
    /// the command palette, clipboard history, the empty-query browse listing, or
    /// a normal ranked search.
    fn compute_results(&self) -> Vec<SearchResult> {
        let q = self.launcher.query.trim();
        // Auto-calculator: an obvious math expression stands on its own — just the
        // answer card, with no file/app/clipboard matches below it.
        if let Some(calc_row) = crate::search::calc_auto(q) {
            return vec![calc_row];
        }
        // While typing an `in:<dir>` scope, the inline ghost handles completion —
        // no result rows (and no "No results"); the panel stays a bar.
        if matches!(self.launcher.mode, Mode::All | Mode::Files)
            && matches!(
                SearchRequest::build(self.launcher.mode, q).scope,
                Scope::Suggest(_)
            )
        {
            return Vec::new();
        }
        let mut results = if q.is_empty() {
            // Useful empty state (all modes): recent items, a separator, then
            // everything else in the mode. Not the same as `/all`.
            self.search
                .browse(self.launcher.mode, &self.clipboard_history)
        } else if self.launcher.mode == Mode::Clipboard {
            // Typed clipboard queries are evaluated off the UI thread.
            self.search.clipboard_results()
        } else {
            self.search.query(self.launcher.mode, &self.launcher.query)
        };
        // Empty state: a non-blank query with no matches shows a message row.
        if results.is_empty() && !q.is_empty() {
            results.push(SearchResult::info("No results", None));
        }
        results
    }

    /// Re-run the search after the query changed, resize the panel and redraw.
    pub(super) fn on_query_changed(&mut self) {
        if self.input.enter_expired
            || self
                .input
                .pending_enter
                .as_ref()
                .is_some_and(|request| !request.matches(self.launcher.mode, &self.launcher.query))
        {
            self.input.clear_enter();
        }
        self.activation.dismiss();
        self.scroll.drag = None;
        if self.modes.merging && self.modes.merge_list_height > BAR_H {
            // Do not change the height endpoint or replace rows mid-morph.
            self.modes.merge_query_dirty = true;
            self.retarget_merge(0.0);
            self.refresh();
            return;
        }
        if self.mode_chooser_active() && !self.modes.merging {
            self.close_mode_chooser(false, true);
            return;
        }
        // The open stretch is an entrance flourish; once the user starts editing
        // (which grows/collapses the list), snap it to rest so the two don't
        // fight — otherwise the list stretches horizontally as it expands.
        self.end_intro();
        self.launcher.cursor = self.launcher.cursor.min(self.launcher.query.len());
        self.search.begin(
            self.launcher.mode,
            &self.launcher.query,
            &self.clipboard_history,
        );
        self.apply_results(false);
    }

    pub fn search_ready_fd(&self) -> Option<std::os::fd::BorrowedFd<'_>> {
        self.search.ready_fd()
    }

    pub fn tick_search(&mut self) {
        self.search.drain_ready();
        if self.mode_chooser_active() || self.modes.merging || self.transition.close_anim.is_some()
        {
            return;
        }
        if self.search.poll(self.launcher.mode)
            && self.ui.is_some()
            && (!self.launcher.query.is_empty() || !self.launcher.results.is_empty())
        {
            self.apply_results(true);
        }
        if self.ui.is_some() {
            self.finish_deferred_enter();
        }
    }

    fn apply_results(&mut self, background: bool) {
        self.update_ghost();
        if background
            && (self.launcher.query.starts_with("in:")
                && matches!(
                    SearchRequest::build(self.launcher.mode, &self.launcher.query).scope,
                    Scope::Suggest(_)
                ))
        {
            self.refresh();
            return;
        }
        let mut new_results = self.compute_results();
        // The browse separator is a marker, not a real row: record where it sits
        // (the divider draws on that row boundary) and drop it so it takes no
        // vertical space. Removing it leaves the boundary index pointing at the
        // first "all" row.
        let old_separator = self.launcher.separator_before;
        self.launcher.separator_before = new_results
            .iter()
            .position(|r| r.source == ResultSource::Separator);
        new_results.retain(|r| r.source != ResultSource::Separator);
        // A divider sits just below the calculator field when other results
        // follow it (so the answer reads as its own block under the search bar).
        if self.launcher.separator_before.is_none()
            && new_results
                .first()
                .is_some_and(|r| r.source == ResultSource::Calculator)
            && new_results.len() > 1
        {
            self.launcher.separator_before = Some(1);
        }

        if new_results.is_empty() {
            // No list: keep the ordinary compact close.
            if self.modes.merging {
                self.modes.merging = false;
                self.modes.merge_list_height = BAR_H;
                self.modes.from = self.modes.position;
                self.modes.started = Instant::now();
            }
            // Nothing to show → collapse. Keep the current rows mounted for
            // rendering so the panel tweens shut *with* its rows (no teleport);
            // they're discarded when the collapse finishes (tick_panel).
            if !self.launcher.results.is_empty() {
                self.launcher.separator_before = old_separator;
                self.launcher.render_rows = std::mem::take(&mut self.launcher.results);
                self.launcher.collapsing = true;
            }
            self.feedback.revealing = false;
            self.feedback.caret_clock = Instant::now();
            self.set_panel_target(SURFACE_HEIGHT as f32);
            self.refresh();
            return;
        }

        let opening_list = self.launcher.results.is_empty();
        self.launcher.collapsing = false;
        self.launcher.render_rows.clear();
        // Preserve a deliberate selection if an asynchronous result arrives
        // while the user is navigating. Keep normal ranking for the default.
        let keep = background
            && (self.launcher.selected != 0
                || self.feedback.hovered_row.is_some()
                || self.scroll.target > 0.0);
        let selection = self
            .launcher
            .results
            .get(self.launcher.selected)
            .filter(|_| keep)
            .and_then(|old| {
                new_results
                    .iter()
                    .position(|row| match (&old.action, &row.action) {
                        (Action::Copy { text: a }, Action::Copy { text: b }) => {
                            std::sync::Arc::ptr_eq(a, b)
                        }
                        _ => old.id.is_some() && old.id == row.id,
                    })
            });
        self.launcher.results = new_results;
        self.launcher.selected = selection.unwrap_or_else(|| self.launcher.first_selectable());
        // The results changed under the pointer; drop any stale hover (a real
        // mouse move re-establishes it).
        self.feedback.hovered_row = None;
        // Re-filter keeps the lift at full (no per-keystroke pop).
        self.feedback.sel_grow = 1.0;
        self.feedback.sel_anim = Instant::now() - Duration::from_secs(1);
        if selection.is_some() {
            self.scroll_into_view();
        } else {
            self.scroll.offset = 0.0;
            self.scroll.target = 0.0;
            self.scroll.end_pinned = false;
        }
        if !background {
            self.feedback.caret_clock = Instant::now();
        }
        // The merge owns its reversible reveal. Ordinary compact-to-list
        // expansions reveal every time; re-filtering a mounted list does not
        // restart the reveal or jump to full opacity mid-animation.
        if self.modes.merging {
            self.feedback.revealing = false;
            self.feedback.reveal_armed = false;
        } else if self.feedback.reveal_armed || opening_list {
            self.feedback.revealing = true;
            self.feedback.reveal_anim = Instant::now();
            self.feedback.reveal_armed = false;
        }
        // Push the calculator answer to the renderer first so its wrapped height
        // is measured before `sync_panel` sizes the panel to fit it.
        self.push_calc_answer();
        self.sync_panel();
    }
}
/// Case-insensitive prefix without slicing a UTF-8 string at a byte
/// boundary inferred from another string.
fn completion_suffix(query: &str, title: &str) -> Option<String> {
    if query.is_empty() || title.contains(['\n', '\r']) {
        return None;
    }
    let mut chars = title.char_indices();
    let mut end = 0;
    for q in query.chars() {
        let (i, t) = chars.next()?;
        if !q.to_lowercase().eq(t.to_lowercase()) {
            return None;
        }
        end = i + t.len_utf8();
    }
    let tail = title.get(end..)?;
    (!tail.is_empty()).then(|| tail.to_owned())
}
#[cfg(test)]
mod inline_completion_tests {
    use super::completion_suffix;
    #[test]
    fn matches_prefix_only() {
        assert_eq!(completion_suffix("dis", "Discord").as_deref(), Some("cord"));
        assert_eq!(
            completion_suffix("ПРА", "Практика.docx").as_deref(),
            Some("ктика.docx")
        );
        assert_eq!(completion_suffix("dsc", "Discord"), None);
        assert_eq!(completion_suffix("Discord", "Discord"), None);
        assert_eq!(completion_suffix("", "Discord"), None);
        assert_eq!(completion_suffix("a", "a\nb"), None);
    }
}
