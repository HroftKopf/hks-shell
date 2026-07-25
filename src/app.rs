use std::cell::RefCell;
use std::ffi::c_void;
use std::path::PathBuf;
use std::rc::Rc;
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
    protocol::{wl_compositor, wl_keyboard, wl_pointer, wl_region, wl_seat, wl_surface},
};
use wayland_protocols::ext::background_effect::v1::client::{
    ext_background_effect_manager_v1::ExtBackgroundEffectManagerV1,
    ext_background_effect_surface_v1::ExtBackgroundEffectSurfaceV1,
};
use wayland_protocols::wp::viewporter::client::{
    wp_viewport::WpViewport, wp_viewporter::WpViewporter,
};

use crate::config::Config;
use crate::renderer::{BAR_H, GlassParams, IconCache, RESULTS_TOP, ROW_H, Renderer};
use crate::search::{Action, Mode, Search, SearchResult};

/// Max result rows shown (scroll comes later).
const MAX_ROWS: usize = 10;

/// Duration of the selection-lift animation (icon/tile grow, hint slide-in).
const SEL_GROW_DUR: f32 = 0.22;

/// List stagger-reveal timing (must match renderer::REVEAL_STAGGER/FADE): each
/// row starts `REVEAL_STAGGER` s after the one above, fading over `REVEAL_FADE`.
const REVEAL_STAGGER: f32 = 0.0225;
const REVEAL_FADE: f32 = 0.08;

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

/// Evaluate a CSS cubic-bezier(x1,y1,x2,y2) easing at time `t` in 0..1.
/// Solves bez_x(u)=t by bisection, then returns bez_y(u) (can exceed 1 for an
/// overshoot when y1/y2 > 1). Returns exactly 1.0 at t=1.
fn cubic_bezier(x1: f32, y1: f32, x2: f32, y2: f32, t: f32) -> f32 {
    let bez = |a: f32, b: f32, u: f32| {
        let mu = 1.0 - u;
        3.0 * mu * mu * u * a + 3.0 * mu * u * u * b + u * u * u
    };
    let (mut lo, mut hi, mut u) = (0.0_f32, 1.0_f32, t);
    for _ in 0..20 {
        u = 0.5 * (lo + hi);
        if bez(x1, x2, u) < t {
            lo = u;
        } else {
            hi = u;
        }
    }
    bez(y1, y2, u)
}

/// Open/close stretch geometry. The panel first appears stretched
/// Launcher spawn animation: the whole panel opens slightly larger and fully
/// transparent, then shrinks to its resting size while fading opaque — a gentle
/// overshoot (one soft settle), not a bounce. Essentially a uniform scale
/// (horizontal component near nil) about the top-centre, plus an opacity fade.
/// Driven off a fixed clock; the first presented frame is already the opened
/// (1.035 / opacity-0) state, so there's no flash of the resting size.
const INTRO_DUR: f32 = 0.256; // 256 ms (20% faster than the 320 ms spec)

/// Piecewise keyframe interpolation (smootherstep between points) at normalized
/// time `p` in 0..1. `kfs` must be sorted by time and span [0, 1].
fn keyframe(p: f32, kfs: &[(f32, f32)]) -> f32 {
    let p = p.clamp(0.0, 1.0);
    for w in kfs.windows(2) {
        let (t0, v0) = w[0];
        let (t1, v1) = w[1];
        if p <= t1 {
            let local = if t1 > t0 { (p - t0) / (t1 - t0) } else { 1.0 };
            return v0 + (v1 - v0) * smoothstep(0.0, 1.0, local);
        }
    }
    kfs.last().map_or(1.0, |&(_, v)| v)
}

/// Uniform spawn scale over normalized time: 1.035 → 0.992 (pull-in past rest)
/// → 1.002 (tiny settle out) → 1.0. Total delta kept ≤ 4%.
fn intro_scale(p: f32) -> f32 {
    keyframe(p, &[(0.0, 1.035), (0.60, 0.992), (0.82, 1.002), (1.0, 1.0)])
}

/// Extra horizontal factor on top of the uniform scale — deliberately almost
/// nil (≤ 1%), so the pop reads as uniform, not a stretch.
fn intro_scale_x_extra(p: f32) -> f32 {
    keyframe(p, &[(0.0, 1.01), (0.60, 0.997), (0.82, 1.001), (1.0, 1.0)])
}

/// Spawn opacity: fully transparent at start, opaque by 52% of the duration (a
/// touch ahead of the scale settle).
fn intro_opacity(p: f32) -> f32 {
    keyframe(p, &[(0.0, 0.0), (0.52, 1.0), (1.0, 1.0)])
}

/// Short kind label for a non-selected result row: "app" / "clipboard", or a
/// file type derived from the `filetype:<key>` icon (fallback "file").
fn kind_hint(action: &Action, icon: Option<&str>) -> String {
    match action {
        Action::Launch { .. } => "app".to_string(),
        Action::Copy { .. } => "clipboard".to_string(),
        Action::Open { .. } => {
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
        Action::Fill { .. } => "command".to_string(),
        Action::None => String::new(),
    }
}

// Current output: 3440x1440 @ scale 1.2 -> logical 2867x1200.
// Layer Shell works in logical coordinates.
pub const OUTPUT_WIDTH: i32 = 2867;
pub const OUTPUT_HEIGHT: i32 = 1200;

const SURFACE_HEIGHT: i32 = 55; // search-row height (native)

/// On-screen shrink factor (1.0 = native, no viewport downscale).
const UI_SCALE: f32 = 1.0;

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
    // Client-driven background blur for this surface (ext-background-effect-v1).
    // Dropped before `layer_surface` so it's released while the surface lives.
    bg_effect: Option<ExtBackgroundEffectSurfaceV1>,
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
    /// Background-blur factory (ext-background-effect-v1), if the compositor
    /// advertises it. Currently unused (compositor layer-rule blur is used
    /// instead); kept wired for a possible future client-driven blur.
    #[allow(dead_code)]
    bg_effect_mgr: Option<ExtBackgroundEffectManagerV1>,
    /// Kept so we can create wl_regions (blur region) outside event handlers.
    qh: QueueHandle<App>,
    /// Persistent icon cache: survives open/close so icons are resolved+decoded
    /// once (per daemon), not on the first query of every open. Pre-warmed.
    icon_cache: Rc<RefCell<IconCache>>,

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
    /// Text cursor position as a byte offset into `query` (always on a char
    /// boundary). Insert/delete/left/right act here; the caret draws at it.
    cursor: usize,
    /// Active search scope (Apps/Files), switched with Tab.
    mode: Mode,
    /// Reference time for the caret blink phase (reset on keystroke).
    caret_clock: Instant,
    /// Last caret alpha pushed to the renderer (skip redundant re-renders so the
    /// panel isn't redrawn every tick while the caret is solid).
    last_caret_alpha: f32,

    search: Search,
    results: Vec<SearchResult>,
    /// Rows kept mounted purely for rendering while the panel collapses (so a
    /// cleared query tweens shut with its rows, not an empty box). Non-empty
    /// only during a collapse; `results` is what input/target height act on.
    render_rows: Vec<SearchResult>,
    collapsing: bool,
    selected: usize,
    /// Selection "lift" animation (icon+tile grow, hint slide-in): a 0→1 factor
    /// that ramps in on every selection change, from `sel_anim`.
    sel_grow: f32,
    sel_anim: Instant,
    /// Smooth scroll (logical px the results are shifted up by): animated
    /// current value easing toward the target.
    scroll_px: f32,
    scroll_target: f32,

    /// Panel-height animation (design px): the shell grows/shrinks smoothly as
    /// results appear/disappear. `panel_h` is the live height driven toward
    /// `panel_to` from `panel_from`, started at `panel_anim`.
    panel_h: f32,
    panel_from: f32,
    panel_to: f32,
    panel_anim: Instant,

    /// Spawn animation gate. `intro_active` = a spawn is in progress.
    /// `intro_armed` = the surface isn't on screen yet, so hold the animation at
    /// t=0; the clock (`intro_anim`) starts on the first renderable frame so the
    /// animation plays from when the launcher actually appears, not from the key
    /// press (which is a compositor round-trip earlier).
    intro_active: bool,
    intro_armed: bool,
    intro_anim: Instant,
    /// Last on-screen size committed to the surface, to skip redundant resizes
    /// (the stretch spans only ~15 integer widths, so most frames are no-ops).
    last_commit_wh: (i32, i32),
    /// Coalesced-redraw flag: animation ticks set this instead of presenting
    /// directly, so a loop iteration with several active animations still does a
    /// single vsync-paced present (overlapping presents otherwise divide the
    /// effective framerate and look janky).
    dirty: bool,

    /// List stagger-reveal: rows fade in one after another, but ONLY for the
    /// first list shown after the launcher opens. `revealing` gates the running
    /// animation; `reveal_armed` (set on show, consumed on the first list) makes
    /// it fire once per open — never on mode switches or typing.
    revealing: bool,
    reveal_anim: Instant,
    reveal_armed: bool,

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
    /// Animated mode-chip width (tweens with the mode switch).
    chip_pos: f32,
    chip_from: f32,
    chip_to: f32,

    running: bool,
}

impl App {
    pub fn new(
        registry_state: RegistryState,
        seat_state: SeatState,
        compositor: wl_compositor::WlCompositor,
        layer_shell: LayerShell,
        viewporter: WpViewporter,
        bg_effect_mgr: Option<ExtBackgroundEffectManagerV1>,
        qh: QueueHandle<App>,
        search: Search,
        config: Config,
    ) -> Self {
        let config_path = crate::config::path();
        // Resolve+decode AND rasterize every app icon once, up front (daemon
        // starts hidden, so this cost is invisible) instead of stalling the
        // first query — some SVGs take 70-450 ms each to render.
        let icon_cache = Rc::new(RefCell::new(IconCache::default()));
        icon_cache.borrow_mut().prewarm(search.icon_names());
        icon_cache.borrow().prewarm_raster(&crate::renderer::RESULT_ICON_SIZES);
        Self {
            registry_state,
            seat_state,
            compositor,
            layer_shell,
            viewporter,
            bg_effect_mgr,
            qh,
            icon_cache,
            glass_params: config.glass_params(),
            surface_width: config.launcher.width.max(120),
            vertical_anchor: config.launcher.vertical_anchor.clamp(0.0, 1.0),
            config_path: config_path.clone(),
            config_mtime: config_path.and_then(file_mtime),
            pointer: None,
            keyboard: None,
            query: String::new(),
            cursor: 0,
            mode: Mode::Apps,
            caret_clock: Instant::now(),
            last_caret_alpha: -1.0,
            search,
            results: Vec::new(),
            render_rows: Vec::new(),
            collapsing: false,
            selected: 0,
            sel_grow: 1.0,
            sel_anim: Instant::now() - Duration::from_secs(1),
            scroll_px: 0.0,
            scroll_target: 0.0,
            panel_h: SURFACE_HEIGHT as f32,
            panel_from: SURFACE_HEIGHT as f32,
            panel_to: SURFACE_HEIGHT as f32,
            intro_active: false,
            intro_armed: false,
            intro_anim: Instant::now(),
            last_commit_wh: (-1, -1),
            dirty: false,
            panel_anim: Instant::now(),
            revealing: false,
            reveal_anim: Instant::now(),
            reveal_armed: false,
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
            chip_pos: Mode::Apps.chip_width(),
            chip_from: Mode::Apps.chip_width(),
            chip_to: Mode::Apps.chip_width(),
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
        self.cursor = 0;
        self.mode = Mode::Apps;
        self.mode_pos = 0.0;
        self.mode_from = 0.0;
        self.mode_to = 0.0;
        self.chip_pos = Mode::Apps.chip_width();
        self.chip_from = self.chip_pos;
        self.chip_to = self.chip_pos;
        self.results.clear();
        self.render_rows.clear();
        self.collapsing = false;
        self.selected = 0;
        self.scroll_px = 0.0;
        self.scroll_target = 0.0;
        self.panel_h = SURFACE_HEIGHT as f32;
        self.panel_from = SURFACE_HEIGHT as f32;
        self.panel_to = SURFACE_HEIGHT as f32;
        self.revealing = false;
        self.reveal_armed = true; // reveal the first list shown this open
        self.caret_clock = Instant::now();
        // Arm the spawn animation, but don't start its clock yet: it starts on
        // the first renderable frame (surface actually on screen) so the fade
        // and scale play from when the launcher appears, not from this key press
        // (a compositor round-trip earlier). Until then it's held at t=0.
        self.intro_active = true;
        self.intro_armed = true;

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
        // The intro offset stretches this first frame (buffer stays design-size).
        let (dw, dh) = self.intro_offset();
        let on_w = on_screen(width) + dw;
        let on_h = on_screen(SURFACE_HEIGHT) + dh;
        self.last_commit_wh = (on_w, on_h);
        viewport.set_destination(on_w, on_h);

        layer_surface.set_size(on_w as u32, on_h as u32);
        layer_surface.set_anchor(Anchor::TOP | Anchor::LEFT);
        layer_surface.set_keyboard_interactivity(KeyboardInteractivity::Exclusive);
        let left = ((OUTPUT_WIDTH - on_w) / 2).max(0);
        // Fixed top edge at `vertical_anchor` of the screen; the panel grows down.
        let top = ((OUTPUT_HEIGHT as f32) * self.vertical_anchor) as i32;
        layer_surface.set_margin(top.max(0), 0, 0, left);

        // Blur is left to the compositor's layer-rule `background-effect` (full
        // surface, AA-rounded by geometry-corner-radius). Because we animate the
        // real surface size, that blur follows the panel smoothly — no client
        // region needed (its integer-rect edges were aliased). The client
        // ext-background-effect path stays wired but unused for now.
        let bg_effect: Option<ExtBackgroundEffectSurfaceV1> = None;

        layer_surface.commit();

        self.ui = Some(Ui {
            renderer: None,
            bg_effect,
            viewport,
            layer_surface,
            surface_width: width,
            surface_height: SURFACE_HEIGHT,
        });
    }

    /// Unmap and destroy the surface (the frost follows geometry, so hiding
    /// means truly unmapping — a transparent frame would leave the glass band).
    /// The process and the search index stay alive. Close is instant — the
    /// close animation is intentionally omitted (a different one is planned).
    pub fn hide(&mut self) {
        self.held_key = None;
        self.intro_active = false;
        if let Some(ui) = self.ui.take() {
            if let Some(effect) = &ui.bg_effect {
                effect.destroy();
            }
            ui.viewport.destroy();
            // Dropping `ui` destroys the renderer (wgpu surface) before the
            // layer surface (which destroys the wl_surface) — see Ui field order.
        }
    }

    fn ensure_renderer(&mut self, connection: &Connection) {
        let glass_params = self.glass_params;
        let icon_cache = self.icon_cache.clone();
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
            icon_cache,
        ));
    }

    /// Apply a key press to the search query. Shared by press and key-repeat.
    fn handle_key(&mut self, event: &KeyEvent) {
        match event.keysym {
            Keysym::Escape => {
                self.hide();
            }
            Keysym::Return | Keysym::KP_Enter => {
                if let Some(result) = self.results.get(self.selected).cloned() {
                    // A palette suggestion autocompletes into the query, keeping
                    // the launcher open; everything else runs and closes.
                    if let Action::Fill { text } = result.action {
                        self.query = text;
                        self.cursor = self.query.len();
                        self.on_query_changed();
                        return;
                    }
                    crate::search::record(&result);
                    result.action.run();
                }
                self.hide();
            }
            Keysym::Up => self.move_selection(-1),
            Keysym::Down => self.move_selection(1),
            Keysym::Left => self.move_cursor(-1),
            Keysym::Right => self.move_cursor(1),
            Keysym::Home => self.set_cursor(0),
            Keysym::End => self.set_cursor(self.query.len()),
            Keysym::Tab | Keysym::ISO_Left_Tab => {
                // Cycle the search scope, Spotlight style; keep the typed query.
                self.switch_to_mode(self.mode.next());
            }
            Keysym::BackSpace => self.delete_back(),
            Keysym::Delete => self.delete_forward(),
            _ => {
                if let Some(text) = &event.utf8 {
                    if !text.is_empty() && !text.chars().any(char::is_control) {
                        self.query.insert_str(self.cursor, text);
                        self.cursor += text.len();
                        self.on_query_changed();
                    }
                }
            }
        }
    }

    /// Move the text cursor left (`-1`) or right (`+1`) by one character,
    /// snapping the caret solid; the query text is unchanged so we only redraw.
    fn move_cursor(&mut self, dir: i32) {
        let new = if dir < 0 {
            self.query[..self.cursor]
                .char_indices()
                .next_back()
                .map_or(0, |(i, _)| i)
        } else {
            self.query[self.cursor..]
                .char_indices()
                .nth(1)
                .map_or(self.query.len(), |(i, _)| self.cursor + i)
        };
        self.set_cursor(new);
    }

    /// Place the caret at byte offset `pos` (clamped to a char boundary) and
    /// redraw. Resets the blink so the caret is solid right after moving.
    fn set_cursor(&mut self, pos: usize) {
        let pos = pos.min(self.query.len());
        if pos == self.cursor {
            return;
        }
        self.cursor = pos;
        self.caret_clock = Instant::now();
        self.refresh();
    }

    /// Delete the character before the caret (Backspace).
    fn delete_back(&mut self) {
        if self.cursor == 0 {
            return;
        }
        let prev = self.query[..self.cursor]
            .char_indices()
            .next_back()
            .map_or(0, |(i, _)| i);
        self.query.replace_range(prev..self.cursor, "");
        self.cursor = prev;
        self.on_query_changed();
    }

    /// Delete the character at the caret (Delete).
    fn delete_forward(&mut self) {
        if self.cursor >= self.query.len() {
            return;
        }
        let next = self.query[self.cursor..]
            .char_indices()
            .nth(1)
            .map_or(self.query.len(), |(i, _)| self.cursor + i);
        self.query.replace_range(self.cursor..next, "");
        self.on_query_changed();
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
        // Restart the selection lift (icon/tile grow + hint slide) from zero.
        self.sel_grow = 0.0;
        self.sel_anim = Instant::now();
        self.scroll_into_view();
        self.scroll_px = self.scroll_target;
        self.refresh();
    }

    /// Whether the selection-lift animation is still playing.
    pub fn sel_grow_animating(&self) -> bool {
        self.sel_anim.elapsed().as_secs_f32() < SEL_GROW_DUR
    }

    /// Ease the selection lift toward full each frame (icon/tile grow, hint).
    pub fn tick_sel_grow(&mut self) {
        if self.ui.is_none() {
            return;
        }
        let p = (self.sel_anim.elapsed().as_secs_f32() / SEL_GROW_DUR).clamp(0.0, 1.0);
        // Slight overshoot (same family as the mode indicator).
        let g = cubic_bezier(0.34, 1.2, 0.5, 1.0, p);
        if (g - self.sel_grow).abs() > 0.0005 {
            self.sel_grow = g;
            self.refresh();
        }
    }

    /// Current reveal time to feed the renderer/shader: seconds since the list
    /// appeared while a reveal is playing, else the "idle" sentinel (all opaque).
    fn reveal_t(&self) -> f32 {
        if self.revealing {
            self.reveal_anim.elapsed().as_secs_f32()
        } else {
            crate::renderer::REVEAL_IDLE
        }
    }

    /// Total duration of the current reveal (last row's start + its fade).
    fn reveal_total(&self) -> f32 {
        (self.results.len().saturating_sub(1) as f32) * REVEAL_STAGGER + REVEAL_FADE
    }

    /// Whether the list stagger-reveal is still playing.
    pub fn reveal_animating(&self) -> bool {
        self.revealing && self.reveal_anim.elapsed().as_secs_f32() < self.reveal_total()
    }

    /// Advance the list reveal each frame: fade rows in one after another, then
    /// snap to fully-opaque and stop.
    pub fn tick_reveal(&mut self) {
        if self.ui.is_none() || !self.revealing {
            return;
        }
        let done = self.reveal_anim.elapsed().as_secs_f32() >= self.reveal_total();
        let rt = if done {
            crate::renderer::REVEAL_IDLE
        } else {
            self.reveal_anim.elapsed().as_secs_f32()
        };
        if let Some(ui) = self.ui.as_mut() {
            if let Some(renderer) = ui.renderer.as_mut() {
                renderer.apply_reveal(rt);
            }
        }
        self.dirty = true;
        if done {
            self.revealing = false;
        }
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
            Keysym::Left => self.move_cursor(-1),
            Keysym::Right => self.move_cursor(1),
            Keysym::BackSpace => self.delete_back(),
            Keysym::Delete => self.delete_forward(),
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
        let dur = 0.17_f32; // snappier mode switch
        let t = self.mode_anim.elapsed().as_secs_f32();
        if t >= dur && (self.mode_pos - self.mode_to).abs() < 0.001 {
            return; // settled
        }
        let p = (t / dur).clamp(0.0, 1.0);
        // Indicator: springy overshoot (spec cubic-bezier(0.34, 1.3, 0.5, 1)),
        // pure translate — no stretch. Chip width: plain ease (no overshoot).
        let ease_pos = cubic_bezier(0.34, 1.3, 0.5, 1.0, p);
        let ease_chip = smoothstep(0.0, 1.0, p);
        self.mode_pos = self.mode_from + (self.mode_to - self.mode_from) * ease_pos;
        self.chip_pos = self.chip_from + (self.chip_to - self.chip_from) * ease_chip;
        let stretch = 0.0; // translate only

        let pos = self.mode_pos;
        let chip_w = self.chip_pos;
        let label = self.mode.label();
        if let Some(ui) = self.ui.as_mut() {
            if let Some(renderer) = ui.renderer.as_mut() {
                renderer.set_mode_highlight(pos, stretch);
                renderer.set_chip(label, chip_w);
            }
        }
        self.dirty = true;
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

    /// Switch to `mode` (from a click or Tab), starting the highlight + chip
    /// tween and re-running the query.
    fn switch_to_mode(&mut self, mode: Mode) {
        if mode == self.mode {
            return;
        }
        self.mode = mode;
        self.mode_from = self.mode_pos;
        self.mode_to = mode.index() as f32;
        self.chip_from = self.chip_pos;
        self.chip_to = mode.chip_width();
        self.mode_anim = Instant::now();
        self.on_query_changed();
    }

    /// Handle a left click at design-space coords: a mode button switches the
    /// scope; a result row selects + launches it.
    fn handle_click(&mut self, dx: f32, dy: f32) {
        // Search row: mode buttons (must match the shader/MODE_* geometry).
        if dy < BAR_H {
            let seg_w = 42.0;
            let margin = 11.0;
            let cont_left = self.surface_width as f32 - margin - 3.0 * seg_w;
            for k in 0..3 {
                let cx = cont_left + (k as f32 + 0.5) * seg_w;
                if ((dx - cx).powi(2) + (dy - 27.5).powi(2)).sqrt() <= 19.5 {
                    let mode = match k {
                        0 => Mode::Apps,
                        1 => Mode::Files,
                        _ => Mode::Clipboard,
                    };
                    self.switch_to_mode(mode);
                    return;
                }
            }
            return;
        }
        // Result rows.
        let row = ((dy - RESULTS_TOP + self.scroll_px) / ROW_H).floor();
        if row < 0.0 {
            return;
        }
        let idx = row as usize;
        let Some(result) = self.results.get(idx).cloned() else {
            return;
        };
        if matches!(result.action, Action::None) {
            return;
        }
        self.selected = idx;
        // A palette suggestion autocompletes into the query and stays open.
        if let Action::Fill { text } = &result.action {
            self.query = text.clone();
            self.cursor = self.query.len();
            self.on_query_changed();
            return;
        }
        crate::search::record(&result);
        result.action.run();
        self.hide();
    }

    /// Re-run the search after the query changed, resize the panel and redraw.
    fn on_query_changed(&mut self) {
        // The open stretch is an entrance flourish; once the user starts editing
        // (which grows/collapses the list), snap it to rest so the two don't
        // fight — otherwise the list stretches horizontally as it expands.
        self.end_intro();
        self.cursor = self.cursor.min(self.query.len());
        // Typing a bare `/command` shows the command palette (all modes); once an
        // argument/full command is present it falls through to the mode's source.
        let mut new_results = if let Some(hints) =
            crate::search::command_palette(self.query.trim())
        {
            hints
        } else {
            match self.mode {
                Mode::Clipboard => crate::clipboard::results(&self.clipboard_history, &self.query),
                _ => self.search.query(self.mode, &self.query),
            }
        };
        // Empty state: a non-blank query with no matches shows a message row.
        if new_results.is_empty() && !self.query.trim().is_empty() {
            new_results.push(SearchResult {
                title: "No results".to_string(),
                subtitle: None,
                icon: None,
                score: 0,
                action: Action::None,
            });
        }

        if new_results.is_empty() {
            // Nothing to show → collapse. Keep the current rows mounted for
            // rendering so the panel tweens shut *with* its rows (no teleport);
            // they're discarded when the collapse finishes (tick_panel).
            if !self.results.is_empty() {
                self.render_rows = std::mem::take(&mut self.results);
                self.collapsing = true;
            }
            self.revealing = false;
            self.caret_clock = Instant::now();
            self.set_panel_target(SURFACE_HEIGHT as f32);
            self.refresh();
            return;
        }

        self.collapsing = false;
        self.render_rows.clear();
        self.results = new_results;
        self.selected = 0;
        // Re-filter keeps the lift at full (no per-keystroke pop).
        self.sel_grow = 1.0;
        self.sel_anim = Instant::now() - Duration::from_secs(1);
        self.scroll_px = 0.0;
        self.scroll_target = 0.0;
        self.caret_clock = Instant::now(); // caret solid right after typing
        // Stagger-reveal only the first list shown after opening (consume the
        // arm); typing or switching modes afterwards shows the list instantly.
        if self.reveal_armed {
            self.revealing = true;
            self.reveal_anim = Instant::now();
            self.reveal_armed = false;
        } else {
            self.revealing = false;
        }
        self.sync_panel();
    }

    /// Update the caret opacity from the blink phase (called each frame tick).
    pub fn update_caret(&mut self) {
        let alpha = caret_alpha(self.caret_clock.elapsed());
        // Only redraw when the caret actually changed — otherwise the whole panel
        // (and the compositor frost/noise behind it) would re-render every tick.
        if (alpha - self.last_caret_alpha).abs() < 0.02 {
            return;
        }
        self.last_caret_alpha = alpha;
        if let Some(ui) = self.ui.as_mut() {
            if let Some(renderer) = ui.renderer.as_mut() {
                renderer.set_caret_alpha(alpha);
            }
        }
        self.dirty = true;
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

    /// Build a rounded-rect blur region (surface-local, on-screen px) matching
    /// the panel: a central full-width band plus per-row strips tracing the
    /// `geometry-corner-radius` arcs at top and bottom. niri blurs exactly this
    /// region (it does not round it), so the corners are traced here.
    #[allow(dead_code)]
    fn build_blur_region(&self, on_w: i32, on_h: i32) -> wl_region::WlRegion {
        let region = self.compositor.create_region(&self.qh, ());
        // wl_region is integer rects (no AA), so a rounded corner traced by
        // strips is stair-stepped. Tuck the whole region a few px inside the
        // panel edge so that hard/jagged blur boundary hides under the drawn
        // glass rim; the smooth edge the user sees is the rim + geometry clip.
        const INSET: i32 = 3;
        let x0 = INSET;
        let y0 = INSET;
        let w = (on_w - 2 * INSET).max(0);
        let h = (on_h - 2 * INSET).max(0);
        let r = (25 - INSET).min(w / 2).min(h / 2).max(0);
        region.add(x0, y0 + r, w, (h - 2 * r).max(0));
        for dy in 0..r {
            let dr = r - dy;
            let ins = (r as f32 - ((r * r - dr * dr) as f32).max(0.0).sqrt()).round() as i32;
            let ww = (w - 2 * ins).max(0);
            region.add(x0 + ins, y0 + dy, ww, 1);
            region.add(x0 + ins, y0 + h - 1 - dy, ww, 1);
        }
        region
    }

    /// Current spawn-animation clock in seconds, or `None` when no spawn is
    /// running (or it's finished). While `intro_armed` (surface not yet on
    /// screen) it's pinned at 0 so the panel sits at the opened state until the
    /// first visible frame starts the real clock.
    fn intro_t(&self) -> Option<f32> {
        if !self.intro_active {
            return None;
        }
        let t = if self.intro_armed {
            0.0
        } else {
            self.intro_anim.elapsed().as_secs_f32()
        };
        if t >= INTRO_DUR { None } else { Some(t) }
    }

    /// The open flourish's exact on-screen target size (float px): the base size
    /// scaled by the uniform pop plus the tiny horizontal extra. `None` when the
    /// intro isn't running.
    fn intro_target(&self) -> Option<(f32, f32)> {
        let t = self.intro_t()?;
        let ui = self.ui.as_ref()?;
        let p = t / INTRO_DUR;
        let u = intro_scale(p); // uniform pop scale, -> 1.0
        let hx = intro_scale_x_extra(p); // tiny extra horizontal, -> 1.0
        let bw = on_screen(ui.surface_width) as f32;
        let bh = on_screen(ui.surface_height) as f32;
        Some((bw * u * hx, bh * u))
    }

    /// On-screen size offset of the open flourish, in on-screen px:
    /// `(extra width, extra height)`. `ceil` so the integer surface is always
    /// >= the exact float target; the sub-pixel remainder is applied in-buffer
    /// (`intro_content_scale`), which needs content to sit inside the surface.
    fn intro_offset(&self) -> (i32, i32) {
        let Some((wf, hf)) = self.intro_target() else { return (0, 0) };
        let ui = self.ui.as_ref().unwrap();
        let (bw, bh) = (on_screen(ui.surface_width), on_screen(ui.surface_height));
        (wf.ceil() as i32 - bw, hf.ceil() as i32 - bh)
    }

    /// Sub-pixel content scale `(Wf/Wi, Hf/Hi)`: exact float target over the
    /// (ceil-rounded) integer surface size, per axis. The shader shrinks the
    /// drawn content by this so that, after the integer surface resize, its
    /// edges land at the exact float size — smoothing motion between integer
    /// steps. `(1.0, 1.0)` when not animating.
    fn intro_content_scale(&self) -> (f32, f32) {
        let Some((wf, hf)) = self.intro_target() else { return (1.0, 1.0) };
        let csx = if wf.ceil() > 0.5 { wf / wf.ceil() } else { 1.0 };
        let csy = if hf.ceil() > 0.5 { hf / hf.ceil() } else { 1.0 };
        (csx.clamp(0.5, 1.0), csy.clamp(0.5, 1.0))
    }

    /// Spawn opacity: fully transparent at t=0, opaque by 60% of the duration.
    /// 1.0 when not animating.
    fn intro_fade(&self) -> f32 {
        match self.intro_t() {
            Some(t) => intro_opacity(t / INTRO_DUR),
            None => 1.0,
        }
    }

    /// Apply a concrete panel height (design px): rebuild the rounded blur
    /// region to match and resize the surface, folding in the intro stretch
    /// offset. The compositor's configure then drives the redraw (resize
    /// renderer + render). Returns `true` if it actually committed a resize
    /// (so the caller knows whether a redraw is already coming).
    fn set_panel_height(&mut self, h: i32) -> bool {
        let (dw, dh) = self.intro_offset();
        let on_w = on_screen(self.ui.as_ref().unwrap().surface_width) + dw;
        let on_h = on_screen(h) + dh;
        // Keep the design height current, but skip the actual resize when the
        // on-screen size is unchanged: the stretch spans only ~15 integer
        // widths, so most animation frames map to the same size — committing
        // each would make the compositor re-blur for nothing (the lag source).
        // The sub-pixel motion between those steps is drawn in-buffer instead.
        self.ui.as_mut().unwrap().surface_height = h;
        if (on_w, on_h) == self.last_commit_wh {
            return false;
        }
        self.last_commit_wh = (on_w, on_h);
        if let Some(effect) = self.ui.as_ref().unwrap().bg_effect.clone() {
            let region = self.build_blur_region(on_w, on_h);
            effect.set_blur_region(Some(&region));
            region.destroy();
        }
        // Keep the panel horizontally centred as the width breathes.
        let left = ((OUTPUT_WIDTH - on_w) / 2).max(0);
        let top = ((OUTPUT_HEIGHT as f32) * self.vertical_anchor) as i32;
        let ui = self.ui.as_mut().unwrap();
        // NOTE: do NOT set the viewport destination here. The buffer is resized
        // in `configure` (async); setting the destination ahead of that resize
        // makes the current buffer stretch to the new size until it catches up
        // (was causing a vertical stretch of all content as the list grew). The
        // destination is set in `configure`, paired with the buffer resize; the
        // open stretch's smoothness comes from the sub-pixel `content_scale_x`.
        ui.layer_surface.set_size(on_w.max(1) as u32, on_h.max(1) as u32);
        ui.layer_surface.set_margin(top.max(0), 0, 0, left);
        ui.layer_surface.commit();
        true
    }

    /// Aim the panel-height tween at `target` (design px). If it's already the
    /// target, redraw the content now; otherwise start the tween (driven
    /// frame-by-frame in `tick_panel`).
    fn set_panel_target(&mut self, target: f32) {
        if self.ui.is_none() {
            return;
        }
        if (target - self.panel_to).abs() > 0.5 {
            self.panel_from = self.panel_h;
            self.panel_to = target;
            self.panel_anim = Instant::now();
            self.tick_panel(); // kick the first frame immediately
        } else {
            self.refresh();
        }
    }

    /// Point the panel-height tween at the height the results need.
    fn sync_panel(&mut self) {
        let target = self.target_height() as f32;
        self.set_panel_target(target);
    }

    /// Whether the panel is mid grow/shrink.
    pub fn panel_animating(&self) -> bool {
        (self.panel_h - self.panel_to).abs() > 0.5
    }

    /// Ease the panel height toward its target each frame (§3.1: 190 ms,
    /// cubic-bezier(0.22, 0.61, 0.36, 1)). Resizes the surface per frame; the
    /// glass, shadow, blur region and content all grow together.
    pub fn tick_panel(&mut self) {
        if self.ui.is_none() || !self.panel_animating() {
            return;
        }
        let dur = 0.19_f32;
        let t = self.panel_anim.elapsed().as_secs_f32();
        let p = (t / dur).clamp(0.0, 1.0);
        let ease = cubic_bezier(0.22, 0.61, 0.36, 1.0, p);
        self.panel_h = self.panel_from + (self.panel_to - self.panel_from) * ease;
        if p >= 1.0 {
            self.panel_h = self.panel_to;
        }
        let h = self.panel_h.round() as i32;
        self.set_panel_height(h);

        // Collapse finished: drop the rows we kept mounted for the shrink.
        if self.collapsing && !self.panel_animating() {
            self.collapsing = false;
            self.render_rows.clear();
        }
    }

    /// Whether the spawn animation still needs frames (including while armed and
    /// waiting for the surface to appear).
    pub fn ui_intro_animating(&self) -> bool {
        self.intro_t().is_some()
    }

    /// Drive the spawn animation each frame: push the scale + fade, resize on
    /// integer steps (blur follows) with the sub-pixel scale carrying motion
    /// between them, and redraw every frame (vsync-paced).
    pub fn tick_intro(&mut self) {
        if self.ui.is_none() || !self.intro_active {
            return;
        }
        // Hold at t=0 until the surface is actually on screen (renderer created
        // on the first configure); then start the clock so the animation plays
        // from the first VISIBLE frame, not from the earlier key press.
        let has_renderer = self.ui.as_ref().is_some_and(|u| u.renderer.is_some());
        if !has_renderer {
            return;
        }
        if self.intro_armed {
            self.intro_anim = Instant::now();
            self.intro_armed = false;
        }
        let done = self.intro_anim.elapsed().as_secs_f32() >= INTRO_DUR;
        // Push this frame's sub-pixel scales + fade before (re)drawing.
        let (csx, csy, fade) = if done {
            (1.0, 1.0, 1.0)
        } else {
            let (sx, sy) = self.intro_content_scale();
            (sx, sy, self.intro_fade())
        };
        if let Some(r) = self.ui.as_mut().and_then(|u| u.renderer.as_mut()) {
            r.set_intro(csx, csy, fade);
        }
        let h = self.panel_h.round() as i32;
        self.set_panel_height(h);
        self.render_now();
        if done {
            self.intro_active = false; // settled at rest, scale/fade reset to 1.0
        }
    }

    /// Request a redraw this loop iteration (coalesced into one vsync-paced
    /// present in `flush_render`), without resizing the surface.
    fn render_now(&mut self) {
        self.dirty = true;
    }

    /// Snap the open stretch to rest immediately (content scale back to 1.0).
    /// Used when the user interacts before it finishes.
    fn end_intro(&mut self) {
        if !self.intro_active {
            return;
        }
        self.intro_active = false;
        self.intro_armed = false;
        if let Some(r) = self.ui.as_mut().and_then(|u| u.renderer.as_mut()) {
            r.set_intro(1.0, 1.0, 1.0);
        }
        self.dirty = true;
    }

    /// True if a redraw was requested since the last call (and clears it).
    pub fn take_dirty(&mut self) -> bool {
        std::mem::take(&mut self.dirty)
    }

    /// Present one frame now (vsync-paced by the renderer's Fifo present).
    pub fn flush_render(&mut self) {
        if let Some(r) = self.ui.as_mut().and_then(|u| u.renderer.as_mut()) {
            r.render();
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
        // While collapsing we render the rows kept mounted for the shrink;
        // otherwise the live results.
        let row_count = if self.collapsing {
            self.render_rows.len()
        } else {
            self.results.len()
        };
        let max_scroll = (row_count.saturating_sub(MAX_ROWS) as f32 * ROW_H).max(0.0);
        self.scroll_px = self.scroll_px.clamp(0.0, max_scroll);
        self.scroll_target = self.scroll_target.clamp(0.0, max_scroll);
        let rows: &[SearchResult] = if self.collapsing {
            &self.render_rows
        } else {
            &self.results
        };

        // All rows go to the renderer; it scrolls them by scroll_px and clips
        // to the results area (partial rows appear at the edges).
        let mut titles = Vec::new();
        let mut subtitles = Vec::new();
        let mut icons = Vec::new();
        for result in rows {
            titles.push(result.title.clone());
            subtitles.push(result.subtitle.clone().unwrap_or_default());
            icons.push(result.icon.clone());
        }

        // Calculator answer: render the first row's number large. Blank the
        // normal title/subtitle so only the big glyph shows (the expression is
        // already visible in the search bar).
        let big_answer = rows.first().and_then(|r| match &r.action {
            Action::Copy { .. } => Some(r.title.clone()),
            _ => None,
        });
        if big_answer.is_some() && !titles.is_empty() {
            titles[0].clear();
            subtitles[0].clear();
        }

        // Per-row hints. The non-selected rows show their own kind ("app" /
        // "clipboard" / a file type) in the dim buffer; the selected row's
        // brighter "↵ open" lives in a separate buffer, nudged 1px right.
        let hints: Vec<String> = rows
            .iter()
            .enumerate()
            .map(|(i, r)| {
                if matches!(r.action, Action::None) || i == self.selected {
                    String::new()
                } else {
                    kind_hint(&r.action, r.icon.as_deref())
                }
            })
            .collect();
        let sel_hints: Vec<String> = rows
            .iter()
            .enumerate()
            .map(|(i, r)| {
                if i != self.selected {
                    String::new()
                } else {
                    match r.action {
                        Action::None => String::new(),
                        Action::Fill { .. } => "↵ use".to_string(),
                        _ => "↵ open".to_string(),
                    }
                }
            })
            .collect();

        // Selection plate top (logical px, scroll-adjusted); the shader clips it
        // to the results area, so off-screen selections simply don't draw.
        let selection = if rows.is_empty() {
            None
        } else {
            Some(RESULTS_TOP + self.selected as f32 * ROW_H - self.scroll_px)
        };
        let emphasize = rows.len() == 1 && matches!(rows[0].action, Action::None);

        // Scrollbar thumb geometry (logical px); hidden when everything fits.
        let total = rows.len();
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
        let mode_chip_width = self.chip_pos;
        let sel_grow = self.sel_grow;
        let reveal_t = self.reveal_t();
        let cursor = self.cursor.min(text.len());
        if let Some(ui) = self.ui.as_mut() {
            if let Some(renderer) = ui.renderer.as_mut() {
                // Set the reveal time first so set_results composes row icons at
                // the right opacity and render() fades the row text to match.
                renderer.apply_reveal(reveal_t);
                renderer.set_sel_grow(sel_grow);
                renderer.set_text(&text, placeholder, cursor);
                renderer.set_mode_highlight(mode_pos, 0.0);
                renderer.set_chip(mode_chip_label, mode_chip_width);
                renderer.set_hints(&hints, &sel_hints);
                renderer.set_answer(big_answer.as_deref());
                renderer.set_scroll_offset(self.scroll_px);
                renderer.set_results(
                    &titles,
                    &subtitles,
                    &icons,
                    self.mode == Mode::Clipboard,
                    emphasize,
                    self.selected,
                );
                renderer.set_selection(selection);
                renderer.set_caret_alpha(caret);
                renderer.set_scrollbar(sb_top, sb_h);
            }
        }
        self.dirty = true;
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

impl Dispatch<wl_region::WlRegion, ()> for App {
    fn event(
        _state: &mut Self,
        _region: &wl_region::WlRegion,
        _event: wl_region::Event,
        _data: &(),
        _connection: &Connection,
        _queue_handle: &QueueHandle<Self>,
    ) {
    }
}

impl Dispatch<ExtBackgroundEffectManagerV1, ()> for App {
    fn event(
        _state: &mut Self,
        _mgr: &ExtBackgroundEffectManagerV1,
        _event: <ExtBackgroundEffectManagerV1 as Proxy>::Event,
        _data: &(),
        _connection: &Connection,
        _queue_handle: &QueueHandle<Self>,
    ) {
        // Only event is `capabilities`; we always request blur and let the
        // compositor no-op if it isn't supported.
    }
}

impl Dispatch<ExtBackgroundEffectSurfaceV1, ()> for App {
    fn event(
        _state: &mut Self,
        _effect: &ExtBackgroundEffectSurfaceV1,
        _event: <ExtBackgroundEffectSurfaceV1 as Proxy>::Event,
        _data: &(),
        _connection: &Connection,
        _queue_handle: &QueueHandle<Self>,
    ) {
        // This interface has no events.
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
        // Fold in the intro stretch so the destination matches the committed
        // surface size (buffer stays design-size → uniform scale).
        let (dw, dh) = self.intro_offset();
        if let Some(ui) = self.ui.as_mut() {
            let (w, h) = (ui.surface_width, ui.surface_height); // design
            if let Some(renderer) = ui.renderer.as_mut() {
                renderer.resize(w as u32, h as u32);
            }
            // Viewport maps the design-space buffer down to the on-screen size.
            ui.viewport
                .set_destination((on_screen(w) + dw).max(1), (on_screen(h) + dh).max(1));
        }
        self.refresh(); // sets the dirty flag; one coalesced present per loop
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

            match &event.kind {
                PointerEventKind::Axis { vertical, .. } => {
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
                // Left click: coords are on-screen logical → design space ×UI_SCALE.
                PointerEventKind::Press { button, .. } if *button == 0x110 => {
                    let dx = event.position.0 as f32 * UI_SCALE;
                    let dy = event.position.1 as f32 * UI_SCALE;
                    self.handle_click(dx, dy);
                    return;
                }
                _ => {}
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
            Keysym::Up
                | Keysym::Down
                | Keysym::Left
                | Keysym::Right
                | Keysym::BackSpace
                | Keysym::Delete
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
