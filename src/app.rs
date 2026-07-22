use std::ffi::c_void;
use std::path::PathBuf;
use std::time::{Duration, Instant, SystemTime};

use smithay_client_toolkit::{
    delegate_keyboard, delegate_layer, delegate_pointer, delegate_registry, delegate_seat,
    registry::{ProvidesRegistryState, RegistryState},
    registry_handlers,
    seat::{
        Capability, SeatHandler, SeatState,
        keyboard::{KeyEvent, KeyboardHandler, Keysym, Modifiers, RawModifiers},
        pointer::{PointerEvent, PointerEventKind, PointerHandler},
    },
    shell::{
        WaylandSurface,
        wlr_layer::{
            Anchor, KeyboardInteractivity, Layer, LayerShell, LayerShellHandler, LayerSurface,
            LayerSurfaceConfigure,
        },
    },
};
use wayland_client::{
    Connection, Dispatch, Proxy, QueueHandle,
    protocol::{wl_compositor, wl_keyboard, wl_pointer, wl_seat, wl_surface},
};
use wayland_protocols::wp::viewporter::client::{
    wp_viewport::WpViewport, wp_viewporter::WpViewporter,
};

use crate::config::Config;
use crate::renderer::{BAR_H, GlassParams, RESULTS_TOP, ROW_H, Renderer};
use crate::search::{Action, Mode, Search, SearchResult};

/// Max result rows shown (scroll comes later).
const MAX_ROWS: usize = 10;

/// Smooth caret opacity (0..1): mostly solid, with one smooth dip to 0 per
/// period (fade out, fade in, then hold solid before the next dip).
fn caret_alpha(elapsed: Duration) -> f32 {
    let period = 1.2_f32;
    let x = (elapsed.as_secs_f32() / period).fract();
    let dip = smoothstep(0.40, 0.50, x) - smoothstep(0.50, 0.60, x);
    (1.0 - dip).clamp(0.0, 1.0)
}

fn smoothstep(a: f32, b: f32, x: f32) -> f32 {
    let t = ((x - a) / (b - a)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

fn file_mtime(path: PathBuf) -> Option<SystemTime> {
    std::fs::metadata(path).and_then(|m| m.modified()).ok()
}

// Current output: 3440x1440 @ scale 1.2 -> logical 2867x1200.
// Layer Shell works in logical coordinates.
pub const OUTPUT_WIDTH: i32 = 2867;
pub const OUTPUT_HEIGHT: i32 = 1200;

const SURFACE_HEIGHT: i32 = 68; // search-row height (spec, design space)

/// On-screen shrink factor: the panel is laid out/rendered in design space and
/// displayed `UI_SCALE`× smaller via the viewport (supersampled → stays crisp).
const UI_SCALE: f32 = 1.2;

/// Design-space logical px -> on-screen logical px.
fn on_screen(design: i32) -> i32 {
    (design as f32 / UI_SCALE).round() as i32
}

/// Everything tied to a single on-screen showing of the launcher: recreated on
/// show, destroyed on hide. Field order matters for drop: the wgpu renderer
/// (its surface is bound to the wl_surface) must drop before `layer_surface`,
/// which destroys the wl_surface.
struct Ui {
    renderer: Option<Renderer>,
    viewport: WpViewport,
    layer_surface: LayerSurface,
    surface_width: i32,
    surface_height: i32,
}

pub struct App {
    pub registry_state: RegistryState,
    pub seat_state: SeatState,

    // Globals kept alive so the surface can be (re)created on each show.
    compositor: wl_compositor::WlCompositor,
    layer_shell: LayerShell,
    viewporter: WpViewporter,

    // Loaded from config at startup.
    glass_params: GlassParams,
    surface_width: i32,
    /// Vertical placement: 0.0 = top, 0.5 = centered.
    vertical_anchor: f32,
    /// Config file path + last-seen mtime, for live-reload polling.
    config_path: Option<PathBuf>,
    config_mtime: Option<SystemTime>,

    pointer: Option<wl_pointer::WlPointer>,
    keyboard: Option<wl_keyboard::WlKeyboard>,

    /// Current search query text.
    query: String,
    /// Active search scope (Apps/Files), switched with Tab.
    mode: Mode,
    /// Reference time for the caret blink phase (reset on keystroke).
    caret_clock: Instant,

    search: Search,
    results: Vec<SearchResult>,
    selected: usize,
    /// Smooth scroll (logical px the results are shifted up by): animated
    /// current value easing toward the target.
    scroll_px: f32,
    scroll_target: f32,

    /// Present only while the launcher is shown; `None` when hidden.
    ui: Option<Ui>,

    /// Held key for manual key-repeat (arrows + backspace), plus its timing.
    held_key: Option<Keysym>,
    nav_press: Instant,
    nav_last: Instant,

    /// In-memory clipboard history (most recent first), polled from the system
    /// selection. Not persisted to disk (privacy).
    clipboard_history: Vec<String>,
    clipboard_poll_at: Instant,

    /// Mode-highlight animation: current fractional position, and the tween
    /// endpoints + start time for the liquid move between segments.
    mode_pos: f32,
    mode_from: f32,
    mode_to: f32,
    mode_anim: Instant,

    running: bool,
}

impl App {
    pub fn new(
        registry_state: RegistryState,
        seat_state: SeatState,
        compositor: wl_compositor::WlCompositor,
        layer_shell: LayerShell,
        viewporter: WpViewporter,
        search: Search,
        config: Config,
    ) -> Self {
        let config_path = crate::config::path();
        Self {
            registry_state,
            seat_state,
            compositor,
            layer_shell,
            viewporter,
            glass_params: config.glass_params(),
            surface_width: config.launcher.width.max(120),
            vertical_anchor: config.launcher.vertical_anchor.clamp(0.0, 1.0),
            config_path: config_path.clone(),
            config_mtime: config_path.and_then(file_mtime),
            pointer: None,
            keyboard: None,
            query: String::new(),
            mode: Mode::Apps,
            caret_clock: Instant::now(),
            search,
            results: Vec::new(),
            selected: 0,
            scroll_px: 0.0,
            scroll_target: 0.0,
            ui: None,
            held_key: None,
            nav_press: Instant::now(),
            nav_last: Instant::now(),
            clipboard_history: Vec::new(),
            clipboard_poll_at: Instant::now(),
            mode_pos: 0.0,
            mode_from: 0.0,
            mode_to: 0.0,
            mode_anim: Instant::now(),
            running: true,
        }
    }

    /// Toggle the launcher between shown and hidden (the hotkey action).
    pub fn toggle(&mut self, queue_handle: &QueueHandle<Self>) {
        if self.ui.is_some() {
            self.hide();
        } else {
            self.show(queue_handle);
        }
    }

    pub fn running(&self) -> bool {
        self.running
    }

    /// Re-read the config if the file's mtime changed. Glass appearance applies
    /// live to a shown surface; width/anchor take effect on the next show.
    pub fn reload_config_if_changed(&mut self) {
        let Some(path) = self.config_path.clone() else {
            return;
        };
        let mtime = file_mtime(path);
        if mtime == self.config_mtime {
            return;
        }
        self.config_mtime = mtime;

        let config = Config::load();
        self.glass_params = config.glass_params();
        self.surface_width = config.launcher.width.max(120);
        self.vertical_anchor = config.launcher.vertical_anchor.clamp(0.0, 1.0);

        let glass_params = self.glass_params;
        if let Some(ui) = self.ui.as_mut() {
            if let Some(renderer) = ui.renderer.as_mut() {
                renderer.set_glass_params(glass_params);
            }
        }
    }

    /// Create the layer surface, grab the keyboard, and reset to a clean query.
    /// The renderer is created on the first configure.
    pub fn show(&mut self, queue_handle: &QueueHandle<Self>) {
        if self.ui.is_some() {
            return;
        }
        self.query.clear();
        self.mode = Mode::Apps;
        self.mode_pos = 0.0;
        self.mode_from = 0.0;
        self.mode_to = 0.0;
        self.results.clear();
        self.selected = 0;
        self.scroll_px = 0.0;
        self.scroll_target = 0.0;
        self.caret_clock = Instant::now();

        let surface = self.compositor.create_surface(queue_handle, ());
        let layer_surface = self.layer_shell.create_layer_surface(
            queue_handle,
            surface,
            Layer::Overlay,
            Some("hks-shell"),
            None,
        );
        let width = self.surface_width; // design space
        let viewport =
            self.viewporter
                .get_viewport(layer_surface.wl_surface(), queue_handle, ());
        // On-screen size is design / UI_SCALE; the renderer still uses design.
        let on_w = on_screen(width);
        let on_h = on_screen(SURFACE_HEIGHT);
        viewport.set_destination(on_w, on_h);

        layer_surface.set_size(on_w as u32, on_h as u32);
        layer_surface.set_anchor(Anchor::TOP | Anchor::LEFT);
        layer_surface.set_keyboard_interactivity(KeyboardInteractivity::Exclusive);
        let left = ((OUTPUT_WIDTH - on_w) / 2).max(0);
        // Fixed top edge at `vertical_anchor` of the screen; the panel grows down.
        let top = ((OUTPUT_HEIGHT as f32) * self.vertical_anchor) as i32;
        layer_surface.set_margin(top.max(0), 0, 0, left);
        layer_surface.commit();

        self.ui = Some(Ui {
            renderer: None,
            viewport,
            layer_surface,
            surface_width: width,
            surface_height: SURFACE_HEIGHT,
        });
    }

    /// Unmap and destroy the surface (the frost follows geometry, so hiding
    /// means truly unmapping — a transparent frame would leave the glass band).
    /// The process and the search index stay alive.
    pub fn hide(&mut self) {
        self.held_key = None;
        if let Some(ui) = self.ui.take() {
            ui.viewport.destroy();
            // Dropping `ui` destroys the renderer (wgpu surface) before the
            // layer surface (which destroys the wl_surface) — see Ui field order.
        }
    }

    fn ensure_renderer(&mut self, connection: &Connection) {
        let glass_params = self.glass_params;
        let Some(ui) = self.ui.as_mut() else {
            return;
        };
        if ui.renderer.is_some() {
            return;
        }
        let display_ptr = connection.backend().display_ptr() as *mut c_void;
        let surface_ptr = ui.layer_surface.wl_surface().id().as_ptr() as *mut c_void;

        ui.renderer = Some(Renderer::new(
            display_ptr,
            surface_ptr,
            ui.surface_width as u32,
            ui.surface_height as u32,
            glass_params,
        ));
    }

    /// Apply a key press to the search query. Shared by press and key-repeat.
    fn handle_key(&mut self, event: &KeyEvent) {
        match event.keysym {
            Keysym::Escape => {
                self.hide();
            }
            Keysym::Return | Keysym::KP_Enter => {
                if let Some(result) = self.results.get(self.selected) {
                    crate::search::record(result);
                    result.action.run();
                }
                self.hide();
            }
            Keysym::Up => self.move_selection(-1),
            Keysym::Down => self.move_selection(1),
            Keysym::Tab | Keysym::ISO_Left_Tab => {
                // Cycle the search scope, Spotlight style; keep the typed query.
                self.mode = self.mode.next();
                // Kick off the liquid highlight move from the current position.
                self.mode_from = self.mode_pos;
                self.mode_to = self.mode.index() as f32;
                self.mode_anim = Instant::now();
                self.on_query_changed();
            }
            Keysym::BackSpace => {
                self.query.pop();
                self.on_query_changed();
            }
            _ => {
                if let Some(text) = &event.utf8 {
                    if !text.is_empty() && !text.chars().any(char::is_control) {
                        self.query.push_str(text);
                        self.on_query_changed();
                    }
                }
            }
        }
    }

    /// Move the selection by `delta` (up = -1, down = +1). Keyboard nav snaps
    /// the scroll immediately (no easing) so it stays responsive.
    fn move_selection(&mut self, delta: i32) {
        if delta < 0 {
            if self.selected == 0 {
                return;
            }
            self.selected -= 1;
        } else if self.selected + 1 < self.results.len() {
            self.selected += 1;
        } else {
            return;
        }
        self.scroll_into_view();
        self.scroll_px = self.scroll_target;
        self.refresh();
    }

    /// Maximum scroll offset in logical px (0 when everything fits).
    fn max_scroll_px(&self) -> f32 {
        (self.results.len().saturating_sub(MAX_ROWS) as f32 * ROW_H).max(0.0)
    }

    /// Snap the scroll target (row-aligned) so `selected` is fully visible.
    fn scroll_into_view(&mut self) {
        let sel_top = self.selected as f32 * ROW_H;
        let sel_bottom = sel_top + ROW_H;
        let view_bottom = self.scroll_target + MAX_ROWS as f32 * ROW_H;
        if sel_top < self.scroll_target {
            self.scroll_target = sel_top;
        } else if sel_bottom > view_bottom {
            self.scroll_target = sel_bottom - MAX_ROWS as f32 * ROW_H;
        }
        self.scroll_target = self.scroll_target.clamp(0.0, self.max_scroll_px());
    }

    /// Whether a smooth scroll animation is in progress.
    pub fn scrolling(&self) -> bool {
        (self.scroll_target - self.scroll_px).abs() >= 0.4
    }

    /// Ease the scroll toward its target (called each frame while scrolling).
    pub fn tick_scroll(&mut self) {
        if self.ui.is_none() {
            return;
        }
        let diff = self.scroll_target - self.scroll_px;
        if diff.abs() < 0.4 {
            if self.scroll_px != self.scroll_target {
                self.scroll_px = self.scroll_target;
                self.refresh();
            }
            return;
        }
        self.scroll_px += diff * 0.22;
        self.refresh();
    }

    /// Manual key-repeat (we don't drive sctk's calloop repeat): after an
    /// initial delay, re-fire the held key at a fast interval — arrows step the
    /// selection, Backspace deletes. Returns whether a repeatable key is held.
    pub fn key_held(&self) -> bool {
        self.held_key.is_some()
    }

    pub fn tick_key_repeat(&mut self) {
        let Some(key) = self.held_key else {
            return;
        };
        let now = Instant::now();
        if now.duration_since(self.nav_press) < Duration::from_millis(250)
            || now.duration_since(self.nav_last) < Duration::from_millis(28)
        {
            return;
        }
        self.nav_last = now;
        match key {
            Keysym::Up => self.move_selection(-1),
            Keysym::Down => self.move_selection(1),
            Keysym::BackSpace => {
                self.query.pop();
                self.on_query_changed();
            }
            _ => {}
        }
    }

    /// Whether the mode highlight is mid-animation.
    pub fn mode_animating(&self) -> bool {
        self.mode_anim.elapsed() < Duration::from_millis(190)
    }

    /// Advance the liquid mode-highlight tween: ease the position and stretch it
    /// horizontally (peaking mid-move) so the circle flows between segments.
    pub fn tick_mode(&mut self) {
        if self.ui.is_none() {
            return;
        }
        let dur = 0.15_f32;
        let t = self.mode_anim.elapsed().as_secs_f32();
        if t >= dur && (self.mode_pos - self.mode_to).abs() < 0.001 {
            return; // settled
        }
        let p = (t / dur).clamp(0.0, 1.0);
        let ease = smoothstep(0.0, 1.0, p);
        self.mode_pos = self.mode_from + (self.mode_to - self.mode_from) * ease;
        // Subtle horizontal stretch (bell: 0 at ends, small peak mid-move).
        let dist = (self.mode_to - self.mode_from).abs().min(1.6);
        let stretch = 5.0 * dist * (std::f32::consts::PI * p).sin();

        let pos = self.mode_pos;
        if let Some(ui) = self.ui.as_mut() {
            if let Some(renderer) = ui.renderer.as_mut() {
                renderer.set_mode_highlight(pos, stretch);
                renderer.render();
            }
        }
    }

    /// Poll the system clipboard (throttled) and prepend new text to the
    /// in-memory history. Refreshes live if the clipboard mode is showing.
    pub fn tick_clipboard(&mut self) {
        if self.clipboard_poll_at.elapsed() < Duration::from_millis(1000) {
            return;
        }
        self.clipboard_poll_at = Instant::now();

        let Some(text) = crate::clipboard::current() else {
            return;
        };
        if self.clipboard_history.first().map(String::as_str) == Some(text.as_str()) {
            return; // unchanged
        }
        self.clipboard_history.retain(|entry| entry != &text);
        self.clipboard_history.insert(0, text);
        self.clipboard_history.truncate(50);

        if self.mode == Mode::Clipboard && self.ui.is_some() {
            self.on_query_changed();
        }
    }

    /// Re-run the search after the query changed, resize the panel and redraw.
    fn on_query_changed(&mut self) {
        self.results = match self.mode {
            Mode::Clipboard => crate::clipboard::results(&self.clipboard_history, &self.query),
            _ => self.search.query(self.mode, &self.query),
        };
        self.selected = 0;
        self.scroll_px = 0.0;
        self.scroll_target = 0.0;
        self.caret_clock = Instant::now(); // caret solid right after typing
        self.sync_panel();
    }

    /// Update the caret opacity from the blink phase (called each frame tick).
    pub fn update_caret(&mut self) {
        let alpha = caret_alpha(self.caret_clock.elapsed());
        if let Some(ui) = self.ui.as_mut() {
            if let Some(renderer) = ui.renderer.as_mut() {
                renderer.set_caret_alpha(alpha);
                renderer.render();
            }
        }
    }

    /// Height the panel needs to show the current results (grows downward).
    fn target_height(&self) -> i32 {
        let rows = self.results.len().min(MAX_ROWS);
        if rows == 0 {
            BAR_H as i32
        } else {
            (BAR_H + rows as f32 * ROW_H + 16.0) as i32
        }
    }

    /// Resize the panel to fit the results, or just redraw if the height is
    /// unchanged. On resize the compositor's configure drives the redraw.
    fn sync_panel(&mut self) {
        if self.ui.is_none() {
            return;
        }
        let target = self.target_height();
        let resized = {
            let ui = self.ui.as_mut().unwrap();
            if target != ui.surface_height {
                ui.surface_height = target;
                ui.layer_surface
                    .set_size(on_screen(ui.surface_width) as u32, on_screen(target) as u32);
                ui.layer_surface.commit();
                true
            } else {
                false
            }
        };
        // On resize the compositor's configure drives the redraw; otherwise
        // redraw now.
        if !resized {
            self.refresh();
        }
    }

    /// Push the current query + results to the renderer and redraw.
    fn refresh(&mut self) {
        let Some(surface_height) = self.ui.as_ref().map(|ui| ui.surface_height) else {
            return;
        };

        let (text, placeholder) = if self.query.is_empty() {
            (self.mode.placeholder().to_string(), true)
        } else {
            (self.query.clone(), false)
        };
        // Clamp the scroll to the current result count.
        let max_scroll = self.max_scroll_px();
        self.scroll_px = self.scroll_px.clamp(0.0, max_scroll);
        self.scroll_target = self.scroll_target.clamp(0.0, max_scroll);

        // All results go to the renderer; it scrolls them by scroll_px and clips
        // to the results area (partial rows appear at the edges).
        let mut titles = Vec::new();
        let mut subtitles = Vec::new();
        let mut icons = Vec::new();
        for result in &self.results {
            titles.push(result.title.clone());
            subtitles.push(result.subtitle.clone().unwrap_or_default());
            icons.push(result.icon.clone());
        }

        // Calculator answer: render the first row's number large. Blank the
        // normal title/subtitle so only the big glyph shows (the expression is
        // already visible in the search bar).
        let big_answer = self.results.first().and_then(|r| match &r.action {
            Action::Copy { .. } => Some(r.title.clone()),
            _ => None,
        });
        if big_answer.is_some() && !titles.is_empty() {
            titles[0].clear();
            subtitles[0].clear();
        }

        // Per-row hints: selected row shows "↵ open", others the mode name.
        let mode_lower = self.mode.label().to_lowercase();
        let hints: Vec<String> = self
            .results
            .iter()
            .enumerate()
            .map(|(i, r)| {
                if matches!(r.action, Action::None) {
                    String::new()
                } else if i == self.selected {
                    "↵ open".to_string()
                } else {
                    mode_lower.clone()
                }
            })
            .collect();

        // Selection plate top (logical px, scroll-adjusted); the shader clips it
        // to the results area, so off-screen selections simply don't draw.
        let selection = if self.results.is_empty() {
            None
        } else {
            Some(RESULTS_TOP + self.selected as f32 * ROW_H - self.scroll_px)
        };

        // Scrollbar thumb geometry (logical px); hidden when everything fits.
        let total = self.results.len();
        let (sb_top, sb_h) = if total > MAX_ROWS {
            let track_top = RESULTS_TOP;
            let track_h = ((surface_height as f32 - 8.0) - track_top).max(1.0);
            let thumb_h = (MAX_ROWS as f32 / total as f32 * track_h).max(24.0);
            let frac = if max_scroll > 0.0 {
                (self.scroll_px / max_scroll).clamp(0.0, 1.0)
            } else {
                0.0
            };
            (track_top + frac * (track_h - thumb_h), thumb_h)
        } else {
            (0.0, 0.0)
        };

        let caret = caret_alpha(self.caret_clock.elapsed());
        let mode_pos = self.mode_pos;
        let mode_chip_label = self.mode.label();
        let mode_chip_width = self.mode.chip_width();
        if let Some(ui) = self.ui.as_mut() {
            if let Some(renderer) = ui.renderer.as_mut() {
                renderer.set_text(&text, placeholder);
                renderer.set_mode_highlight(mode_pos, 0.0);
                renderer.set_chip(mode_chip_label, mode_chip_width);
                renderer.set_hints(&hints);
                renderer.set_answer(big_answer.as_deref());
                renderer.set_scroll_offset(self.scroll_px);
                renderer.set_results(&titles, &subtitles, &icons, self.mode == Mode::Clipboard);
                renderer.set_selection(selection);
                renderer.set_caret_alpha(caret);
                renderer.set_scrollbar(sb_top, sb_h);
                renderer.render();
            }
        }
    }
}

impl Dispatch<wl_compositor::WlCompositor, ()> for App {
    fn event(
        _state: &mut Self,
        _compositor: &wl_compositor::WlCompositor,
        _event: wl_compositor::Event,
        _data: &(),
        _connection: &Connection,
        _queue_handle: &QueueHandle<Self>,
    ) {
    }
}

impl Dispatch<wl_surface::WlSurface, ()> for App {
    fn event(
        _state: &mut Self,
        _surface: &wl_surface::WlSurface,
        _event: wl_surface::Event,
        _data: &(),
        _connection: &Connection,
        _queue_handle: &QueueHandle<Self>,
    ) {
    }
}

impl LayerShellHandler for App {
    fn closed(
        &mut self,
        _connection: &Connection,
        _queue_handle: &QueueHandle<Self>,
        _layer: &LayerSurface,
    ) {
        // Compositor destroyed our surface — drop our state and stay a hidden
        // daemon rather than exiting.
        self.ui = None;
    }

    fn configure(
        &mut self,
        connection: &Connection,
        _queue_handle: &QueueHandle<Self>,
        _layer: &LayerSurface,
        _configure: LayerSurfaceConfigure,
        _serial: u32,
    ) {
        self.ensure_renderer(connection);
        if let Some(ui) = self.ui.as_mut() {
            let (w, h) = (ui.surface_width, ui.surface_height); // design
            if let Some(renderer) = ui.renderer.as_mut() {
                renderer.resize(w as u32, h as u32);
            }
            // Viewport maps the design-space buffer down to the on-screen size.
            ui.viewport.set_destination(on_screen(w), on_screen(h));
        }
        self.refresh();
    }
}

impl SeatHandler for App {
    fn seat_state(&mut self) -> &mut SeatState {
        &mut self.seat_state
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
        if capability == Capability::Pointer && self.pointer.is_none() {
            let pointer = self
                .seat_state
                .get_pointer(queue_handle, &seat)
                .expect("failed to obtain Wayland pointer");
            self.pointer = Some(pointer);
        }
        if capability == Capability::Keyboard && self.keyboard.is_none() {
            let keyboard = self
                .seat_state
                .get_keyboard(queue_handle, &seat, None)
                .expect("failed to obtain Wayland keyboard");
            self.keyboard = Some(keyboard);
        }
    }

    fn remove_capability(
        &mut self,
        _connection: &Connection,
        _queue_handle: &QueueHandle<Self>,
        _seat: wl_seat::WlSeat,
        capability: Capability,
    ) {
        if capability == Capability::Pointer {
            if let Some(pointer) = self.pointer.take() {
                pointer.release();
            }
        }
        if capability == Capability::Keyboard {
            if let Some(keyboard) = self.keyboard.take() {
                keyboard.release();
            }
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

            if let PointerEventKind::Axis { vertical, .. } = &event.kind {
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
        }

        if scroll_delta != 0 && self.results.len() > MAX_ROWS {
            // Nudge the target; tick_scroll eases scroll_px toward it.
            self.scroll_target = (self.scroll_target + scroll_delta as f32 * ROW_H)
                .clamp(0.0, self.max_scroll_px());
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
    }

    fn leave(
        &mut self,
        _connection: &Connection,
        _queue_handle: &QueueHandle<Self>,
        _keyboard: &wl_keyboard::WlKeyboard,
        _surface: &wl_surface::WlSurface,
        _serial: u32,
    ) {
    }

    fn press_key(
        &mut self,
        _connection: &Connection,
        _queue_handle: &QueueHandle<Self>,
        _keyboard: &wl_keyboard::WlKeyboard,
        _serial: u32,
        event: KeyEvent,
    ) {
        self.handle_key(&event);
        // Arm manual key-repeat for arrows and backspace.
        if matches!(
            event.keysym,
            Keysym::Up | Keysym::Down | Keysym::BackSpace
        ) {
            self.held_key = Some(event.keysym);
            let now = Instant::now();
            self.nav_press = now;
            self.nav_last = now;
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
        if self.held_key == Some(event.keysym) {
            self.held_key = None;
        }
    }

    fn update_modifiers(
        &mut self,
        _connection: &Connection,
        _queue_handle: &QueueHandle<Self>,
        _keyboard: &wl_keyboard::WlKeyboard,
        _serial: u32,
        _modifiers: Modifiers,
        _raw_modifiers: RawModifiers,
        _layout: u32,
    ) {
    }
}

impl Dispatch<WpViewporter, ()> for App {
    fn event(
        _state: &mut Self,
        _proxy: &WpViewporter,
        _event: <WpViewporter as Proxy>::Event,
        _data: &(),
        _connection: &Connection,
        _queue_handle: &QueueHandle<Self>,
    ) {
    }
}

impl Dispatch<WpViewport, ()> for App {
    fn event(
        _state: &mut Self,
        _proxy: &WpViewport,
        _event: <WpViewport as Proxy>::Event,
        _data: &(),
        _connection: &Connection,
        _queue_handle: &QueueHandle<Self>,
    ) {
    }
}

impl ProvidesRegistryState for App {
    fn registry(&mut self) -> &mut RegistryState {
        &mut self.registry_state
    }

    registry_handlers![SeatState];
}

delegate_registry!(App);
delegate_seat!(App);
delegate_pointer!(App);
delegate_keyboard!(App);
delegate_layer!(App);
