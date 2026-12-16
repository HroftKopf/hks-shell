//! Renderer lifetime, content layout and frame submission.

use super::panel::CLOSE_BLUR_DELAY;
use super::panel::opening_pose;
use super::scroll::result_scroll_limit;
use super::scroll::scrollbar_geometry;
use super::{App, SURFACE_HEIGHT, WindowPhase};
use crate::animation::smoothstep;
use crate::renderer::{
    RESULTS_TOP, ROW_H, Renderer, ResultRows, SECTION_GAP, SurfaceConfig, row_offset,
};
use crate::search::{Action, Mode, ResultSource, SearchResult};
use smithay_client_toolkit::shell::WaylandSurface;
use std::time::{Duration, Instant};
use wayland_client::{Connection, QueueHandle};

/// Smooth caret opacity (0..1): mostly solid, with one smooth dip to 0 per
/// period (fade out, fade in, then hold solid before the next dip).
fn caret_alpha(elapsed: Duration) -> f32 {
    let period = 1.2_f32;
    let x = (elapsed.as_secs_f32() / period).fract();
    let dip = smoothstep(0.40, 0.50, x) - smoothstep(0.50, 0.60, x);
    (1.0 - dip).clamp(0.0, 1.0)
}

/// Short kind label for the right of a result row, keyed off the result's
/// source (never off the action). File rows further refine to the file type
/// derived from the `filetype:<key>` icon.
fn kind_hint(source: ResultSource, icon: Option<&str>) -> String {
    match source {
        ResultSource::App => "app".to_string(),
        ResultSource::Clipboard => "clipboard".to_string(),
        ResultSource::Calculator => "calc".to_string(),
        #[cfg(full_shell)]
        ResultSource::Settings => "setting".to_string(),
        ResultSource::FileName => {
            let key = icon.and_then(|s| s.strip_prefix("filetype:")).unwrap_or("");
            match key {
                "image" => "image",
                "video" => "video",
                "audio" => "audio",
                "archive" => "archive",
                "code" => "code",
                "document" => "document",
                _ => "file",
            }
            .to_string()
        }
        ResultSource::Separator | ResultSource::Informational => String::new(),
    }
}

impl App {
    /// Prewarm with an uncommitted, roleless surface. It never becomes a window.
    pub fn prewarm_gpu(&mut self, connection: &Connection, qh: &QueueHandle<Self>) {
        if self.ui.is_some() || self.parked_renderer.is_some() {
            return;
        }
        let started = Instant::now();
        let probe = self.wayland.compositor.create_surface(qh, ());
        let renderer = Renderer::prewarm(
            connection,
            &probe,
            SurfaceConfig {
                size: (self.config.surface_width as u32, SURFACE_HEIGHT as u32),
                scale: 1.0,
                params: self.config.glass_params,
                continuous: self.wayland.background_manager.is_some()
                    && self.wayland.blur_supported,
                canvas_height: None,
            },
            self.icon_cache.clone(),
        );
        // Renderer::prewarm drops the WGPU probe before returning.
        probe.destroy();
        let mut renderer = match renderer {
            Ok(renderer) => renderer,
            Err(error) => {
                crate::diagnostics::gpu_failure("gpu_prewarm_unavailable", &error);
                return;
            }
        };
        renderer.warm_first_frame(Mode::All.placeholder());
        // Keep startup spans separate from interactive frame statistics.
        crate::perf::report();
        self.parked_renderer = Some(renderer);
        self.icon_cache.borrow().report_memory("prewarm");
        let elapsed_ms = started.elapsed().as_secs_f64() * 1000.0;
        log::debug!("event=gpu_prewarm elapsed_ms={elapsed_ms:.3}");
        if crate::perf::enabled() || crate::perf::scripted() {
            eprintln!("[gpu-lifetime] startup prewarm in {elapsed_ms:.3} ms; no mapped window");
        }
    }

    pub(super) fn ensure_renderer(&mut self, connection: &Connection) {
        let glass_params = self.config.glass_params;
        let icon_cache = self.icon_cache.clone();
        // The compositor's preferred output scale if it has reported one by now,
        // else 1.0. Read before the mutable `ui` borrow below.
        let render_scale = self.wayland.preferred_scale.unwrap_or(1.0);
        let Some(ui) = self.ui.as_mut() else {
            return;
        };
        if ui.renderer.is_some() {
            return;
        }
        let surface = ui.layer_surface.wl_surface();
        let started = Instant::now();
        let config = SurfaceConfig {
            size: (ui.surface_width as u32, ui.surface_height as u32),
            scale: render_scale,
            params: glass_params,
            continuous: ui.background_effect.is_some(),
            canvas_height: ui.canvas_height.map(|h| h as u32),
        };
        let renderer = match self.parked_renderer.take() {
            Some(mut renderer) => {
                if renderer.reattach_surface(connection, surface, config) {
                    let elapsed_ms = started.elapsed().as_secs_f64() * 1000.0;
                    log::debug!("event=gpu_reuse elapsed_ms={elapsed_ms:.3}");
                    if crate::perf::enabled() || crate::perf::scripted() {
                        eprintln!("[gpu-lifetime] reused renderer in {elapsed_ms:.3} ms");
                    }
                    Ok(renderer)
                } else {
                    drop(renderer);
                    log::debug!("event=surface_incompatible action=rebuild_renderer");
                    Renderer::new(connection, surface, config, icon_cache)
                }
            }
            None => {
                log::debug!("event=renderer_create render_scale={render_scale}");
                Renderer::new(connection, surface, config, icon_cache)
            }
        };
        match renderer {
            Ok(mut renderer) => {
                renderer.set_transition(opening_pose(0.0));
                ui.renderer = Some(renderer);
            }
            Err(error) => {
                crate::diagnostics::gpu_failure("launcher_gpu_unavailable", &error);
                if crate::perf::scripted() {
                    eprintln!("[profile] lifecycle reason=gpu_unavailable");
                }
                self.hide_now();
            }
        }
    }

    /// Push the current calculator answer/expression (if any) to the renderer so
    /// its wrapped line count — and thus the card's downward growth — is known
    /// before the panel height is computed. A no-op for non-calc results.
    pub(super) fn push_calc_answer(&mut self) {
        let calc = self
            .launcher
            .results
            .first()
            .filter(|r| r.source == ResultSource::Calculator);
        let answer = calc.map(|r| r.title.clone());
        let expr = calc.and_then(|r| r.subtitle.clone());
        if let Some(r) = self.ui.as_mut().and_then(|u| u.renderer.as_mut()) {
            r.set_answer(answer.as_deref());
            r.set_calc_expr(expr.as_deref());
        }
    }

    /// Update the caret opacity from the blink phase (called each frame tick).
    pub fn update_caret(&mut self) {
        if let Some(r) = self.ui.as_mut().and_then(|u| u.renderer.as_mut()) {
            r.collect_gpu_profile();
        } else {
            if let Some(r) = self.parked_renderer.as_mut() {
                r.poll_parked();
            }
            return;
        }
        let alpha = caret_alpha(self.feedback.caret_clock.elapsed());
        // Only redraw when the caret actually changed — otherwise the whole panel
        // (and the compositor frost/noise behind it) would re-render every tick.
        if (alpha - self.feedback.last_caret_alpha).abs() < 0.02 {
            return;
        }
        self.feedback.last_caret_alpha = alpha;
        if let Some(ui) = self.ui.as_mut()
            && let Some(renderer) = ui.renderer.as_mut()
        {
            renderer.set_caret_alpha(alpha);
        }
        self.dirty = true;
    }

    /// Request a redraw this loop iteration (coalesced into one vsync-paced
    /// present in `flush_render`), without resizing the surface.
    pub(super) fn render_now(&mut self) {
        self.dirty = true;
    }

    /// True if a redraw was requested since the last call (and clears it).
    pub fn take_dirty(&mut self) -> bool {
        if self.frame_waiting() {
            return false;
        }
        std::mem::take(&mut self.dirty)
    }

    /// Present one frame now (vsync-paced by the renderer's Fifo present).
    pub fn flush_render(&mut self, qh: &QueueHandle<Self>) {
        let animating = self.transition.close_anim.is_some()
            || self.scrolling()
            || self.mode_animating()
            || self.sel_grow_animating()
            || self.panel_animating()
            || self.reveal_animating()
            || self.ui_intro_animating()
            || self.geometry_animating()
            || self.scope_icon_animating();
        let unlock_tab = self.modes.tab_input_locked
            && !self.mode_animating()
            && !self.panel_animating()
            && !self.scope_icon_animating()
            && !self.reveal_animating();
        if let Some(ui) = self.ui.as_mut()
            && let Some(r) = ui.renderer.as_mut()
        {
            let _frame = crate::perf::span(crate::perf::Stage::Frame);
            if let Some(scale) = self.wayland.preferred_scale
                && r.set_render_scale(scale)
            {
                ui.blur_key = None;
                log::debug!("event=raster_scale_changed scale={scale}");
            }
            r.set_surface_destination(ui.destination);
            // Compositor blur has no opacity control. Clear its region on the
            // first rendered frame at or after 60 ms into dismissal, retaining
            // the existing GPU fade and pointer region.
            let disable_blur = self
                .transition
                .close_anim
                .as_ref()
                .is_some_and(|(start, _)| start.elapsed() >= CLOSE_BLUR_DELAY);
            if let Some(effect) = &ui.background_effect
                && disable_blur
            {
                if !ui.blur_rects.is_empty() || ui.blur_key.is_some() {
                    let empty = self.wayland.compositor.create_region(qh, ());
                    effect.set_blur_region(Some(&empty));
                    empty.destroy();
                    ui.blur_rects.clear();
                    ui.blur_key = None;
                }
            } else if let Some(effect) = &ui.background_effect {
                let key = r.blur_geometry_key(ui.destination);
                if ui.blur_key != Some(key) {
                    let _blur = crate::perf::span(crate::perf::Stage::Blur);
                    let rects = r.blur_region(ui.destination);
                    if rects != ui.blur_rects {
                        let region = self.wayland.compositor.create_region(qh, ());
                        for &[x, y, w, h] in &rects {
                            region.add(x, y, w, h);
                        }
                        // niri-lg also uses these bounds for its lens. Keep the
                        // shadow and unused fixed canvas outside the material.
                        effect.set_blur_region(Some(&region));
                        // Shadow margin is transparent to pointer input.
                        if !crate::perf::scripted() {
                            ui.layer_surface
                                .wl_surface()
                                .set_input_region(Some(&region));
                        }
                        // Commit with the next wgpu Wayland buffer, not separately.
                        region.destroy();
                        ui.blur_rects = rects;
                    }
                    ui.blur_key = Some(key);
                }
            }
            if ui.frame_pacing && ui.frame_callback.is_none() {
                ui.frame_callback = Some(ui.layer_surface.wl_surface().frame(qh, ()));
                ui.frame_gate.release();
            }
            match r.render(ui.first_present_start.is_some(), || {
                if let Some(trace) = &mut self.presentation_trace {
                    let phase = match self.window_phase {
                        WindowPhase::Opening => "opening",
                        WindowPhase::Closing => "closing",
                        _ => "steady",
                    };
                    trace.request(ui.layer_surface.wl_surface(), qh, phase);
                }
            }) {
                crate::renderer::RenderOutcome::Retry => {
                    // The callback was not committed; let the next frame retry.
                    ui.frame_gate.release();
                    self.dirty = true;
                }
                crate::renderer::RenderOutcome::Presented => {
                    let now = Instant::now();
                    crate::perf::presented(&mut ui.first_present_start, now);
                    crate::perf::frame_interval(
                        crate::perf::Stage::PresentInterval,
                        &mut ui.last_anim_present,
                        now,
                        animating,
                    );
                    if ui.frame_pacing && ui.frame_callback.is_some() {
                        ui.frame_gate.submitted(now);
                    }
                    if unlock_tab {
                        self.modes.tab_input_locked = false;
                    }
                    if self.window_phase == WindowPhase::Opening && !self.transition.intro_active {
                        self.window_phase = WindowPhase::Visible;
                        if crate::perf::scripted() {
                            drop(_frame);
                            eprintln!(
                                "[profile] visible scale={}",
                                self.wayland.preferred_scale.unwrap_or(1.0)
                            );
                        }
                    }
                }
                crate::renderer::RenderOutcome::SurfaceInvalid => {
                    self.discard_failed_surface();
                }
            }
        }
    }

    /// Geometry/animation-only update. Content changes still go through refresh().
    pub(super) fn refresh_visual(&mut self) {
        let _visual = crate::perf::span(crate::perf::Stage::Visual);
        let Some(surface_height) = self.scrollbar_paint_height() else {
            return;
        };
        let rows = if self.launcher.collapsing {
            &self.launcher.render_rows
        } else {
            &self.launcher.results
        };
        let total = rows.len();
        let scroll_height = self.scroll_view_height();
        let section = self.browse_separator();
        let max_scroll = result_scroll_limit(total, scroll_height, section);
        // Compute all borrowed row information before updating scroll.
        let calc = rows
            .first()
            .is_some_and(|r| r.source == ResultSource::Calculator);
        self.reconcile_scroll_range(max_scroll);
        let selection = (total > 0).then_some(
            RESULTS_TOP + row_offset(self.launcher.selected, section) - self.scroll.offset,
        );
        let hovered = if self.launcher.collapsing {
            None
        } else {
            self.feedback
                .hovered_row
                .filter(|&i| i != self.launcher.selected && i < total)
        };
        let hover_top = hovered.map(|i| RESULTS_TOP + row_offset(i, section) - self.scroll.offset);
        let track_top = if calc {
            RESULTS_TOP + ROW_H + 12.0
        } else {
            RESULTS_TOP
        };
        let (sb_top, sb_h) = scrollbar_geometry(
            total,
            surface_height,
            track_top,
            self.scroll.offset,
            max_scroll,
            section,
        );
        let reveal = self.reveal_t();
        let caret = caret_alpha(self.feedback.caret_clock.elapsed());
        if let Some(r) = self.ui.as_mut().and_then(|u| u.renderer.as_mut()) {
            r.apply_reveal(reveal);
            r.set_sel_grow(self.feedback.sel_grow);
            r.set_scroll_offset(self.scroll.offset);
            r.set_selection(selection);
            r.set_hover(hover_top);
            r.set_caret_alpha(caret);
            r.set_scrollbar(sb_top, sb_h, track_top);
        }
        self.dirty = true;
    }

    /// Build normal and selected row hints for the current result snapshot.
    fn result_hints(
        &self,
        rows: &[SearchResult],
        hovered: Option<usize>,
    ) -> (Vec<String>, Vec<String>) {
        let hints: Vec<String> = rows
            .iter()
            .enumerate()
            .map(|(i, r)| {
                if matches!(r.action, Action::None) || i == self.launcher.selected {
                    String::new()
                } else if Some(i) == hovered {
                    "↵ open".to_string()
                } else {
                    kind_hint(r.source, r.icon.as_deref())
                }
            })
            .collect();
        let sel_hints: Vec<String> = rows
            .iter()
            .enumerate()
            .map(|(i, r)| {
                if i != self.launcher.selected {
                    String::new()
                } else {
                    match r.action {
                        Action::None => String::new(),
                        // The calculator card shows a copy button (drawn in the
                        // shader) instead of a text hint.
                        _ if r.source == ResultSource::Calculator => String::new(),
                        _ => "↵ open".to_string(),
                    }
                }
            })
            .collect();
        (hints, sel_hints)
    }

    /// Build the completion suffix and action label without touching the renderer.
    fn inline_query_hint(
        &self,
        placeholder: bool,
        big_answer: Option<&str>,
    ) -> (String, Option<String>, bool) {
        // Deferred Enter is visible while the workers resolve the query.
        if self.input.pending_enter.is_some() {
            return (String::new(), Some("— Searching…".into()), false);
        }
        if self.input.enter_expired {
            return (String::new(), Some("— Press Enter again".into()), false);
        }
        // A completion is continuation of the main query, not small hint
        // text. The action label remains a separate, smaller run.
        if self.launcher.collapsing
            || self.mode_chooser_active()
            || placeholder
            || self.launcher.selection_range().is_some()
            || self.launcher.cursor != self.launcher.query.len()
        {
            (String::new(), None, false)
        } else if let Some(answer) = big_answer {
            (String::new(), Some(format!("= {answer}")), true)
        } else if !self.launcher.ghost_tail.is_empty() {
            (self.launcher.ghost_tail.clone(), None, false)
        } else if let Some(result) = self.launcher.results.get(self.launcher.selected) {
            let action = match &result.action {
                Action::Launch { .. } | Action::Open { .. } => Some("Open"),
                Action::Copy { .. } => Some("Copy"),
                Action::None => None,
            };
            let tail = self
                .result_completion()
                .map(|(tail, _)| tail)
                .unwrap_or_default();
            (tail, action.map(|label| format!("— {label}")), false)
        } else {
            (String::new(), None, false)
        }
    }

    /// Push the current query + results to the renderer and redraw.
    pub(super) fn refresh(&mut self) {
        let _refresh = crate::perf::span(crate::perf::Stage::Refresh);
        let Some(surface_height) = self.scrollbar_paint_height() else {
            return;
        };

        let (text, placeholder) = if self.launcher.query.is_empty() {
            (self.launcher.mode.placeholder().to_owned(), true)
        } else {
            (self.launcher.query.clone(), false)
        };
        // While collapsing we render the rows kept mounted for the shrink;
        // otherwise the live results.
        let row_count = if self.launcher.collapsing {
            self.launcher.render_rows.len()
        } else {
            self.launcher.results.len()
        };
        let scroll_height = self.scroll_view_height();
        let section = self.browse_separator();
        let max_scroll = result_scroll_limit(row_count, scroll_height, section);
        self.reconcile_scroll_range(max_scroll);
        let rows: &[SearchResult] = if self.launcher.collapsing {
            &self.launcher.render_rows
        } else {
            &self.launcher.results
        };

        // All rows go to the renderer; it scrolls them by scroll_px and clips
        // to the results area (partial rows appear at the edges).
        let mut titles = Vec::new();
        let mut subtitles = Vec::new();
        let mut icons = Vec::new();
        let mut own_icon_tiles = Vec::with_capacity(rows.len());
        for result in rows {
            titles.push(result.title.clone());
            let subtitle = self
                .activation
                .message(result)
                .or(result.subtitle.as_deref())
                .filter(|s| !s.trim().is_empty())
                .map(str::to_owned)
                .unwrap_or_else(|| {
                    if let Action::Launch { program, .. } = &result.action {
                        format!("Application · {program}")
                    } else {
                        String::new()
                    }
                });
            // One line per row, even when desktop comments contain newlines.
            subtitles.push(subtitle.split_whitespace().collect::<Vec<_>>().join(" "));
            icons.push(result.icon.clone());
            own_icon_tiles.push(result.uses_own_icon_tile());
        }

        // Calculator answer: render the first row's number large. Keyed off the
        // Calculator source (not the Copy action — clipboard rows are Copy too).
        // Blank the normal title so only the big glyph shows (the expression is
        // already visible in the search bar).
        let big_answer = rows
            .first()
            .filter(|r| r.source == ResultSource::Calculator)
            .map(|r| r.title.clone());
        // Small "expr =" line shown above the big answer (the row's subtitle).
        let calc_expr = rows
            .first()
            .filter(|r| r.source == ResultSource::Calculator)
            .and_then(|r| r.subtitle.clone());
        if big_answer.is_some() && !titles.is_empty() {
            titles[0].clear();
            subtitles[0].clear();
        }

        // Per-row hints. The non-selected rows show their own kind ("app" /
        // "clipboard" / a file type) in the dim buffer; the selected row's
        // brighter "↵ open" lives in a separate buffer, nudged 1px right.
        // Mouse-hovered row (ignored while collapsing, and when it is the keyboard
        // selection — that row is already highlighted).
        let hovered = if self.launcher.collapsing {
            None
        } else {
            self.feedback
                .hovered_row
                .filter(|&i| i != self.launcher.selected && i < rows.len())
        };
        let (hints, sel_hints) = self.result_hints(rows, hovered);

        // Selection plate top (logical px, scroll-adjusted); the shader clips it
        // to the results area, so off-screen selections simply don't draw.
        let selection = if rows.is_empty() {
            None
        } else {
            Some(RESULTS_TOP + row_offset(self.launcher.selected, section) - self.scroll.offset)
        };
        // Mouse-hover plate top (scroll-adjusted); shader clips it to the results.
        let hover_top = hovered.map(|i| RESULTS_TOP + row_offset(i, section) - self.scroll.offset);
        let emphasize = rows.len() == 1 && matches!(rows[0].action, Action::None);

        // Browse-section separator line (unscrolled y of the row boundary the
        // divider sits on; the shader offsets it by scroll_offset like the rows).
        // Nudged down a little under the calculator field so it clears the plate.
        let separator_y = if big_answer.is_some() {
            self.launcher
                .separator_before
                .map(|idx| RESULTS_TOP + idx as f32 * ROW_H + 12.0)
        } else {
            section.map(|idx| RESULTS_TOP + idx as f32 * ROW_H + SECTION_GAP * 0.5)
        };

        // Scrollbar track starts below the calculator field (which the list is
        // pushed down by), so the scrollbar drops down with everything else.
        let sb_track_top = if big_answer.is_some() {
            RESULTS_TOP + ROW_H + 12.0
        } else {
            RESULTS_TOP
        };
        // Scrollbar thumb geometry (logical px); hidden when everything fits.
        let total = rows.len();
        let (sb_top, sb_h) = scrollbar_geometry(
            total,
            surface_height,
            sb_track_top,
            self.scroll.offset,
            max_scroll,
            section,
        );

        let caret = caret_alpha(self.feedback.caret_clock.elapsed());
        let mode_pos = self.modes.position;
        let mode_index = self.launcher.mode.index() as f32;
        let sel_grow = self.feedback.sel_grow;
        let reveal_t = self.reveal_t();
        let cursor = self.launcher.cursor.min(text.len());
        let (completion, inline_hint, calculator_hint) =
            self.inline_query_hint(placeholder, big_answer.as_deref());
        if let Some(ui) = self.ui.as_mut()
            && let Some(renderer) = ui.renderer.as_mut()
        {
            let _layout = crate::perf::span(crate::perf::Stage::Layout);
            // Set the reveal time first so set_results composes row icons at
            // the right opacity and render() fades the row text to match.
            renderer.apply_reveal(reveal_t);
            renderer.set_sel_grow(sel_grow);
            renderer.set_chip("", 0.0);
            renderer.set_mode_highlight(mode_index, mode_pos, self.modes.merging);
            renderer.set_text(&text, placeholder, cursor);
            renderer.set_query_selection(self.launcher.selection_range());
            renderer.set_ghost(&completion);
            renderer.set_hints(&hints, &sel_hints);
            renderer.set_answer(big_answer.as_deref());
            renderer.set_inline_hint(inline_hint.as_deref(), calculator_hint);
            renderer.set_calc_expr(calc_expr.as_deref());
            // With a calc field the search-row divider drops to below it
            // (drawn as the separator), so hide the one under the bar.
            renderer.set_separator(separator_y, big_answer.is_some());
            renderer.set_scroll_offset(self.scroll.offset);
            renderer.set_results(ResultRows {
                titles: &titles,
                subtitles: &subtitles,
                icons: &icons,
                own_icon_tiles: &own_icon_tiles,
                compact: self.launcher.mode == Mode::Clipboard,
                emphasize,
                selected: self.launcher.selected,
            });
            renderer.set_selection(selection);
            renderer.set_hover(hover_top);
            renderer.set_caret_alpha(caret);
            renderer.set_scrollbar(sb_top, sb_h, sb_track_top);
        }
        self.dirty = true;
    }
}
