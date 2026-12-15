//! Layer surface lifecycle and the hotkey state machine.

use super::panel::opening_pose;
use super::{App, SURFACE_HEIGHT, Ui, on_screen};
use crate::renderer::BAR_H;
use smithay_client_toolkit::shell::WaylandSurface;
use smithay_client_toolkit::shell::wlr_layer::{Anchor, KeyboardInteractivity, Layer};
use std::time::{Duration, Instant};
use wayland_client::QueueHandle;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum WindowPhase {
    Hidden,
    Opening,
    Visible,
    Closing,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum ToggleAction {
    Open,
    Close,
    Ignore,
}
impl WindowPhase {
    fn toggle_action(self) -> ToggleAction {
        match self {
            Self::Hidden => ToggleAction::Open,
            Self::Visible => ToggleAction::Close,
            Self::Opening | Self::Closing => ToggleAction::Ignore,
        }
    }
}
impl App {
    /// Toggle the launcher between shown and hidden (the hotkey action).
    pub fn toggle(&mut self, queue_handle: &QueueHandle<Self>) {
        if self.tab_input_locked {
            return;
        }
        match self.window_phase.toggle_action() {
            ToggleAction::Open => self.show(queue_handle),
            ToggleAction::Close => self.hide(),
            ToggleAction::Ignore => {}
        }
    }

    /// Create the layer surface, grab the keyboard, and reset to a clean query.
    /// The renderer is created on the first configure.
    pub fn show(&mut self, queue_handle: &QueueHandle<Self>) {
        if self.window_phase != WindowPhase::Hidden || self.ui.is_some() {
            return;
        }
        let first_present_start = crate::perf::opening_started();
        #[cfg(not(feature = "launcher-only"))]
        let config = self.reload_config_now();
        #[cfg(feature = "launcher-only")]
        self.reload_config_now();
        self.window_phase = WindowPhase::Opening;
        #[cfg(not(feature = "launcher-only"))]
        if config.sound.interface_sounds && !crate::perf::scripted() {
            crate::audio::play(&config.sound);
        }
        self.dirty = false;
        self.held_key = None;
        self.keyboard_ctrl = false;
        self.keyboard_shift = false;
        self.launcher.cancel_text_drag();
        self.paste_cancelled = true;
        self.pointer_serial = 0;
        self.pointer_shape = None;
        self.launcher.reset();
        self.hovered_row = None;
        self.copy_hover = false;
        self.sel_grow = 1.0;
        self.sel_anim = Instant::now() - Duration::from_secs(1);
        self.last_caret_alpha = -1.0;
        self.mode_pos = 0.0;
        self.mode_from = 0.0;
        self.mode_to = 0.0;
        self.tab_input_locked = false;
        self.chooser_resume = false;
        self.mode_merging = false;
        self.merge_list_height = BAR_H;
        self.merge_query_dirty = false;
        self.scroll_px = 0.0;
        self.scroll_target = 0.0;
        self.scroll_end_pinned = false;
        self.scroll_tick_at = None;
        self.scrollbar_drag = None;
        self.revealing = false;
        self.reveal_armed = true; // reveal the first list shown this open
        self.caret_clock = Instant::now();
        // Open as just the search bar — results (incl. the empty-query browse)
        // appear only once the user interacts, growing the panel from the bar.
        let open_h = SURFACE_HEIGHT;
        self.panel_h = open_h as f32;
        self.panel_from = self.panel_h;
        self.panel_to = self.panel_h;
        self.panel_spring = 0.0;
        // Arm the spawn animation, but don't start its clock yet: it starts on
        // the first renderable frame (surface actually on screen) so the fade
        // and scale play from when the launcher appears, not from this key press
        // (a compositor round-trip earlier). Until then it's held at t=0.
        self.intro_active = true;
        self.intro_armed = true;

        let surface = self.compositor.create_surface(queue_handle, ());
        let background_effect = self
            .background_manager
            .as_ref()
            .filter(|_| self.blur_supported)
            .map(|manager| manager.get_background_effect(&surface, queue_handle, ()));
        // Separate namespace prevents an old forced rounded blur/shadow rule
        // from overriding our client-defined shape.
        let namespace = if background_effect.is_some() {
            "hks-shell-continuous"
        } else {
            "hks-shell"
        };
        let padding = crate::geometry::SHADOW_PAD;
        log::debug!("event=surface_create namespace={namespace} shadow_padding={padding}");
        let layer_surface = self.layer_shell.create_layer_surface(
            queue_handle,
            surface,
            Layer::Overlay,
            Some(namespace),
            None,
        );
        let width = self.surface_width; // design space
        let viewport = self
            .viewporter
            .get_viewport(layer_surface.wl_surface(), queue_handle, ());
        // Ask the compositor to report this surface's fractional scale. The
        // preferred_scale event drives the native raster scale.
        self.first_configure_seen = false;
        self.preferred_scale = None;
        let fractional_scale = self
            .fractional_scale_manager
            .as_ref()
            .map(|mgr| mgr.get_fractional_scale(layer_surface.wl_surface(), queue_handle, ()));
        // On-screen size is design / UI_SCALE; the renderer still uses design.
        // The intro offset stretches this first frame (buffer stays design-size).
        let (dw, dh) = self.intro_offset();
        let on_w = on_screen(width) + dw + 2 * padding;
        // Allocate the stable backing canvas before the first visible frame.
        // HKS_FIXED_CANVAS=0 retains the legacy resize path for comparison.
        let fixed_canvas = std::env::var("HKS_FIXED_CANVAS").as_deref() != Ok("0");
        let canvas_height = (background_effect.is_some() && fixed_canvas)
            .then_some(crate::renderer::scale::canvas_height(open_h));
        let on_h = on_screen(canvas_height.unwrap_or(open_h)) + dh + 2 * padding;
        self.last_commit_wh = (on_w, on_h);
        viewport.set_destination(on_w, on_h);

        // No explicit output and no horizontal anchor. The compositor chooses
        // the active monitor and keeps the surface centered while it resizes.
        // On multiple outputs, ask for the logical height before the first
        // buffer. This avoids placing the first frame using another screen.
        let height = self.single_output_height();
        let measure_height = height.is_none();
        if let Some(h) = height {
            self.output_height = h;
            layer_surface.set_size(on_w as u32, on_h as u32);
            layer_surface.set_anchor(Anchor::TOP);
            layer_surface.set_margin(self.top_margin(padding), 0, 0, 0);
        } else {
            layer_surface.set_anchor(Anchor::TOP | Anchor::BOTTOM);
            layer_surface.set_size(on_w as u32, 0);
        }
        if crate::perf::scripted() {
            // The benchmark overlays the desktop without capturing input.
            layer_surface.set_keyboard_interactivity(KeyboardInteractivity::None);
            let empty = self.compositor.create_region(queue_handle, ());
            layer_surface.wl_surface().set_input_region(Some(&empty));
            empty.destroy();
        } else {
            layer_surface.set_keyboard_interactivity(KeyboardInteractivity::Exclusive);
        }
        layer_surface.commit();

        self.ui = Some(Ui {
            output: None,
            measure_height,
            renderer: None,
            viewport,
            fractional_scale,
            background_effect,
            blur_rects: Vec::new(),
            blur_key: None,
            destination: (on_w, on_h),
            padding,
            canvas_height,
            frame_callback: None,
            frame_gate: Default::default(),
            frame_pacing: std::env::var_os("HKS_FRAME_CALLBACKS").is_some(),
            first_present_start,
            last_anim_present: None,
            last_anim_callback: None,
            layer_surface,
            surface_width: width,
            surface_height: open_h,
        });
    }

    /// Unmap and destroy the surface (the frost follows geometry, so hiding
    /// means truly unmapping — a transparent frame would leave the glass band).
    /// The process and search index stay alive; the close animation finishes
    /// before the surface is destroyed. No hotkey can interrupt teardown.
    pub(super) fn hide(&mut self) {
        if self.close_anim.is_some() || self.ui.is_none() {
            return;
        }
        if self.ui.as_ref().is_none_or(|ui| ui.renderer.is_none()) {
            self.hide_now();
            return;
        }
        self.window_phase = WindowPhase::Closing;
        self.held_key = None;
        self.keyboard_ctrl = false;
        self.keyboard_shift = false;
        self.launcher.cancel_text_drag();
        self.paste_cancelled = true;
        self.scrollbar_drag = None;
        let pose = self
            .intro_t()
            .map(opening_pose)
            .unwrap_or([1.0, 1.0, 1.0, 0.0]);
        self.intro_active = false;
        self.close_anim = Some((Instant::now(), pose));
        self.dirty = true;
    }

    pub(super) fn hide_now(&mut self) {
        self.search.cancel();
        if let Some(r) = self.ui.as_mut().and_then(|u| u.renderer.as_mut()) {
            r.collect_gpu_profile();
        }
        crate::perf::report();
        self.close_anim = None;
        self.tab_input_locked = false;
        self.held_key = None;
        self.keyboard_ctrl = false;
        self.keyboard_shift = false;
        self.launcher.cancel_text_drag();
        self.paste_cancelled = true;
        self.scrollbar_drag = None;
        self.intro_active = false;
        self.intro_armed = false;
        self.dirty = false;
        if let Some(mut ui) = self.ui.take() {
            if crate::gpu_persistence_enabled()
                && let Some(mut renderer) = ui.renderer.take()
            {
                renderer.detach_surface();
                self.parked_renderer = Some(renderer);
            }
            if let Some(effect) = &ui.background_effect {
                effect.destroy();
            }
            ui.viewport.destroy();
            if let Some(fs) = &ui.fractional_scale {
                fs.destroy(); // release before the wl_surface goes away
            }
            // Dropping `ui` destroys the renderer (wgpu surface) before the
            // layer surface (which destroys the wl_surface) — see Ui field order.
        }
        // Release row strings and actions now, including any clipboard copies.
        self.launcher.results.clear();
        self.launcher.render_rows.clear();
        self.window_phase = WindowPhase::Hidden;
        self.icon_cache.borrow().report_memory("hidden");
        if crate::perf::scripted() {
            eprintln!("[profile] hidden");
        }
    }

    /// A failed presentation surface is never parked for reuse. The daemon
    /// and index survive, and the next open initializes a clean renderer.
    pub(super) fn discard_failed_surface(&mut self) {
        eprintln!("[gpu-lifetime] invalid presentation surface; discarding renderer");
        if let Some(ui) = self.ui.as_mut() {
            drop(ui.renderer.take());
        }
        self.parked_renderer = None;
        self.hide_now();
    }
}

#[cfg(test)]
mod window_phase_tests {
    use super::{ToggleAction, WindowPhase};
    #[test]
    fn spam_cannot_interrupt_surface_transitions() {
        assert_eq!(WindowPhase::Hidden.toggle_action(), ToggleAction::Open);
        assert_eq!(WindowPhase::Opening.toggle_action(), ToggleAction::Ignore);
        assert_eq!(WindowPhase::Visible.toggle_action(), ToggleAction::Close);
        assert_eq!(WindowPhase::Closing.toggle_action(), ToggleAction::Ignore);
    }
}
