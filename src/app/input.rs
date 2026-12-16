//! Keyboard, pointer and seat events, including repeat and hit testing.

use super::{App, UI_SCALE};
use crate::renderer::{BAR_H, RESULTS_TOP, ROW_H, row_at};
use crate::search::{Action, ResultSource};
use smithay_client_toolkit::seat::keyboard::{
    KeyEvent, KeyboardHandler, Keysym, Modifiers, RawModifiers, RepeatInfo,
};
use smithay_client_toolkit::seat::pointer::{PointerEvent, PointerEventKind, PointerHandler};
use smithay_client_toolkit::seat::{Capability, SeatHandler, SeatState};
use smithay_client_toolkit::shell::WaylandSurface;
use std::time::{Duration, Instant};
use wayland_client::protocol::{wl_keyboard, wl_pointer, wl_seat, wl_surface};
use wayland_client::{Connection, QueueHandle};
use wayland_protocols::wp::cursor_shape::v1::client::wp_cursor_shape_device_v1::Shape;

impl App {
    /// Apply a key press to the search query. Shared by press and key-repeat.
    fn handle_key(&mut self, event: &KeyEvent) {
        if self.transition.close_anim.is_some() || self.modes.tab_input_locked {
            return;
        }
        self.launcher.cancel_text_drag();
        if self.input.keyboard_ctrl {
            match event.keysym {
                Keysym::a | Keysym::A => {
                    self.launcher.place_cursor(0, false);
                    self.place_text_cursor(self.launcher.query.len(), true);
                    return;
                }
                Keysym::c | Keysym::C | Keysym::x | Keysym::X => {
                    if let Some(range) = self.launcher.selection_range() {
                        crate::clipboard::set(&self.launcher.query[range]);
                        if matches!(event.keysym, Keysym::x | Keysym::X) {
                            self.launcher.replace_selection("");
                            self.on_query_changed();
                        }
                    }
                    return;
                }
                _ => {}
            }
        }
        if self.input.keyboard_ctrl && matches!(event.keysym, Keysym::v | Keysym::V) {
            if self.input.pending_paste.is_none() {
                self.input.pending_paste = Some(crate::clipboard::read_query_async());
                self.input.paste_cancelled = false;
            }
            return;
        }
        match event.keysym {
            Keysym::Escape => {
                if crate::perf::scripted() {
                    eprintln!("[profile] lifecycle reason=escape");
                }
                self.hide();
            }
            Keysym::Return | Keysym::KP_Enter => {
                if self.mode_chooser_active() {
                    self.close_mode_chooser(false, true);
                    return;
                }
                // Wait briefly for the current query's default result.
                if self.search.pending()
                    && matches!(
                        self.launcher.mode,
                        crate::search::Mode::All
                            | crate::search::Mode::Files
                            | crate::search::Mode::Clipboard
                    )
                    && self.launcher.selected == 0
                    && !self
                        .launcher
                        .results
                        .first()
                        .is_some_and(|row| row.source == ResultSource::Calculator)
                {
                    // Never wait on a potentially expensive clipboard query in the UI.
                    self.tick_search();
                    if self.search.clipboard_pending() {
                        return;
                    }
                    self.search.wait_ready(std::time::Duration::from_millis(50));
                    self.tick_search();
                    if self.search.pending() {
                        return;
                    }
                }
                if let Some(result) = self.launcher.results.get(self.launcher.selected).cloned() {
                    // Match the pointer path: never activate (or dismiss on) a
                    // non-selectable row — "Indexing…", "No results",
                    // "Directory not found" and section separators do nothing.
                    if !result.is_selectable() {
                        return;
                    }
                    self.activate_result(result);
                }
            }
            Keysym::Up => self.move_selection(-1),
            Keysym::Down => {
                if self.modes.merging {
                    self.retarget_merge(0.0);
                    return;
                }
                if self.mode_chooser_active() {
                    self.close_mode_chooser(false, true);
                    return;
                }
                // In the collapsed "bar only" state (empty query, nothing shown),
                // Down expands the launcher into its browse listing; otherwise it
                // moves the selection down the results.
                if self.launcher.results.is_empty() && self.launcher.query.trim().is_empty() {
                    self.on_query_changed();
                } else {
                    self.move_selection(1);
                }
            }
            Keysym::Left => self.move_cursor(-1),
            Keysym::Right => {
                // At the end of the line, → accepts the inline `in:` completion
                // (fish-style); otherwise it just moves the cursor.
                if !self.input.keyboard_ctrl
                    && !self.input.keyboard_shift
                    && self.launcher.selection_range().is_none()
                    && self.launcher.cursor == self.launcher.query.len()
                    && let Some(accept) = self.launcher.ghost_accept.take()
                {
                    self.fill_query(accept);
                    return;
                }
                if !self.input.keyboard_ctrl
                    && !self.input.keyboard_shift
                    && self.launcher.selection_range().is_none()
                    && self.launcher.cursor == self.launcher.query.len()
                    && let Some((_, accept)) = self.result_completion()
                {
                    self.fill_query(accept);
                    return;
                }
                self.move_cursor(1);
            }
            Keysym::Home => self.set_cursor(0),
            Keysym::End => self.set_cursor(self.launcher.query.len()),
            // Cycle the search scope, Spotlight style; keep the typed query.
            // Tab forward through the four scopes, Shift+Tab backward.
            Keysym::Tab => self.cycle_mode_chooser(false),
            Keysym::ISO_Left_Tab => self.cycle_mode_chooser(true),
            Keysym::BackSpace => self.delete_back(),
            Keysym::Delete => self.delete_forward(),
            _ => {
                if let Some(text) = &event.utf8
                    && !self.input.keyboard_ctrl
                    && !text.is_empty()
                    && !text.chars().any(char::is_control)
                {
                    self.launcher.replace_selection(text);
                    self.on_query_changed();
                }
            }
        }
    }

    /// Move the text cursor left (`-1`) or right (`+1`) by one character,
    /// snapping the caret solid; the query text is unchanged so we only redraw.
    fn move_cursor(&mut self, dir: i32) {
        let new = if !self.input.keyboard_shift
            && let Some(range) = self.launcher.selection_range()
        {
            if dir < 0 { range.start } else { range.end }
        } else if self.input.keyboard_ctrl {
            if dir < 0 {
                self.launcher.previous_word()
            } else {
                self.launcher.next_word()
            }
        } else {
            self.launcher.adjacent_cursor(dir)
        };
        self.set_cursor(new);
    }

    /// Place the caret at byte offset `pos` (clamped to a char boundary) and
    /// redraw. Resets the blink so the caret is solid right after moving.
    fn set_cursor(&mut self, pos: usize) {
        self.place_text_cursor(pos, self.input.keyboard_shift);
    }

    fn place_text_cursor(&mut self, pos: usize, extend: bool) {
        let previous = (self.launcher.cursor, self.launcher.selection_anchor);
        self.launcher.place_cursor(pos, extend);
        if previous == (self.launcher.cursor, self.launcher.selection_anchor) {
            return;
        }
        self.feedback.caret_clock = Instant::now();
        // The inline `in:` ghost only shows with the caret at the end of the
        // line, so recompute it whenever the caret moves.
        self.update_ghost();
        self.refresh();
    }

    /// Delete the character before the caret (Backspace).
    fn delete_back(&mut self) {
        if self.launcher.selection_range().is_some() {
            self.launcher.replace_selection("");
            self.on_query_changed();
            return;
        }
        self.launcher.selection_anchor = None;
        if self.launcher.cursor == 0 {
            return;
        }
        let prev = if self.input.keyboard_ctrl {
            self.launcher.previous_word()
        } else {
            self.launcher.adjacent_cursor(-1)
        };
        self.launcher
            .query
            .replace_range(prev..self.launcher.cursor, "");
        self.launcher.cursor = prev;
        self.on_query_changed();
    }

    /// Delete the character at the caret (Delete).
    fn delete_forward(&mut self) {
        if self.launcher.selection_range().is_some() {
            self.launcher.replace_selection("");
            self.on_query_changed();
            return;
        }
        self.launcher.selection_anchor = None;
        if self.launcher.cursor >= self.launcher.query.len() {
            return;
        }
        let next = if self.input.keyboard_ctrl {
            self.launcher.next_word()
        } else {
            self.launcher.adjacent_cursor(1)
        };
        self.launcher
            .query
            .replace_range(self.launcher.cursor..next, "");
        self.on_query_changed();
    }

    /// Manual key-repeat (we don't drive sctk's calloop repeat): after an
    /// initial delay, re-fire the held key at a fast interval — arrows step the
    /// selection, Backspace deletes. Returns whether a repeatable key is held.
    pub(super) fn key_held(&self) -> bool {
        self.input.held_key.is_some()
    }

    pub(super) fn tick_key_repeat(&mut self) {
        if self.modes.tab_input_locked {
            self.input.held_key = None;
            return;
        }
        let Some((key, _)) = self.input.held_key else {
            return;
        };
        let Some((delay, interval)) = self.input.repeat_timing else {
            self.input.held_key = None;
            return;
        };
        let now = Instant::now();
        if now.duration_since(self.input.nav_press) < delay
            || (self.input.nav_last != self.input.nav_press
                && now.duration_since(self.input.nav_last) < interval)
        {
            return;
        }
        self.input.nav_last = now;
        match key {
            Keysym::Up => self.move_selection(-1),
            Keysym::Down => self.move_selection(1),
            Keysym::Left => self.move_cursor(-1),
            Keysym::Right => self.move_cursor(1),
            Keysym::BackSpace => self.delete_back(),
            Keysym::Delete => self.delete_forward(),
            _ => {}
        }
    }

    fn query_cursor_at(&self, dx: f32, dy: f32, dragging: bool) -> Option<usize> {
        if self.transition.close_anim.is_some() || self.mode_chooser_active() || self.modes.merging
        {
            return None;
        }
        let renderer = self.ui.as_ref()?.renderer.as_ref()?;
        if !dragging && !renderer.query_hit(dx, dy) {
            return None;
        }
        Some(renderer.query_byte_at(dx, &self.launcher.query))
    }

    /// Handle a left click at design-space coords: a mode button switches the
    /// scope; a result row selects + launches it.
    fn handle_click(&mut self, dx: f32, dy: f32) {
        if dy < BAR_H {
            if let Some(mode) = self.mode_button_at(dx, dy) {
                self.launcher.mode = mode;
                self.close_mode_chooser(false, true);
            }
            return;
        }
        if self.mode_chooser_active() {
            return;
        }
        // Result rows.
        let Some(idx) = row_at(
            dy - RESULTS_TOP + self.scroll.offset,
            self.browse_separator(),
        ) else {
            return;
        };
        let Some(result) = self.launcher.results.get(idx).cloned() else {
            return;
        };
        if matches!(result.action, Action::None) {
            return;
        }
        // The calculator card copies only via its copy button — a click anywhere
        // else on the card does nothing.
        if result.source == ResultSource::Calculator && !self.over_copy_button(dx, dy) {
            return;
        }
        self.launcher.selected = idx;
        self.activate_result(result);
    }

    /// Only clicks on the calculator copy button copy the answer.
    fn over_copy_button(&self, dx: f32, dy: f32) -> bool {
        self.launcher
            .results
            .first()
            .is_some_and(|r| r.source == ResultSource::Calculator)
            && {
                let bx = self.config.surface_width as f32 - 34.0;
                let by = RESULTS_TOP + 28.5 - self.scroll.offset;
                ((dx - bx).powi(2) + (dy - by).powi(2)).sqrt() <= 15.0
            }
    }

    /// Update the calculator copy-button hover from a pointer position in design
    /// space (`None` = pointer left the surface). Redraws only when it changes.
    pub(super) fn update_copy_hover(&mut self, pos: Option<(f32, f32)>) {
        let over = pos.is_some_and(|(dx, dy)| self.over_copy_button(dx, dy));
        if over != self.feedback.copy_hover {
            self.feedback.copy_hover = over;
            if let Some(r) = self.ui.as_mut().and_then(|u| u.renderer.as_mut()) {
                r.set_copy_hover(over);
            }
            self.render_now();
        }
    }

    /// Whether design-space point `(dx, dy)` is over something clickable (a mode
    /// button or a selectable result row) — mirrors `handle_click`'s hit-testing.
    fn point_is_clickable(&self, dx: f32, dy: f32) -> bool {
        if self.scroll.drag.is_some() || self.over_scrollbar(dx, dy) {
            return true;
        }
        if dy < BAR_H {
            return self.mode_button_at(dx, dy).is_some();
        }
        if self.mode_chooser_active() {
            return false;
        }
        let Some(idx) = row_at(
            dy - RESULTS_TOP + self.scroll.offset,
            self.browse_separator(),
        ) else {
            return false;
        };
        match self.launcher.results.get(idx) {
            // The calculator card is clickable only on its copy button.
            Some(r) if r.source == ResultSource::Calculator => self.over_copy_button(dx, dy),
            Some(r) => !matches!(r.action, Action::None),
            None => false,
        }
    }

    /// Switch the pointer between the "hand" (over clickable elements) and the
    /// default arrow, based on a design-space position. No-op without the
    /// cursor-shape protocol, or when the cursor is already right.
    pub(super) fn update_mode_hover(&mut self, pos: Option<(f32, f32)>) {
        let hover = pos
            .and_then(|(x, y)| self.mode_button_at(x, y))
            .and_then(|mode| mode.index().checked_sub(1));
        if let Some(r) = self.ui.as_mut().and_then(|u| u.renderer.as_mut())
            && r.set_mode_hover(hover)
        {
            self.dirty = true;
        }
    }

    fn update_cursor(&mut self, dx: f32, dy: f32) {
        self.update_scrollbar_hover(Some((dx, dy)));
        self.update_mode_hover(Some((dx, dy)));
        let shape = if self.launcher.text_drag || self.query_cursor_at(dx, dy, false).is_some() {
            Shape::Text
        } else if self.point_is_clickable(dx, dy) {
            Shape::Pointer
        } else {
            Shape::Default
        };
        if self.input.pointer_shape == Some(shape) {
            return;
        }
        self.input.pointer_shape = Some(shape);
        if let Some(device) = &self.input.cursor_shape_device {
            device.set_shape(self.input.pointer_serial, shape);
        }
    }

    /// Update the mouse-hover row from a design-space position (`None` = pointer
    /// left the surface). A hoverable row is a selectable, openable result that
    /// isn't the calculator card. Refreshes only when the hovered row changes.
    pub(super) fn update_hovered_row(&mut self, pos: Option<(f32, f32)>) {
        let new_hover = pos.and_then(|(dx, dy)| {
            if self.modes.merging
                || self.scroll.drag.is_some()
                || self.over_scrollbar(dx, dy)
                || dy < BAR_H
            {
                return None;
            }
            let idx = row_at(
                dy - RESULTS_TOP + self.scroll.offset,
                self.browse_separator(),
            )?;
            match self.launcher.results.get(idx) {
                // Any selectable result except the calculator card (copy button).
                Some(r) if r.is_selectable() && r.source != ResultSource::Calculator => Some(idx),
                _ => None,
            }
        });
        if new_hover != self.feedback.hovered_row {
            self.feedback.hovered_row = new_hover;
            self.refresh();
        }
    }

    // Shadow padding and the viewport transform apply with or without the
    // compositor's background effect. Only the renderer knows the raster scale.
    fn panel_position(&self, x: f64, y: f64) -> (f32, f32) {
        if let Some(ui) = self.ui.as_ref()
            && let Some(r) = ui.renderer.as_ref()
        {
            return r.panel_position(x, y, ui.destination);
        }
        (x as f32 * UI_SCALE, y as f32 * UI_SCALE)
    }
}
impl SeatHandler for App {
    fn seat_state(&mut self) -> &mut SeatState {
        &mut self.wayland.seat_state
    }

    fn new_seat(
        &mut self,
        _connection: &Connection,
        _queue_handle: &QueueHandle<Self>,
        _seat: wl_seat::WlSeat,
    ) {
    }

    fn new_capability(
        &mut self,
        _connection: &Connection,
        queue_handle: &QueueHandle<Self>,
        seat: wl_seat::WlSeat,
        capability: Capability,
    ) {
        if capability == Capability::Pointer && self.input.pointer.is_none() {
            let pointer = self
                .wayland
                .seat_state
                .get_pointer(queue_handle, &seat)
                .expect("failed to obtain Wayland pointer");
            // Cursor-shape device for this pointer (if the protocol exists).
            self.input.cursor_shape_device = self
                .input
                .cursor_shape_manager
                .as_ref()
                .map(|mgr| mgr.get_pointer(&pointer, queue_handle, ()));
            self.input.pointer = Some(pointer);
        }
        if capability == Capability::Keyboard && self.input.keyboard.is_none() {
            let keyboard = self
                .wayland
                .seat_state
                .get_keyboard(queue_handle, &seat, None)
                .expect("failed to obtain Wayland keyboard");
            self.input.keyboard = Some(keyboard);
        }
    }

    fn remove_capability(
        &mut self,
        _connection: &Connection,
        _queue_handle: &QueueHandle<Self>,
        _seat: wl_seat::WlSeat,
        capability: Capability,
    ) {
        if capability == Capability::Pointer
            && let Some(pointer) = self.input.pointer.take()
        {
            self.launcher.cancel_text_drag();
            self.input.pointer_shape = None;
            pointer.release();
        }
        if capability == Capability::Keyboard
            && let Some(keyboard) = self.input.keyboard.take()
        {
            self.input.held_key = None;
            self.input.keyboard_ctrl = false;
            self.input.keyboard_shift = false;
            self.launcher.cancel_text_drag();
            self.input.paste_cancelled = true;
            keyboard.release();
        }
    }

    fn remove_seat(
        &mut self,
        _connection: &Connection,
        _queue_handle: &QueueHandle<Self>,
        _seat: wl_seat::WlSeat,
    ) {
    }
}

impl PointerHandler for App {
    fn pointer_frame(
        &mut self,
        _connection: &Connection,
        _queue_handle: &QueueHandle<Self>,
        _pointer: &wl_pointer::WlPointer,
        events: &[PointerEvent],
    ) {
        let Some(wl_surface) = self
            .ui
            .as_ref()
            .map(|ui| ui.layer_surface.wl_surface().clone())
        else {
            return;
        };
        let mut scroll_delta: i32 = 0;

        for event in events {
            if event.surface != wl_surface {
                continue;
            }

            if self.modes.tab_input_locked {
                // Preserve protocol bookkeeping but discard interaction events.
                match &event.kind {
                    PointerEventKind::Enter { serial } => {
                        self.input.pointer_serial = *serial;
                        self.input.pointer_shape = None;
                    }
                    PointerEventKind::Leave { .. } => {
                        self.input.pointer_shape = None;
                        self.scroll.drag = None;
                        self.launcher.cancel_text_drag();
                    }
                    _ => {}
                }
                continue;
            }
            match &event.kind {
                PointerEventKind::Axis { vertical, .. } => {
                    if self.scroll.drag.is_some() {
                        continue;
                    }
                    // value120 is the modern high-res field (deprecated `discrete`
                    // is 0 on niri); fall back to the pixel amount.
                    let step = if vertical.value120 != 0 {
                        vertical.value120.signum()
                    } else if vertical.discrete != 0 {
                        vertical.discrete.signum()
                    } else if vertical.absolute > 0.5 {
                        1
                    } else if vertical.absolute < -0.5 {
                        -1
                    } else {
                        0
                    };
                    scroll_delta += step * 3; // rows per notch
                }
                // Pointer entered the surface: remember the serial (needed to set
                // the cursor shape) and pick the right cursor for where it is.
                PointerEventKind::Enter { serial } => {
                    self.input.pointer_serial = *serial;
                    let (dx, dy) = self.panel_position(event.position.0, event.position.1);
                    self.input.pointer_shape = None;
                    self.update_cursor(dx, dy);
                }
                // Map the press and subsequent drag through the same viewport.
                PointerEventKind::Press { button, serial, .. } if *button == 0x110 => {
                    self.input.pointer_serial = *serial;
                    let (dx, dy) = self.panel_position(event.position.0, event.position.1);
                    log::trace!("event=pointer_press panel_x={dx:.2} panel_y={dy:.2}");
                    if self.begin_scrollbar_drag(dx, dy) {
                        self.launcher.cancel_text_drag();
                        scroll_delta = 0;
                        self.update_cursor(dx, dy);
                        continue;
                    }
                    if let Some(pos) = self.query_cursor_at(dx, dy, false) {
                        self.launcher.begin_text_drag(
                            pos,
                            dx,
                            dy,
                            Instant::now(),
                            self.input.keyboard_shift,
                        );
                        self.feedback.caret_clock = Instant::now();
                        self.update_ghost();
                        self.refresh();
                        self.update_cursor(dx, dy);
                        continue;
                    }
                    self.launcher.cancel_text_drag();
                    self.handle_click(dx, dy);
                    return;
                }
                PointerEventKind::Release { button, .. } if *button == 0x110 => {
                    if self.launcher.text_drag {
                        let (dx, dy) = self.panel_position(event.position.0, event.position.1);
                        if let Some(pos) = self.query_cursor_at(dx, dy, true) {
                            self.launcher.drag_text(pos, dx, dy);
                            self.feedback.caret_clock = Instant::now();
                            self.update_ghost();
                            self.refresh();
                        }
                        self.launcher.finish_text_drag();
                        self.update_cursor(dx, dy);
                    }
                    if self.scroll.drag.take().is_some() {
                        self.report_scroll("drag-release");
                        let (dx, dy) = self.panel_position(event.position.0, event.position.1);
                        self.update_cursor(dx, dy);
                        self.update_hovered_row(Some((dx, dy)));
                    }
                }
                // Track the pointer for the copy-button hover + cursor + row hover.
                PointerEventKind::Motion { .. } => {
                    let (dx, dy) = self.panel_position(event.position.0, event.position.1);
                    if self.launcher.text_drag {
                        if let Some(pos) = self.query_cursor_at(dx, dy, true) {
                            self.launcher.drag_text(pos, dx, dy);
                            self.feedback.caret_clock = Instant::now();
                            self.update_ghost();
                            self.refresh();
                        }
                        continue;
                    }
                    if self.scroll.drag.is_some() {
                        self.drag_scrollbar(dy);
                        self.update_scrollbar_hover(Some((dx, dy)));
                        continue;
                    }
                    self.update_copy_hover(Some((dx, dy)));
                    self.update_cursor(dx, dy);
                    self.update_hovered_row(Some((dx, dy)));
                }
                PointerEventKind::Leave { .. } => {
                    self.scroll.drag = None;
                    self.launcher.cancel_text_drag();
                    self.update_scrollbar_hover(None);
                    self.update_mode_hover(None);
                    self.update_copy_hover(None);
                    self.input.pointer_shape = None;
                    self.update_hovered_row(None);
                }
                _ => {}
            }
        }

        if scroll_delta != 0
            && !self.modes.merging
            && self.scroll.drag.is_none()
            && self.max_scroll_px() > 0.0
        {
            // Nudge the target; tick_scroll eases scroll_px toward it.
            let max = self.max_scroll_px();
            self.scroll.target = (self.scroll.target + scroll_delta as f32 * ROW_H).clamp(0.0, max);
            self.scroll.end_pinned = max > 0.0 && self.scroll.target >= max;
            if self.scroll.end_pinned {
                self.report_scroll("wheel-end-target");
            }
        }
    }
}

impl KeyboardHandler for App {
    fn enter(
        &mut self,
        _connection: &Connection,
        _queue_handle: &QueueHandle<Self>,
        _keyboard: &wl_keyboard::WlKeyboard,
        _surface: &wl_surface::WlSurface,
        _serial: u32,
        _raw: &[u32],
        _keysyms: &[Keysym],
    ) {
        self.input.held_key = None;
        self.input.keyboard_ctrl = false;
        self.input.keyboard_shift = false;
    }

    fn leave(
        &mut self,
        _connection: &Connection,
        _queue_handle: &QueueHandle<Self>,
        _keyboard: &wl_keyboard::WlKeyboard,
        _surface: &wl_surface::WlSurface,
        _serial: u32,
    ) {
        self.input.held_key = None;
        self.input.keyboard_ctrl = false;
        self.input.keyboard_shift = false;
        self.launcher.cancel_text_drag();
        self.input.paste_cancelled = true;
    }

    fn press_key(
        &mut self,
        _connection: &Connection,
        _queue_handle: &QueueHandle<Self>,
        _keyboard: &wl_keyboard::WlKeyboard,
        _serial: u32,
        event: KeyEvent,
    ) {
        if self.modes.tab_input_locked || self.transition.close_anim.is_some() {
            return;
        }
        self.handle_key(&event);
        // Arm manual key-repeat for arrows and backspace.
        if self.input.repeat_timing.is_some()
            && matches!(
                event.keysym,
                Keysym::Up
                    | Keysym::Down
                    | Keysym::Left
                    | Keysym::Right
                    | Keysym::BackSpace
                    | Keysym::Delete
            )
        {
            self.input.held_key = Some((event.keysym, event.raw_code));
            let now = Instant::now();
            self.input.nav_press = now;
            self.input.nav_last = now;
        }
    }

    fn repeat_key(
        &mut self,
        _connection: &Connection,
        _queue_handle: &QueueHandle<Self>,
        _keyboard: &wl_keyboard::WlKeyboard,
        _serial: u32,
        event: KeyEvent,
    ) {
        // A held Tab must not start another transition when the lock clears.
        if matches!(event.keysym, Keysym::Tab | Keysym::ISO_Left_Tab)
            || (self.input.keyboard_ctrl && matches!(event.keysym, Keysym::v | Keysym::V))
        {
            return;
        }
        self.handle_key(&event);
    }

    fn release_key(
        &mut self,
        _connection: &Connection,
        _queue_handle: &QueueHandle<Self>,
        _keyboard: &wl_keyboard::WlKeyboard,
        _serial: u32,
        event: KeyEvent,
    ) {
        if self
            .input
            .held_key
            .is_some_and(|(_, code)| code == event.raw_code)
        {
            self.input.held_key = None;
        }
    }

    fn update_modifiers(
        &mut self,
        _connection: &Connection,
        _queue_handle: &QueueHandle<Self>,
        _keyboard: &wl_keyboard::WlKeyboard,
        _serial: u32,
        modifiers: Modifiers,
        _raw_modifiers: RawModifiers,
        _layout: u32,
    ) {
        self.input.keyboard_ctrl = modifiers.ctrl;
        self.input.keyboard_shift = modifiers.shift;
    }

    fn update_repeat_info(
        &mut self,
        _connection: &Connection,
        _queue_handle: &QueueHandle<Self>,
        _keyboard: &wl_keyboard::WlKeyboard,
        info: RepeatInfo,
    ) {
        self.input.repeat_timing = match info {
            RepeatInfo::Disable => {
                self.input.held_key = None;
                None
            }
            RepeatInfo::Repeat { rate, delay } => Some((
                Duration::from_millis(u64::from(delay)),
                Duration::from_secs_f64(1.0 / f64::from(rate.get())),
            )),
        };
    }
}
