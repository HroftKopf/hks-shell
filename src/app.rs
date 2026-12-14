use crate::animation::{cubic_bezier, progress, smoothstep};
use std::cell::RefCell;
use std::ffi::c_void;
use std::path::PathBuf;
use std::rc::Rc;
use std::time::{Duration, Instant, SystemTime};

use smithay_client_toolkit::{
    delegate_keyboard, delegate_layer, delegate_output, delegate_pointer, delegate_registry,
    delegate_seat,
    output::{OutputHandler, OutputState},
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
    protocol::{wl_compositor, wl_keyboard, wl_output, wl_pointer, wl_seat, wl_surface},
};
use wayland_protocols::wp::cursor_shape::v1::client::{
    wp_cursor_shape_device_v1::{Shape, WpCursorShapeDeviceV1},
    wp_cursor_shape_manager_v1::WpCursorShapeManagerV1,
};
use wayland_protocols::wp::fractional_scale::v1::client::{
    wp_fractional_scale_manager_v1::WpFractionalScaleManagerV1,
    wp_fractional_scale_v1::{self, WpFractionalScaleV1},
};
use wayland_protocols::wp::viewporter::client::{
    wp_viewport::WpViewport, wp_viewporter::WpViewporter,
};

use wayland_client::{WEnum, protocol::wl_region};
use wayland_protocols::ext::background_effect::v1::client::{
    ext_background_effect_manager_v1::{self, ExtBackgroundEffectManagerV1},
    ext_background_effect_surface_v1::ExtBackgroundEffectSurfaceV1,
};

use crate::config::Config;
use crate::renderer::{
    BAR_H, GlassParams, IconCache, RESULTS_TOP, ROW_H, Renderer, SECTION_GAP, row_at, row_offset,
    scrollbar_track_bottom,
};
use crate::search::{Action, Mode, ResultSource, Scope, Search, SearchRequest, SearchResult};

/// Max result rows shown (scroll comes later).
const MAX_ROWS: usize = 10;
// End-of-list clearance only. Rows still clip at the actual rounded outline
// while scrolling, not at an inset horizontal line.
const RESULTS_END_PAD: f32 = 16.0;
const INFO_END_PAD: f32 = 8.0;
const SINGLE_RESULT_END_PAD: f32 = 9.0;

/// Duration of the selection-lift animation (icon/tile grow, hint slide-in).
const SEL_GROW_DUR: f32 = 0.22;

/// Result reveal runs alongside the ordinary 190 ms panel expansion.
const REVEAL_FADE: f32 = crate::renderer::REVEAL_FADE;

/// Smooth caret opacity (0..1): mostly solid, with one smooth dip to 0 per
/// period (fade out, fade in, then hold solid before the next dip).
fn caret_alpha(elapsed: Duration) -> f32 {
    let period = 1.2_f32;
    let x = (elapsed.as_secs_f32() / period).fract();
    let dip = smoothstep(0.40, 0.50, x) - smoothstep(0.50, 0.60, x);
    (1.0 - dip).clamp(0.0, 1.0)
}

// Settings commits by atomically replacing config.toml. Include inode and
// ctime so even equal-mtime replacements cannot go unnoticed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct ConfigStamp {
    device: u64,
    inode: u64,
    len: u64,
    modified: Option<SystemTime>,
    ctime: i64,
    ctime_nsec: i64,
}
fn config_stamp(path: &std::path::Path) -> Option<ConfigStamp> {
    use std::os::unix::fs::MetadataExt;
    let m = std::fs::metadata(path).ok()?;
    Some(ConfigStamp {
        device: m.dev(),
        inode: m.ino(),
        len: m.len(),
        modified: m.modified().ok(),
        ctime: m.ctime(),
        ctime_nsec: m.ctime_nsec(),
    })
}
#[cfg(test)]
#[test]
fn config_stamp_detects_atomic_replacement() {
    let path = std::env::temp_dir().join(format!("hks-shell-config-stamp-{}", std::process::id()));
    let replacement = path.with_extension("new");
    std::fs::write(&path, "theme = \"light\"").unwrap();
    let before = config_stamp(&path).unwrap();
    std::fs::write(&replacement, "theme = \"dark \"").unwrap();
    std::fs::rename(&replacement, &path).unwrap();
    assert_ne!(config_stamp(&path), Some(before));
    std::fs::remove_file(path).unwrap();
}

/// Evaluate a CSS cubic-bezier(x1,y1,x2,y2) easing at time `t` in 0..1.
/// Solves bez_x(u)=t by bisection, then returns bez_y(u) (can exceed 1 for an
/// overshoot when y1/y2 > 1). Returns exactly 1.0 at t=1.

/// Open/close stretch geometry. The panel first appears stretched
/// Launcher spawn animation: the whole panel opens slightly larger and fully
/// transparent, then shrinks to its resting size while fading opaque — a gentle
/// overshoot (one soft settle), not a bounce. Essentially a uniform scale
/// (horizontal component near nil) about the top-centre, plus an opacity fade.
/// Driven off a fixed clock; the first presented frame is already the opened
/// (1.035 / opacity-0) state, so there's no flash of the resting size.
const INTRO_DUR: f32 = 0.230;
const CLOSE_DUR: f32 = 0.100;
const CLOSE_BLUR_DELAY: Duration = Duration::from_millis(60);

fn opening_pose(t: f32) -> [f32; 4] {
    let p = (t / INTRO_DUR).clamp(0.0, 1.0);
    let e = if p == 0.0 || p == 1.0 {
        p
    } else {
        cubic_bezier(0.16, 1.0, 0.3, 1.0, p)
    };
    let f = (t / 0.100).clamp(0.0, 1.0);
    [
        1.15 - 0.15 * e,
        0.95 + 0.05 * e,
        1.0 - (1.0 - f).powi(3),
        0.0,
    ]
}

#[cfg(test)]
#[test]
fn opening_pose_is_monotone() {
    assert_eq!(opening_pose(0.0), [1.15, 0.95, 0.0, 0.0]);
    assert_eq!(opening_pose(INTRO_DUR), [1.0, 1.0, 1.0, 0.0]);
    assert_eq!(opening_pose(0.100)[2], 1.0);
    for i in 0..230 {
        let a = opening_pose(i as f32 / 1000.0);
        let b = opening_pose((i + 1) as f32 / 1000.0);
        assert!(b[0] <= a[0] && b[1] >= a[1] && b[2] >= a[2]);
    }
}

/// Short kind label for the right of a result row, keyed off the result's
/// source (never off the action). File rows further refine to the file type
/// derived from the `filetype:<key>` icon.
fn kind_hint(source: ResultSource, icon: Option<&str>) -> String {
    match source {
        ResultSource::App => "app".to_string(),
        ResultSource::Clipboard => "clipboard".to_string(),
        ResultSource::Calculator => "calc".to_string(),
        ResultSource::FileContent => "content".to_string(),
        ResultSource::DirectorySuggestion => "folder".to_string(),
        #[cfg(not(feature = "launcher-only"))]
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

// Fallback output size (layer-shell logical px) used only until the compositor
// reports the real one via xdg-output (see `App::output_width/height`). These
// match the author's 3440x1440 @ scale 1.2 -> logical 2867x1200 so a compositor
// without xdg-output keeps the previous behaviour instead of mis-centring.
const DEFAULT_OUTPUT_WIDTH: i32 = 2867;
const DEFAULT_OUTPUT_HEIGHT: i32 = 1200;

const SURFACE_HEIGHT: i32 = BAR_H as i32; // search-row height (native)

/// On-screen shrink factor (1.0 = native, no viewport downscale).
const UI_SCALE: f32 = 1.0;

/// Design-space logical px -> on-screen logical px.
fn on_screen(design: i32) -> i32 {
    (design as f32 / UI_SCALE).round() as i32
}

/// The single place a raw `wp_fractional_scale_v1` value (the protocol reports
/// `scale = numerator / 120`) is converted into a render scale factor.
fn render_scale_from_preferred(numerator: u32) -> f32 {
    numerator as f32 / 120.0
}

/// Everything tied to a single on-screen showing of the launcher: recreated on
/// show, destroyed on hide. Field order matters for drop: the wgpu renderer
/// (its surface is bound to the wl_surface) must drop before `layer_surface`,
/// which destroys the wl_surface.
struct Ui {
    renderer: Option<Renderer>,
    viewport: WpViewport,
    /// Per-surface fractional-scale object (reports the output's preferred scale).
    /// `None` if the compositor lacks the protocol. Destroyed explicitly in
    /// `hide()` before the wl_surface goes away.
    fractional_scale: Option<WpFractionalScaleV1>,
    background_effect: Option<ExtBackgroundEffectSurfaceV1>,
    blur_rects: Vec<[i32; 4]>,
    blur_key: Option<[u32; 10]>,
    destination: (i32, i32),
    padding: i32,
    canvas_height: Option<i32>,
    frame_callback: Option<wayland_client::protocol::wl_callback::WlCallback>,
    frame_gate: crate::frame::FrameGate,
    frame_pacing: bool,
    first_present_start: Option<Instant>,
    last_anim_present: Option<Instant>,
    last_anim_callback: Option<Instant>,
    layer_surface: LayerSurface,
    surface_width: i32,
    surface_height: i32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum WindowPhase {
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

pub struct App {
    pub(crate) presentation_trace: Option<crate::perf::presentation::Trace>,
    pub registry_state: RegistryState,
    pub seat_state: SeatState,
    pub output_state: OutputState,
    /// Output size in layer-shell logical px, learned from xdg-output and used to
    /// centre and vertically anchor the panel. Seeded with [`DEFAULT_OUTPUT_WIDTH`]
    /// / [`DEFAULT_OUTPUT_HEIGHT`] until the compositor reports the real values.
    output_width: i32,
    output_height: i32,

    // Globals kept alive so the surface can be (re)created on each show.
    compositor: wl_compositor::WlCompositor,
    layer_shell: LayerShell,
    viewporter: WpViewporter,
    /// Optional fractional-scale manager (absent → we can't learn the output
    /// scale and fall back to 1.0). Used to create a per-surface scale object.
    fractional_scale_manager: Option<WpFractionalScaleManagerV1>,
    background_manager: Option<ExtBackgroundEffectManagerV1>,
    blur_supported: bool,
    /// Last output scale reported by the compositor (`None` until the first
    /// `preferred_scale`). Applied at initialization or the next frame.
    preferred_scale: Option<f32>,
    /// Diagnostic: whether the current show has seen its first configure yet, so
    /// we can log the ordering of `preferred_scale` vs the first `configure`.
    first_configure_seen: bool,
    /// Persistent icon cache: survives open/close so icons are resolved+decoded
    /// once (per daemon), not on the first query of every open. Pre-warmed.
    icon_cache: Rc<RefCell<IconCache>>,

    // Loaded from config at startup.
    glass_params: GlassParams,
    surface_width: i32,
    /// Vertical placement: 0.0 = top, 0.5 = centered.
    vertical_anchor: f32,
    /// Config file identity for live reload, including atomic replacements.
    config_path: Option<PathBuf>,
    config_stamp: Option<ConfigStamp>,

    pointer: Option<wl_pointer::WlPointer>,
    keyboard: Option<wl_keyboard::WlKeyboard>,
    /// Cursor-shape protocol: switches the pointer to a "hand" over clickable
    /// elements. `manager` is `None` if the compositor lacks the protocol.
    cursor_shape_manager: Option<WpCursorShapeManagerV1>,
    cursor_shape_device: Option<WpCursorShapeDeviceV1>,
    /// Latest pointer enter/press serial (needed to set the cursor shape).
    pointer_serial: u32,
    /// Whether the pointer currently shows the "hand" (avoids redundant sets).
    cursor_is_pointer: bool,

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
    /// Row index the browse "recent | all" divider line is drawn before, or
    /// `None` when there's no separator (the marker row is stripped from the
    /// list so it takes no space; the line sits on the row boundary instead).
    separator_before: Option<usize>,
    /// Selection "lift" animation (icon+tile grow, hint slide-in): a 0→1 factor
    /// that ramps in on every selection change, from `sel_anim`.
    sel_grow: f32,
    sel_anim: Instant,
    /// Smooth scroll (logical px the results are shifted up by): animated
    /// current value easing toward the target.
    scroll_px: f32,
    scroll_target: f32,
    scroll_tick_at: Option<Instant>,
    /// Pointer's relative position within the grabbed scrollbar thumb.
    scrollbar_drag: Option<f32>,
    scroll_end_pinned: bool,

    /// Panel-height animation (design px): the shell grows/shrinks smoothly as
    /// results appear/disappear. `panel_h` is the live height driven toward
    /// `panel_to` from `panel_from`, started at `panel_anim`.
    panel_h: f32,
    panel_from: f32,
    panel_to: f32,
    panel_anim: Instant,
    // Positive only during the compact-to-results spring; keep ticking
    // through the first target crossing until the final frame settles.
    panel_spring: f32,

    /// Spawn animation gate. `intro_active` = a spawn is in progress.
    /// `intro_armed` = the surface isn't on screen yet, so hold the animation at
    /// t=0; the clock (`intro_anim`) starts on the first renderable frame so the
    /// animation plays from when the launcher actually appears, not from the key
    /// press (which is a compositor round-trip earlier).
    intro_active: bool,
    intro_armed: bool,
    intro_anim: Instant,
    close_anim: Option<(Instant, [f32; 4])>,
    /// Last on-screen size committed to the surface, to skip redundant resizes
    /// (the stretch spans only ~15 integer widths, so most frames are no-ops).
    last_commit_wh: (i32, i32),
    /// Coalesced-redraw flag: animation ticks set this instead of presenting
    /// directly, so a loop iteration with several active animations still does a
    /// single vsync-paced present (overlapping presents otherwise divide the
    /// effective framerate and look janky).
    dirty: bool,

    /// Pointer is currently over the calculator card's copy button (drives its
    /// hover highlight in the shader).
    copy_hover: bool,
    /// Result row the mouse is currently hovering (subtle highlight + "↵ open"),
    /// independent of the keyboard selection. `None` = not over a hoverable row.
    hovered_row: Option<usize>,

    /// Inline `in:<dir>` completion. `ghost_tail` is the dim suffix drawn after
    /// the query; `ghost_accept` is the full query text `→` (at line end) fills
    /// in. Both cleared when no completion applies.
    ghost_tail: String,
    ghost_accept: Option<String>,

    /// List stagger-reveal: rows fade in one after another, but ONLY for the
    /// first list shown after the launcher opens. `revealing` gates the running
    /// animation; `reveal_armed` (set on show, consumed on the first list) makes
    /// it fire once per open — never on mode switches or typing.
    revealing: bool,
    reveal_anim: Instant,
    reveal_armed: bool,

    /// Present only while the launcher is shown; `None` when hidden.
    ui: Option<Ui>,
    window_phase: WindowPhase,
    // Detached renderer: no live WGPU surface or raw wl_surface handle.
    parked_renderer: Option<Renderer>,

    /// Held key for manual key-repeat (arrows + backspace), plus its timing.
    held_key: Option<Keysym>,
    nav_press: Instant,
    nav_last: Instant,

    /// In-memory clipboard history (most recent first), polled from the system
    /// selection. Not persisted to disk (privacy).
    clipboard_history: Vec<crate::clipboard::Clip>,

    /// Mode-highlight animation: current fractional position, and the tween
    /// endpoints + start time for the liquid move between segments.
    mode_pos: f32,
    mode_from: f32,
    mode_to: f32,
    mode_anim: Instant,
    /// Tab owns input until the final frame of its mode transition is submitted.
    tab_input_locked: bool,
    /// Restore the previous browse/query after dismissing the mode chooser.
    chooser_resume: bool,
    mode_merging: bool,
    merge_list_height: f32,
    merge_query_dirty: bool,

    running: bool,
}

impl App {
    // The launcher wires several Wayland globals plus search/config through the
    // constructor; grouping them into a struct would only move the noise around.
    #[allow(clippy::too_many_arguments)]
    pub fn new(
        registry_state: RegistryState,
        seat_state: SeatState,
        output_state: OutputState,
        compositor: wl_compositor::WlCompositor,
        layer_shell: LayerShell,
        viewporter: WpViewporter,
        cursor_shape_manager: Option<WpCursorShapeManagerV1>,
        fractional_scale_manager: Option<WpFractionalScaleManagerV1>,
        background_manager: Option<ExtBackgroundEffectManagerV1>,
        search: Search,
        config: Config,
    ) -> Self {
        let config_path = crate::config::path();
        // Resolve+decode AND rasterize every app icon once, up front (daemon
        // starts hidden, so this cost is invisible) instead of stalling the
        // first query — some SVGs take 70-450 ms each to render.
        let icon_cache = Rc::new(RefCell::new(IconCache::default()));
        icon_cache.borrow_mut().prewarm(search.icon_names());
        Self {
            presentation_trace: None,
            registry_state,
            seat_state,
            output_state,
            output_width: DEFAULT_OUTPUT_WIDTH,
            output_height: DEFAULT_OUTPUT_HEIGHT,
            compositor,
            layer_shell,
            viewporter,
            fractional_scale_manager,
            background_manager,
            blur_supported: false,
            preferred_scale: None,
            first_configure_seen: false,
            icon_cache,
            glass_params: config.glass_params(),
            surface_width: config.launcher_width(),
            vertical_anchor: config.vertical_anchor(),
            config_path: config_path.clone(),
            config_stamp: config_path.as_deref().and_then(config_stamp),
            pointer: None,
            keyboard: None,
            cursor_shape_manager,
            cursor_shape_device: None,
            pointer_serial: 0,
            cursor_is_pointer: false,
            query: String::new(),
            cursor: 0,
            mode: Mode::All,
            caret_clock: Instant::now(),
            last_caret_alpha: -1.0,
            search,
            results: Vec::new(),
            render_rows: Vec::new(),
            collapsing: false,
            selected: 0,
            separator_before: None,
            sel_grow: 1.0,
            sel_anim: Instant::now() - Duration::from_secs(1),
            scroll_px: 0.0,
            scroll_target: 0.0,
            scroll_tick_at: None,
            scrollbar_drag: None,
            scroll_end_pinned: false,
            panel_h: SURFACE_HEIGHT as f32,
            panel_from: SURFACE_HEIGHT as f32,
            panel_to: SURFACE_HEIGHT as f32,
            intro_active: false,
            intro_armed: false,
            intro_anim: Instant::now(),
            close_anim: None,
            last_commit_wh: (-1, -1),
            dirty: false,
            copy_hover: false,
            hovered_row: None,
            ghost_tail: String::new(),
            ghost_accept: None,
            panel_anim: Instant::now(),
            panel_spring: 0.0,
            revealing: false,
            reveal_anim: Instant::now(),
            reveal_armed: false,
            ui: None,
            window_phase: WindowPhase::Hidden,
            parked_renderer: None,
            held_key: None,
            nav_press: Instant::now(),
            nav_last: Instant::now(),
            clipboard_history: Vec::new(),
            mode_pos: 0.0,
            mode_from: 0.0,
            mode_to: 0.0,
            mode_anim: Instant::now(),
            tab_input_locked: false,
            chooser_resume: false,
            mode_merging: false,
            merge_list_height: BAR_H,
            merge_query_dirty: false,
            running: true,
        }
    }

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

    /// Prewarm with an uncommitted, roleless surface. It never becomes a window.
    pub fn prewarm_gpu(&mut self, connection: &Connection, qh: &QueueHandle<Self>) {
        if self.ui.is_some() || self.parked_renderer.is_some() {
            return;
        }
        let started = Instant::now();
        let probe = self.compositor.create_surface(qh, ());
        let mut renderer = Renderer::prewarm(
            connection.backend().display_ptr() as *mut c_void,
            probe.id().as_ptr() as *mut c_void,
            self.surface_width as u32,
            SURFACE_HEIGHT as u32,
            self.glass_params,
            self.icon_cache.clone(),
            self.background_manager.is_some() && self.blur_supported,
        );
        // Renderer::prewarm drops the WGPU probe before returning.
        probe.destroy();
        renderer.warm_first_frame(Mode::All.placeholder());
        // Keep startup spans separate from interactive frame statistics.
        crate::perf::report();
        self.parked_renderer = Some(renderer);
        self.icon_cache.borrow().report_memory("prewarm");
        eprintln!(
            "[gpu-lifetime] startup prewarm in {:.3} ms; no mapped window",
            started.elapsed().as_secs_f64() * 1000.0
        );
    }

    pub fn running(&self) -> bool {
        self.running
    }

    pub fn has_ui(&self) -> bool {
        self.ui.is_some()
    }

    /// Reload on atomic replacement and on normal edits. Also refresh
    /// unconditionally on each opening, before reattaching a parked GPU.
    pub fn reload_config_if_changed(&mut self) {
        let stamp = self.config_path.as_deref().and_then(config_stamp);
        if stamp != self.config_stamp {
            self.reload_config_now();
        }
    }
    fn reload_config_now(&mut self) -> Config {
        self.config_stamp = self.config_path.as_deref().and_then(config_stamp);
        let config = Config::load();
        self.glass_params = config.glass_params();
        self.surface_width = config.launcher_width();
        self.vertical_anchor = config.vertical_anchor();
        if std::env::var_os("HKS_APPEARANCE_DEBUG").is_some() {
            eprintln!(
                "[appearance] config={:?} theme={} glass_level={:?} alpha={:.3} tint={:?} reduce_transparency={}",
                self.config_path,
                config.theme.key(),
                config.glass.liquid_glass_level,
                self.glass_params.base_alpha,
                self.glass_params.tint_rgb,
                config.glass.reduce_transparency
            );
        }

        let glass_params = self.glass_params;
        if let Some(ui) = self.ui.as_mut()
            && let Some(renderer) = ui.renderer.as_mut()
        {
            renderer.set_glass_params(glass_params);
            self.dirty = true;
        }
        config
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
        self.pointer_serial = 0;
        self.cursor_is_pointer = false;
        self.query.clear();
        self.cursor = 0;
        self.ghost_tail.clear();
        self.ghost_accept = None;
        self.hovered_row = None;
        self.copy_hover = false;
        self.sel_grow = 1.0;
        self.sel_anim = Instant::now() - Duration::from_secs(1);
        self.last_caret_alpha = -1.0;
        self.mode = Mode::All;
        self.mode_pos = 0.0;
        self.mode_from = 0.0;
        self.mode_to = 0.0;
        self.tab_input_locked = false;
        self.chooser_resume = false;
        self.mode_merging = false;
        self.merge_list_height = BAR_H;
        self.merge_query_dirty = false;
        self.results.clear();
        self.render_rows.clear();
        self.collapsing = false;
        self.selected = 0;
        self.scroll_px = 0.0;
        self.scroll_target = 0.0;
        self.scroll_end_pinned = false;
        self.scroll_tick_at = None;
        self.scrollbar_drag = None;
        self.separator_before = None;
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
        eprintln!("hks-shell: namespace={namespace}, shadow padding={padding}");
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
        // preferred_scale event drives `self.preferred_scale`; step 2.2.1 only
        // logs it — the renderer is untouched here.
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

        layer_surface.set_size(on_w as u32, on_h as u32);
        layer_surface.set_anchor(Anchor::TOP | Anchor::LEFT);
        if crate::perf::scripted() {
            // The benchmark overlays the desktop without capturing input.
            layer_surface.set_keyboard_interactivity(KeyboardInteractivity::None);
            let empty = self.compositor.create_region(queue_handle, ());
            layer_surface.wl_surface().set_input_region(Some(&empty));
            empty.destroy();
        } else {
            layer_surface.set_keyboard_interactivity(KeyboardInteractivity::Exclusive);
        }
        let left = ((self.output_width - on_w) / 2).max(0);
        // Fixed top edge at `vertical_anchor` of the screen; the panel grows down.
        let top = ((self.output_height as f32) * self.vertical_anchor) as i32;
        layer_surface.set_margin(top.max(0) - padding, 0, 0, left);

        layer_surface.commit();

        self.ui = Some(Ui {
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
    pub fn hide(&mut self) {
        if self.close_anim.is_some() || self.ui.is_none() {
            return;
        }
        if self.ui.as_ref().is_none_or(|ui| ui.renderer.is_none()) {
            self.hide_now();
            return;
        }
        self.window_phase = WindowPhase::Closing;
        self.held_key = None;
        self.scrollbar_drag = None;
        let pose = self
            .intro_t()
            .map(opening_pose)
            .unwrap_or([1.0, 1.0, 1.0, 0.0]);
        self.intro_active = false;
        self.close_anim = Some((Instant::now(), pose));
        self.dirty = true;
    }

    fn hide_now(&mut self) {
        if let Some(r) = self.ui.as_mut().and_then(|u| u.renderer.as_mut()) {
            r.collect_gpu_profile();
        }
        crate::perf::report();
        self.close_anim = None;
        self.tab_input_locked = false;
        self.held_key = None;
        self.scrollbar_drag = None;
        self.intro_active = false;
        self.intro_armed = false;
        self.dirty = false;
        if let Some(mut ui) = self.ui.take() {
            if crate::gpu_persistence_enabled() {
                if let Some(mut renderer) = ui.renderer.take() {
                    renderer.detach_surface();
                    self.parked_renderer = Some(renderer);
                }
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
        self.results.clear();
        self.render_rows.clear();
        self.window_phase = WindowPhase::Hidden;
        self.icon_cache.borrow().report_memory("hidden");
        if crate::perf::scripted() {
            eprintln!("[profile] hidden");
        }
    }

    /// A failed presentation surface is never parked for reuse. The daemon
    /// and index survive, and the next open initializes a clean renderer.
    fn discard_failed_surface(&mut self) {
        eprintln!("[gpu-lifetime] invalid presentation surface; discarding renderer");
        if let Some(ui) = self.ui.as_mut() {
            drop(ui.renderer.take());
        }
        self.parked_renderer = None;
        self.hide_now();
    }

    fn ensure_renderer(&mut self, connection: &Connection) {
        let glass_params = self.glass_params;
        let icon_cache = self.icon_cache.clone();
        // The compositor's preferred output scale if it has reported one by now,
        // else 1.0. Read before the mutable `ui` borrow below.
        let render_scale = self.preferred_scale.unwrap_or(1.0);
        let Some(ui) = self.ui.as_mut() else {
            return;
        };
        if ui.renderer.is_some() {
            return;
        }
        let display_ptr = connection.backend().display_ptr() as *mut c_void;
        let surface_ptr = ui.layer_surface.wl_surface().id().as_ptr() as *mut c_void;

        let started = Instant::now();
        let canvas_height = ui.canvas_height.map(|h| h as u32);
        let parked = self.parked_renderer.take();
        let mut renderer = if let Some(mut r) = parked {
            if r.reattach_surface(
                display_ptr,
                surface_ptr,
                ui.surface_width as u32,
                ui.surface_height as u32,
                render_scale,
                glass_params,
                ui.background_effect.is_some(),
                canvas_height,
            ) {
                eprintln!(
                    "[gpu-lifetime] reused renderer in {:.3} ms",
                    started.elapsed().as_secs_f64() * 1000.0
                );
                r
            } else {
                drop(r);
                eprintln!("[gpu-lifetime] incompatible surface; rebuilding renderer");
                Renderer::new(
                    display_ptr,
                    surface_ptr,
                    ui.surface_width as u32,
                    ui.surface_height as u32,
                    render_scale,
                    glass_params,
                    icon_cache.clone(),
                    ui.background_effect.is_some(),
                    canvas_height,
                )
            }
        } else {
            eprintln!("[2.2.2a] renderer created at render_scale = {render_scale}");
            Renderer::new(
                display_ptr,
                surface_ptr,
                ui.surface_width as u32,
                ui.surface_height as u32,
                render_scale,
                glass_params,
                icon_cache,
                ui.background_effect.is_some(),
                canvas_height,
            )
        };
        renderer.set_transition(opening_pose(0.0));
        ui.renderer = Some(renderer);
    }

    /// Apply a key press to the search query. Shared by press and key-repeat.
    fn handle_key(&mut self, event: &KeyEvent) {
        if self.close_anim.is_some() || self.tab_input_locked {
            return;
        }
        match event.keysym {
            Keysym::Escape => self.hide(),
            Keysym::Return | Keysym::KP_Enter => {
                if self.mode_chooser_active() {
                    self.close_mode_chooser(false, true);
                    return;
                }
                if let Some(result) = self.results.get(self.selected).cloned() {
                    // Match the pointer path: never activate (or dismiss on) a
                    // non-selectable row — "Indexing…", "No results",
                    // "Directory not found" and section separators do nothing.
                    if !result.is_selectable() {
                        return;
                    }
                    // Launch first, then bookkeep: recording (usage + recent)
                    // must never sit between the keypress and the app starting.
                    result.action.run();
                    self.record_activation(&result);
                    self.hide();
                }
            }
            Keysym::Up => self.move_selection(-1),
            Keysym::Down => {
                if self.mode_merging {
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
                if self.results.is_empty() && self.query.trim().is_empty() {
                    self.on_query_changed();
                } else {
                    self.move_selection(1);
                }
            }
            Keysym::Left => self.move_cursor(-1),
            Keysym::Right => {
                // At the end of the line, → accepts the inline `in:` completion
                // (fish-style); otherwise it just moves the cursor.
                if self.cursor == self.query.len()
                    && let Some(accept) = self.ghost_accept.take()
                {
                    self.fill_query(accept);
                    return;
                }
                if self.cursor == self.query.len() {
                    if let Some((_, accept)) = self.result_completion() {
                        self.fill_query(accept);
                        return;
                    }
                }
                self.move_cursor(1);
            }
            Keysym::Home => self.set_cursor(0),
            Keysym::End => self.set_cursor(self.query.len()),
            // Cycle the search scope, Spotlight style; keep the typed query.
            // Tab forward through the four scopes, Shift+Tab backward.
            Keysym::Tab => self.cycle_mode_chooser(false),
            Keysym::ISO_Left_Tab => self.cycle_mode_chooser(true),
            Keysym::BackSpace => self.delete_back(),
            Keysym::Delete => self.delete_forward(),
            _ => {
                if let Some(text) = &event.utf8
                    && !text.is_empty()
                    && !text.chars().any(char::is_control)
                {
                    self.query.insert_str(self.cursor, text);
                    self.cursor += text.len();
                    self.on_query_changed();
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
        // The inline `in:` ghost only shows with the caret at the end of the
        // line, so recompute it whenever the caret moves.
        self.update_ghost();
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
    /// First selectable row (skips separators / info rows), or 0 if none.
    fn first_selectable(&self) -> usize {
        self.results
            .iter()
            .position(|r| r.is_selectable())
            .unwrap_or(0)
    }

    fn move_selection(&mut self, delta: i32) {
        if self.mode_merging {
            return;
        }
        self.scrollbar_drag = None;
        let n = self.results.len() as i32;
        let step = if delta < 0 { -1 } else { 1 };
        // Step in the requested direction, skipping non-selectable rows
        // (separators/info). Bail if there's no selectable row that way.
        let mut i = self.selected as i32;
        loop {
            i += step;
            if i < 0 || i >= n {
                return;
            }
            if self.results[i as usize].is_selectable() {
                self.selected = i as usize;
                break;
            }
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
        let p = progress(self.sel_anim.elapsed().as_secs_f32(), SEL_GROW_DUR);
        // Slight overshoot (same family as the mode indicator).
        let g = cubic_bezier(0.34, 1.2, 0.5, 1.0, p);
        if (g - self.sel_grow).abs() > 0.0005 {
            self.sel_grow = g;
            self.refresh_visual();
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
        REVEAL_FADE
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
        if let Some(ui) = self.ui.as_mut()
            && let Some(renderer) = ui.renderer.as_mut()
        {
            renderer.apply_reveal(rt);
        }
        self.dirty = true;
        if done {
            self.revealing = false;
        }
    }

    /// Use the committed visible height once settled, rather than assuming
    /// the requested height and the current renderer extent are identical.
    fn scroll_view_height(&self) -> f32 {
        if self.mode_merging && self.merge_list_height > BAR_H {
            return self.merge_list_height;
        }
        if self.collapsing {
            return self.panel_from.max(self.panel_to);
        }
        let target = self.target_height() as f32;
        if self.panel_animating() {
            return target;
        }
        self.ui.as_ref().map_or(target, |ui| {
            let actual = ui
                .renderer
                .as_ref()
                .map_or(ui.surface_height as f32, |r| r.visible_panel_height());
            target.min(actual).min(self.panel_h)
        })
    }
    fn browse_separator(&self) -> Option<usize> {
        let rows = if self.collapsing {
            &self.render_rows
        } else {
            &self.results
        };
        self.separator_before.filter(|&s| {
            s > 0
                && s < rows.len()
                && !rows
                    .first()
                    .is_some_and(|r| r.source == ResultSource::Calculator)
        })
    }
    /// Maximum scroll offset in logical px (0 when everything fits).
    fn max_scroll_px(&self) -> f32 {
        result_scroll_limit(
            self.results.len(),
            self.scroll_view_height(),
            self.browse_separator(),
        )
    }

    // Preserve an explicitly reached end across configure/height changes.
    // Never force an arbitrary intermediate scroll position to the end.
    fn reconcile_scroll_range(&mut self, max: f32) {
        (self.scroll_px, self.scroll_target) = reconcile_scroll(
            self.scroll_px,
            self.scroll_target,
            max,
            self.scroll_end_pinned && !self.collapsing,
        );
    }
    fn report_scroll(&self, event: &str) {
        if std::env::var_os("HKS_SCROLL_DEBUG").is_none() {
            return;
        }
        let h = self.scroll_view_height();
        let actual = self
            .ui
            .as_ref()
            .and_then(|u| u.renderer.as_ref())
            .map_or(h, |r| r.visible_panel_height());
        let n = self.results.len();
        let max = self.max_scroll_px();
        let last_bottom = RESULTS_TOP + row_offset(n, self.browse_separator()) - self.scroll_px;
        eprintln!(
            "[scroll-v3] {event}: rows={n} view={h:.2} renderer={actual:.2} offset={:.2} target={:.2} max={max:.2} last_bottom={last_bottom:.2} remaining={:.2} pinned={}",
            self.scroll_px,
            self.scroll_target,
            max - self.scroll_px,
            self.scroll_end_pinned
        );
    }

    /// Snap the scroll target (row-aligned) so `selected` is fully visible.
    fn scroll_into_view(&mut self) {
        let sel_top = row_offset(self.selected, self.browse_separator());
        let sel_bottom = sel_top + ROW_H;
        let visible = result_viewport_height(self.scroll_view_height());
        let view_bottom = self.scroll_target + visible;
        if sel_top < self.scroll_target {
            self.scroll_target = sel_top;
        } else if sel_bottom > view_bottom {
            self.scroll_target = sel_bottom - visible;
        }
        let max = self.max_scroll_px();
        self.scroll_target = self.scroll_target.clamp(0.0, max);
        self.scroll_end_pinned = max > 0.0 && self.scroll_target >= max;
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
            self.scroll_tick_at = None;
            if self.scroll_px != self.scroll_target {
                self.scroll_px = self.scroll_target;
                self.refresh_visual();
            }
            return;
        }
        let now = Instant::now();
        let dt = self.scroll_tick_at.replace(now).map_or(1.0 / 180.0, |t| {
            now.saturating_duration_since(t).as_secs_f32()
        });
        self.scroll_px += diff * crate::animation::decay_step(0.22, 180.0, dt);
        let settled = (self.scroll_target - self.scroll_px).abs() < 0.4;
        if settled {
            self.scroll_px = self.scroll_target;
            self.scroll_tick_at = None;
        }
        self.refresh_visual();
        if settled && self.scroll_end_pinned {
            self.report_scroll("wheel-settled");
        }
    }

    /// Manual key-repeat (we don't drive sctk's calloop repeat): after an
    /// initial delay, re-fire the held key at a fast interval — arrows step the
    /// selection, Backspace deletes. Returns whether a repeatable key is held.
    pub fn key_held(&self) -> bool {
        self.held_key.is_some()
    }

    pub fn tick_key_repeat(&mut self) {
        if self.tab_input_locked {
            self.held_key = None;
            return;
        }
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

    fn mode_chooser_active(&self) -> bool {
        self.mode_merging || self.mode_to > 0.0 || self.mode_pos > 0.0
    }

    pub fn mode_animating(&self) -> bool {
        self.mode_merging || (self.mode_pos - self.mode_to).abs() > 0.00001
    }

    pub fn tick_mode(&mut self) {
        if self.ui.is_none() || !self.mode_animating() {
            return;
        }
        // Compact chooser keeps the existing result layout unchanged.
        if !self.mode_merging && self.mode_to > 0.0 && self.panel_h > BAR_H + 0.01 {
            self.mode_anim = Instant::now();
            return;
        }
        let base = if self.mode_merging {
            crate::renderer::mode_selector::MERGE_DURATION
        } else {
            crate::renderer::mode_selector::DURATION
        };
        let duration = base * (self.mode_to - self.mode_from).abs().max(0.05);
        let t = progress(self.mode_anim.elapsed().as_secs_f32(), duration);
        self.mode_pos = self.mode_from + (self.mode_to - self.mode_from) * t;
        if t >= 1.0 || (self.mode_pos - self.mode_to).abs() <= 0.00001 {
            self.mode_pos = self.mode_to;
        }
        let finished = self.mode_pos == self.mode_to;
        if self.mode_merging {
            // mode_pos=1 means chooser, 0 means list. Height, body width,
            // droplets and content all sample the same reversible phase.
            let phase = 1.0 - self.mode_pos;
            let available = (self.output_height as f32
                - (self.output_height as f32 * self.vertical_anchor).floor()
                - 8.0)
                .max(RESULTS_TOP + ROW_H + RESULTS_END_PAD);
            let extra = self
                .ui
                .as_ref()
                .and_then(|u| u.canvas_height)
                .map_or(0.0, |capacity| {
                    ((self.merge_list_height - BAR_H) * 0.035)
                        .clamp(0.0, 8.0)
                        .min((available - self.merge_list_height).max(0.0))
                        .min((capacity as f32 - self.merge_list_height).max(0.0))
                });
            self.panel_h = crate::renderer::mode_selector::merge_height_with_extra(
                phase,
                self.merge_list_height,
                extra,
            );
            if let Some(r) = self.ui.as_mut().and_then(|u| u.renderer.as_mut()) {
                r.set_mode_highlight(self.mode.index() as f32, self.mode_pos, true);
            }
            self.set_panel_height(self.panel_h.round() as i32);
            if finished {
                self.mode_merging = false;
                self.panel_spring = 0.0;
                self.panel_from = self.panel_h;
                self.panel_to = self.panel_h;
                self.merge_list_height = BAR_H;
                if self.mode_to > 0.0 {
                    self.chooser_resume = true;
                    self.results.clear();
                    self.render_rows.clear();
                    self.collapsing = false;
                    self.scroll_px = 0.0;
                    self.scroll_target = 0.0;
                    self.scroll_end_pinned = false;
                } else {
                    self.chooser_resume = false;
                    if std::mem::take(&mut self.merge_query_dirty) {
                        self.on_query_changed();
                        return;
                    }
                }
                self.refresh();
            }
            self.dirty = true;
            return;
        }
        if let Some(renderer) = self.ui.as_mut().and_then(|u| u.renderer.as_mut()) {
            renderer.set_mode_highlight(self.mode.index() as f32, self.mode_pos, false);
        }
        self.dirty = true;
        if finished && self.mode_to == 0.0 {
            self.finish_mode_chooser();
        }
    }

    fn retarget_merge(&mut self, to: f32) {
        if self.mode_to == to {
            return;
        }
        self.mode_from = self.mode_pos;
        self.mode_to = to;
        self.mode_anim = Instant::now();
        self.panel_to = if to > 0.0 {
            BAR_H
        } else {
            self.merge_list_height
        };
        self.dirty = true;
    }

    fn cycle_mode_chooser(&mut self, backward: bool) {
        if self.tab_input_locked {
            return;
        }
        self.tab_input_locked = true;
        self.held_key = None;
        self.scrollbar_drag = None;
        self.scroll_target = self.scroll_px;
        self.scroll_tick_at = None;
        self.scroll_end_pinned = false;
        self.update_scrollbar_hover(None);
        self.update_mode_hover(None);
        if self.mode_merging {
            self.retarget_merge(if self.mode_to == 0.0 { 1.0 } else { 0.0 });
            return;
        }
        if self.mode_to == 0.0 {
            self.end_intro();
            if !self.results.is_empty() && self.panel_h > BAR_H + 0.5 && self.mode_pos == 0.0 {
                // Retain the mounted rows and current scroll offset until
                // the reverse completes. A second Tab can restore them.
                self.mode_merging = true;
                self.merge_list_height = self.panel_h;
                self.merge_query_dirty = false;
                self.chooser_resume = true;
                self.revealing = false;
                self.scroll_target = self.scroll_px;
                self.scroll_tick_at = None;
                self.scroll_end_pinned = false;
                self.hovered_row = None;
                self.copy_hover = false;
                self.mode_from = 0.0;
                self.mode_to = 1.0;
                self.set_panel_target(BAR_H);
                self.mode_anim = Instant::now();
                return;
            }
            self.chooser_resume |= !self.results.is_empty() || self.collapsing;
            if !self.results.is_empty() {
                self.render_rows = std::mem::take(&mut self.results);
                self.collapsing = true;
            }
            self.revealing = false;
            self.hovered_row = None;
            self.copy_hover = false;
            self.mode_from = self.mode_pos;
            self.mode_to = 1.0;
            self.mode_anim = Instant::now();
            self.set_panel_target(BAR_H);
            return;
        }
        self.mode = if backward {
            self.mode.prev()
        } else {
            self.mode.next()
        };
        self.refresh();
    }

    fn close_mode_chooser(&mut self, reset: bool, resume: bool) {
        if self.mode_merging {
            if !reset {
                self.retarget_merge(0.0);
            }
            return;
        }
        if reset {
            self.mode = Mode::All;
        }
        self.chooser_resume |= resume;
        let into_list = self.chooser_resume || self.mode != Mode::All || !self.query.is_empty();
        self.mode_from = self.mode_pos;
        self.mode_to = 0.0;
        self.mode_anim = Instant::now();
        if self.mode_pos == 0.0 {
            self.finish_mode_chooser();
        } else if into_list && self.mode_pos >= 0.999 && self.panel_h <= BAR_H + 0.01 {
            self.mode_merging = true;
            self.merge_list_height = BAR_H;
            self.merge_query_dirty = false;
            self.chooser_resume = false;
            self.on_query_changed();
        } else {
            self.refresh();
        }
    }

    fn finish_mode_chooser(&mut self) {
        let resume = std::mem::take(&mut self.chooser_resume);
        if resume || self.mode != Mode::All || !self.query.is_empty() {
            self.on_query_changed();
        } else {
            self.refresh();
        }
    }

    fn mode_button_at(&self, x: f32, y: f32) -> Option<Mode> {
        if self.mode_merging || self.mode_to == 0.0 {
            return None;
        }
        crate::renderer::mode_selector::hit(self.surface_width as f32, self.mode_pos, x, y)
            .map(|i| crate::search::MODES[i + 1])
    }

    /// Persist any pending personal-usage changes. Driven from the idle tick so
    /// disk I/O stays off the Enter → launch path (it's a no-op unless a recent
    /// activation left the store dirty).
    pub fn flush_usage(&mut self) {
        self.search.flush_usage();
    }

    /// Drain completed reads without waiting on the selection owner.
    pub fn tick_clipboard(&mut self, updates: &std::sync::mpsc::Receiver<Option<String>>) {
        if !crate::clipboard::update_history(&mut self.clipboard_history, updates) {
            return;
        }
        if self.mode == Mode::Clipboard && self.ui.is_some() && !self.mode_chooser_active() {
            self.on_query_changed();
        }
    }

    /// Handle a left click at design-space coords: a mode button switches the
    /// scope; a result row selects + launches it.
    fn handle_click(&mut self, dx: f32, dy: f32) {
        if dy < BAR_H {
            if let Some(mode) = self.mode_button_at(dx, dy) {
                self.mode = mode;
                self.close_mode_chooser(false, true);
            }
            return;
        }
        if self.mode_chooser_active() {
            return;
        }
        // Result rows.
        let Some(idx) = row_at(dy - RESULTS_TOP + self.scroll_px, self.browse_separator()) else {
            return;
        };
        let Some(result) = self.results.get(idx).cloned() else {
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
        self.selected = idx;
        // Launch first, then bookkeep (see the keyboard path).
        result.action.run();
        self.record_activation(&result);
        self.hide();
    }

    /// Record an activation into both the recent-apps history (browse) and the
    /// personal usage store (query-affinity + frecency ranking). Only App/File
    /// results persist usage; clipboard/calculator have no stable id.
    fn record_activation(&mut self, result: &SearchResult) {
        crate::search::record(result);
        if result.source.persists_usage()
            && let Some(id) = &result.id
        {
            let term = SearchRequest::build(self.mode, &self.query).term;
            let id = id.clone();
            self.search.record_usage(&id, &term);
        }
    }

    /// Replace the query with `text`, move the cursor to the end, and re-run the
    /// search — used to accept an inline `in:` completion.
    fn fill_query(&mut self, text: String) {
        self.query = text;
        self.cursor = self.query.len();
        self.on_query_changed();
    }

    /// Prefix completion follows the current keyboard selection. Do not
    /// replace fuzzy queries, explicit filters or clipboard content.
    fn result_completion(&self) -> Option<(String, String)> {
        if self.collapsing
            || self.mode_chooser_active()
            || self.cursor != self.query.len()
            || !self.ghost_tail.is_empty()
            || self.query.trim().is_empty()
            || self.query.trim() != self.query
        {
            return None;
        }
        let req = SearchRequest::build(self.mode, &self.query);
        if !matches!(req.scope, Scope::None) || req.extension.is_some() {
            return None;
        }
        let result = self.results.get(self.selected)?;
        if !matches!(
            result.source,
            ResultSource::App | ResultSource::FileName | ResultSource::FileContent
        ) || !matches!(&result.action, Action::Launch { .. } | Action::Open { .. })
        {
            return None;
        }
        let tail = completion_suffix(&self.query, &result.title)?;
        Some((tail, result.title.clone()))
    }

    /// Recompute the inline `in:<dir>` completion for the current query. Sets
    /// `ghost_tail` (dim suffix shown after the query) and `ghost_accept` (the
    /// full text `→` fills in), or clears both when no completion applies. Only
    /// active in file-searching modes with the caret at the end of the line.
    fn update_ghost(&mut self) {
        self.ghost_tail = String::new();
        self.ghost_accept = None;
        if !matches!(self.mode, Mode::All | Mode::Files) || self.cursor != self.query.len() {
            return;
        }
        let Scope::Suggest(partial) = SearchRequest::build(self.mode, &self.query).scope else {
            return;
        };
        let Some(full) = crate::search::complete_dir(&partial) else {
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
        self.ghost_tail = tail.to_string();
        // Accept drills one level: keep it a still-typing scope (trailing "/")
        // so → can be pressed again; a space then commits the scope. Quote paths
        // with spaces (reopen the quote so it stays in the "typing" state).
        self.ghost_accept = Some(if full.contains(' ') {
            format!("in:\"{full}/")
        } else {
            format!("in:{full}/")
        });
    }

    /// Whether design-space point `(dx, dy)` is over the calculator card's copy
    /// button (the only place a click copies the answer).
    fn over_copy_button(&self, dx: f32, dy: f32) -> bool {
        self.results
            .first()
            .is_some_and(|r| r.source == ResultSource::Calculator)
            && {
                let bx = self.surface_width as f32 - 34.0;
                let by = RESULTS_TOP + 28.5 - self.scroll_px;
                ((dx - bx).powi(2) + (dy - by).powi(2)).sqrt() <= 15.0
            }
    }

    /// Update the calculator copy-button hover from a pointer position in design
    /// space (`None` = pointer left the surface). Redraws only when it changes.
    fn update_copy_hover(&mut self, pos: Option<(f32, f32)>) {
        let over = pos.is_some_and(|(dx, dy)| self.over_copy_button(dx, dy));
        if over != self.copy_hover {
            self.copy_hover = over;
            if let Some(r) = self.ui.as_mut().and_then(|u| u.renderer.as_mut()) {
                r.set_copy_hover(over);
            }
            self.render_now();
        }
    }

    // Use the identical visible height as Uniforms::new, including the
    // fractional height of the fixed canvas. Never use backing capacity.
    fn scrollbar_paint_height(&self) -> Option<f32> {
        let ui = self.ui.as_ref()?;
        Some(
            ui.renderer
                .as_ref()
                .map_or(ui.surface_height as f32, |r| r.visible_panel_height()),
        )
    }
    /// Same logical geometry as the painted scrollbar. Hit region is wider
    /// than the visible 5px thumb, so it remains easy to grab.
    fn scrollbar_metrics(&self) -> Option<(f32, f32, f32, f32, f32)> {
        if self.collapsing
            || self.mode_chooser_active()
            || self.close_anim.is_some()
            || self.max_scroll_px() <= 0.0
        {
            return None;
        }
        let h = self.scrollbar_paint_height()?;
        let track_top = if self
            .results
            .first()
            .is_some_and(|r| r.source == ResultSource::Calculator)
        {
            RESULTS_TOP + ROW_H + 12.0
        } else {
            RESULTS_TOP
        };
        let track_bottom = scrollbar_track_bottom(h);
        if track_bottom <= track_top {
            return None;
        }
        let max = self.max_scroll_px();
        let (thumb_top, thumb_h) = scrollbar_geometry(
            self.results.len(),
            h,
            track_top,
            self.scroll_px,
            max,
            self.browse_separator(),
        );
        if thumb_h <= 0.0 || track_bottom - track_top <= thumb_h {
            return None;
        }
        Some((track_top, track_bottom, thumb_top, thumb_h, max))
    }
    fn over_scrollbar(&self, x: f32, y: f32) -> bool {
        self.scrollbar_metrics()
            .is_some_and(|(top, bottom, _, _, _)| {
                (x - (self.surface_width as f32 - 8.0)).abs() <= 7.0
                    && y >= top
                    && y <= bottom.min(self.panel_h)
            })
    }
    /// Consume presses on the track before result activation. Grabbing the
    /// thumb preserves its pointer offset; a track click centers it there.
    fn begin_scrollbar_drag(&mut self, x: f32, y: f32) -> bool {
        if !self.over_scrollbar(x, y) {
            return false;
        }
        let Some((_, _, top, height, _)) = self.scrollbar_metrics() else {
            return false;
        };
        let on_thumb = y >= top && y <= top + height;
        let anchor = if on_thumb { (y - top) / height } else { 0.5 };
        self.scrollbar_drag = Some(anchor);
        self.scroll_target = self.scroll_px;
        self.scroll_tick_at = None;
        self.update_hovered_row(None);
        self.update_copy_hover(None);
        // A press on an existing thumb must not move the list. Only a
        // track click or actual drag motion changes its position.
        if !on_thumb {
            self.drag_scrollbar(y);
        }
        true
    }
    fn drag_scrollbar(&mut self, y: f32) {
        let Some(anchor) = self.scrollbar_drag else {
            return;
        };
        let Some((top, bottom, _, height, max)) = self.scrollbar_metrics() else {
            self.scrollbar_drag = None;
            return;
        };
        let next = scrollbar_offset(y, anchor, top, bottom, height, max);
        self.scroll_end_pinned = max > 0.0 && next >= max;
        if next != self.scroll_px {
            self.scroll_px = next;
            self.scroll_target = next;
            self.refresh_visual();
        }
    }

    /// Whether design-space point `(dx, dy)` is over something clickable (a mode
    /// button or a selectable result row) — mirrors `handle_click`'s hit-testing.
    fn point_is_clickable(&self, dx: f32, dy: f32) -> bool {
        if self.scrollbar_drag.is_some() || self.over_scrollbar(dx, dy) {
            return true;
        }
        if dy < BAR_H {
            return self.mode_button_at(dx, dy).is_some();
        }
        if self.mode_chooser_active() {
            return false;
        }
        let Some(idx) = row_at(dy - RESULTS_TOP + self.scroll_px, self.browse_separator()) else {
            return false;
        };
        match self.results.get(idx) {
            // The calculator card is clickable only on its copy button.
            Some(r) if r.source == ResultSource::Calculator => self.over_copy_button(dx, dy),
            Some(r) => !matches!(r.action, Action::None),
            None => false,
        }
    }

    /// Switch the pointer between the "hand" (over clickable elements) and the
    /// default arrow, based on a design-space position. No-op without the
    /// cursor-shape protocol, or when the cursor is already right.
    fn update_mode_hover(&mut self, pos: Option<(f32, f32)>) {
        let hover = pos
            .and_then(|(x, y)| self.mode_button_at(x, y))
            .and_then(|mode| (mode.index() as usize).checked_sub(1));
        if let Some(r) = self.ui.as_mut().and_then(|u| u.renderer.as_mut()) {
            if r.set_mode_hover(hover) {
                self.dirty = true;
            }
        }
    }

    fn update_scrollbar_hover(&mut self, pos: Option<(f32, f32)>) {
        let hover =
            pos.is_some_and(|(x, y)| self.scrollbar_drag.is_some() || self.over_scrollbar(x, y));
        if let Some(r) = self.ui.as_mut().and_then(|u| u.renderer.as_mut()) {
            if r.set_scrollbar_hover(hover) {
                self.dirty = true;
            }
        }
    }

    fn update_cursor(&mut self, dx: f32, dy: f32) {
        self.update_scrollbar_hover(Some((dx, dy)));
        self.update_mode_hover(Some((dx, dy)));
        let want_pointer = self.point_is_clickable(dx, dy);
        if want_pointer == self.cursor_is_pointer {
            return;
        }
        self.cursor_is_pointer = want_pointer;
        if let Some(device) = &self.cursor_shape_device {
            let shape = if want_pointer {
                Shape::Pointer
            } else {
                Shape::Default
            };
            device.set_shape(self.pointer_serial, shape);
        }
    }

    /// Update the mouse-hover row from a design-space position (`None` = pointer
    /// left the surface). A hoverable row is a selectable, openable result that
    /// isn't the calculator card. Refreshes only when the hovered row changes.
    fn update_hovered_row(&mut self, pos: Option<(f32, f32)>) {
        let new_hover = pos.and_then(|(dx, dy)| {
            if self.mode_merging
                || self.scrollbar_drag.is_some()
                || self.over_scrollbar(dx, dy)
                || dy < BAR_H
            {
                return None;
            }
            let idx = row_at(dy - RESULTS_TOP + self.scroll_px, self.browse_separator())?;
            match self.results.get(idx) {
                // Any selectable result except the calculator card (copy button).
                Some(r) if r.is_selectable() && r.source != ResultSource::Calculator => Some(idx),
                _ => None,
            }
        });
        if new_hover != self.hovered_row {
            self.hovered_row = new_hover;
            self.refresh();
        }
    }

    /// Compute the result list for the current query + mode (no side effects):
    /// the command palette, clipboard history, the empty-query browse listing, or
    /// a normal ranked search.
    fn compute_results(&self) -> Vec<SearchResult> {
        let q = self.query.trim();
        // Auto-calculator: an obvious math expression stands on its own — just the
        // answer card, with no file/app/clipboard matches below it.
        if let Some(calc_row) = crate::search::calc_auto(q) {
            return vec![calc_row];
        }
        // While typing an `in:<dir>` scope, the inline ghost handles completion —
        // no result rows (and no "No results"); the panel stays a bar.
        if matches!(self.mode, Mode::All | Mode::Files)
            && matches!(SearchRequest::build(self.mode, q).scope, Scope::Suggest(_))
        {
            return Vec::new();
        }
        let mut results = if q.is_empty() {
            // Useful empty state (all modes): recent items, a separator, then
            // everything else in the mode. Not the same as `/all`.
            self.search.browse(self.mode, &self.clipboard_history)
        } else if self.mode == Mode::Clipboard {
            // Clipboard owns its history; a typed query filters it.
            crate::clipboard::results(&self.clipboard_history, &self.query)
        } else {
            self.search
                .query(self.mode, &self.query, &self.clipboard_history)
        };
        // Empty state: a non-blank query with no matches shows a message row.
        if results.is_empty() && !q.is_empty() {
            results.push(SearchResult::info("No results", None));
        }
        results
    }

    /// Re-run the search after the query changed, resize the panel and redraw.
    fn on_query_changed(&mut self) {
        self.scrollbar_drag = None;
        if self.mode_merging && self.merge_list_height > BAR_H {
            // Do not change the height endpoint or replace rows mid-morph.
            self.merge_query_dirty = true;
            self.retarget_merge(0.0);
            self.refresh();
            return;
        }
        if self.mode_chooser_active() && !self.mode_merging {
            self.close_mode_chooser(false, true);
            return;
        }
        // The open stretch is an entrance flourish; once the user starts editing
        // (which grows/collapses the list), snap it to rest so the two don't
        // fight — otherwise the list stretches horizontally as it expands.
        self.end_intro();
        self.cursor = self.cursor.min(self.query.len());
        self.update_ghost();
        let mut new_results = self.compute_results();
        // The browse separator is a marker, not a real row: record where it sits
        // (the divider draws on that row boundary) and drop it so it takes no
        // vertical space. Removing it leaves the boundary index pointing at the
        // first "all" row.
        let old_separator = self.separator_before;
        self.separator_before = new_results
            .iter()
            .position(|r| r.source == ResultSource::Separator);
        new_results.retain(|r| r.source != ResultSource::Separator);
        // A divider sits just below the calculator field when other results
        // follow it (so the answer reads as its own block under the search bar).
        if self.separator_before.is_none()
            && new_results
                .first()
                .is_some_and(|r| r.source == ResultSource::Calculator)
            && new_results.len() > 1
        {
            self.separator_before = Some(1);
        }

        if new_results.is_empty() {
            // No list: keep the ordinary compact close.
            if self.mode_merging {
                self.mode_merging = false;
                self.merge_list_height = BAR_H;
                self.mode_from = self.mode_pos;
                self.mode_anim = Instant::now();
            }
            // Nothing to show → collapse. Keep the current rows mounted for
            // rendering so the panel tweens shut *with* its rows (no teleport);
            // they're discarded when the collapse finishes (tick_panel).
            if !self.results.is_empty() {
                self.separator_before = old_separator;
                self.render_rows = std::mem::take(&mut self.results);
                self.collapsing = true;
            }
            self.revealing = false;
            self.caret_clock = Instant::now();
            self.set_panel_target(SURFACE_HEIGHT as f32);
            self.refresh();
            return;
        }

        let opening_list = self.results.is_empty();
        self.collapsing = false;
        self.render_rows.clear();
        self.results = new_results;
        self.selected = self.first_selectable();
        // The results changed under the pointer; drop any stale hover (a real
        // mouse move re-establishes it).
        self.hovered_row = None;
        // Re-filter keeps the lift at full (no per-keystroke pop).
        self.sel_grow = 1.0;
        self.sel_anim = Instant::now() - Duration::from_secs(1);
        self.scroll_px = 0.0;
        self.scroll_target = 0.0;
        self.scroll_end_pinned = false;
        self.caret_clock = Instant::now(); // caret solid right after typing
        // The merge owns its reversible reveal. Ordinary compact-to-list
        // expansions reveal every time; re-filtering a mounted list does not
        // restart the reveal or jump to full opacity mid-animation.
        if self.mode_merging {
            self.revealing = false;
            self.reveal_armed = false;
        } else if self.reveal_armed || opening_list {
            self.revealing = true;
            self.reveal_anim = Instant::now();
            self.reveal_armed = false;
        }
        // Push the calculator answer to the renderer first so its wrapped height
        // is measured before `sync_panel` sizes the panel to fit it.
        self.push_calc_answer();
        self.sync_panel();
    }

    /// Push the current calculator answer/expression (if any) to the renderer so
    /// its wrapped line count — and thus the card's downward growth — is known
    /// before the panel height is computed. A no-op for non-calc results.
    fn push_calc_answer(&mut self) {
        let calc = self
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
        let alpha = caret_alpha(self.caret_clock.elapsed());
        // Only redraw when the caret actually changed — otherwise the whole panel
        // (and the compositor frost/noise behind it) would re-render every tick.
        if (alpha - self.last_caret_alpha).abs() < 0.02 {
            return;
        }
        self.last_caret_alpha = alpha;
        if let Some(ui) = self.ui.as_mut()
            && let Some(renderer) = ui.renderer.as_mut()
        {
            renderer.set_caret_alpha(alpha);
        }
        self.dirty = true;
    }

    /// Height the panel needs to show the current results (grows downward).
    fn target_height(&self) -> i32 {
        let rows = self.results.len().min(MAX_ROWS);
        if rows == 0 {
            BAR_H as i32
        } else {
            // A little extra breathing room below a calculator answer card.
            let calc_pad = if self
                .results
                .first()
                .is_some_and(|r| r.source == ResultSource::Calculator)
            {
                5.0
            } else {
                0.0
            };
            // A tall/wrapped calculator answer grows the card downward; grow the
            // panel by the same amount (0 for a normal answer or non-calc rows).
            let calc_grow = self
                .ui
                .as_ref()
                .and_then(|u| u.renderer.as_ref())
                .map(|r| r.calc_grow())
                .unwrap_or(0.0);
            let end_pad = if self.results.len() == 1
                && matches!(&self.results[0].action, Action::None)
            {
                INFO_END_PAD
            } else if self.results.len() == 1 && self.results[0].source != ResultSource::Calculator
            {
                SINGLE_RESULT_END_PAD
            } else {
                RESULTS_END_PAD
            };
            let natural = RESULTS_TOP
                + row_offset(rows, self.browse_separator().filter(|&s| s < rows))
                + end_pad
                + calc_pad
                + calc_grow;
            // Keep the content (not the transparent shadow) on the output.
            // Short screens simply show fewer rows with the same scroll math.
            let available = (self.output_height as f32
                - (self.output_height as f32 * self.vertical_anchor).floor()
                - 8.0)
                .max(RESULTS_TOP + ROW_H + RESULTS_END_PAD);
            natural.min(available).ceil() as i32
        }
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

    // The animation is a GPU composition transform, not a Wayland resize.
    fn intro_offset(&self) -> (i32, i32) {
        (0, 0)
    }

    /// Apply a concrete panel height (design px): rebuild the rounded blur
    /// region to match and resize the surface, folding in the intro stretch
    /// offset. The compositor's configure then drives the redraw (resize
    /// renderer + render). Returns `true` if it actually committed a resize
    /// (so the caller knows whether a redraw is already coming).
    fn set_panel_height(&mut self, h: i32) -> bool {
        if let Some(ui) = self.ui.as_mut()
            && ui.canvas_height.is_some()
        {
            ui.surface_height = h;
            if let Some(r) = ui.renderer.as_mut() {
                r.resize(ui.surface_width as u32, h.max(1) as u32);
                r.set_visual_height(self.panel_h);
            }
            // A fractional height change also moves the scrollbar endpoint.
            self.refresh_visual();
            return false;
        }
        let (dw, dh) = self.intro_offset();
        let padding = self.ui.as_ref().unwrap().padding;
        let on_w = on_screen(self.ui.as_ref().unwrap().surface_width) + dw + 2 * padding;
        let on_h = on_screen(h) + dh + 2 * padding;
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
        // Keep the panel horizontally centred as the width breathes.
        let left = ((self.output_width - on_w) / 2).max(0);
        let top = ((self.output_height as f32) * self.vertical_anchor) as i32;
        let ui = self.ui.as_mut().unwrap();
        // NOTE: do NOT set the viewport destination here. The buffer is resized
        // in `configure` (async); setting the destination ahead of that resize
        // makes the current buffer stretch to the new size until it catches up
        // (was causing a vertical stretch of all content as the list grew). The
        // destination is set in `configure`, paired with the buffer resize; the
        // open stretch's smoothness comes from the sub-pixel `content_scale_x`.
        ui.layer_surface
            .set_size(on_w.max(1) as u32, on_h.max(1) as u32);
        ui.layer_surface
            .set_margin(top.max(0) - padding, 0, 0, left);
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
        // The merge has stationary droplets while the body changes height.
        // On fractional outputs a per-frame surface resize changes the raster
        // ratio and asynchronous configure can stretch the old buffer. Promote
        // to the existing fixed-canvas path once, before the first merge frame.
        // Keep it for this open session; demoting mid-animation would rescale
        // the surface again. Require the blur protocol which supplies the
        // matching input region for the unused transparent canvas.
        if self.mode_merging && self.merge_list_height <= BAR_H && target > BAR_H {
            self.merge_list_height = target;
        }
        let promote = self.mode_merging && self.merge_list_height > BAR_H;
        // Only a plain compact -> results expansion springs. Reserve
        // physical backing space before starting, and never overshoot the
        // available output area. Legacy per-frame resize stays monotonic.
        let retarget = (target - self.panel_to).abs() > 0.5;
        let available = (self.output_height as f32
            - (self.output_height as f32 * self.vertical_anchor).floor()
            - 8.0)
            .max(RESULTS_TOP + ROW_H + RESULTS_END_PAD);
        let spring = if retarget
            && !self.mode_merging
            && self.mode_pos <= 0.00001
            && self.panel_h <= BAR_H + 0.5
            && target > BAR_H + 0.5
            && self
                .results
                .first()
                .is_some_and(|r| r.source != ResultSource::Calculator)
            && self.ui.as_ref().is_some_and(|ui| {
                ui.canvas_height.is_some()
                    || (ui.background_effect.is_some()
                        && std::env::var("HKS_FIXED_CANVAS").as_deref() != Ok("0"))
            }) {
            ((target - BAR_H) * 0.035)
                .min(8.0)
                .min((available - target).max(0.0))
        } else if !retarget && !self.mode_merging {
            self.panel_spring
        } else {
            0.0
        };
        if let Some(ui) = self.ui.as_mut() {
            let required = (target + spring)
                .max(if promote {
                    self.merge_list_height
                        + 8.0_f32.min((available - self.merge_list_height).max(0.0))
                } else {
                    BAR_H
                })
                .ceil() as i32;
            let grow = ui.canvas_height.is_some_and(|capacity| required > capacity);
            let enable = (promote || spring > 0.0)
                && ui.canvas_height.is_none()
                && ui.background_effect.is_some()
                && std::env::var("HKS_FIXED_CANVAS").as_deref() != Ok("0");
            if grow || enable {
                let capacity =
                    crate::renderer::scale::canvas_height(required.max(ui.surface_height));
                ui.canvas_height = Some(capacity);
                let (w, h) = (
                    on_screen(ui.surface_width) + 2 * ui.padding,
                    on_screen(capacity) + 2 * ui.padding,
                );
                ui.destination = (w, h);
                self.last_commit_wh = (w, h);
                ui.layer_surface.set_size(w as u32, h as u32);
                ui.layer_surface.commit();
                if let Some(r) = ui.renderer.as_mut() {
                    r.set_canvas_height(capacity as u32);
                    r.set_visual_height(self.panel_h);
                }
                ui.viewport.set_destination(w, h);
                ui.blur_key = None;
            }
        }
        if self.mode_merging && self.merge_list_height > BAR_H {
            self.panel_spring = 0.0;
            self.panel_from = self.merge_list_height;
            self.panel_to = if self.mode_to > 0.0 {
                BAR_H
            } else {
                self.merge_list_height
            };
            self.refresh();
            self.mode_anim = Instant::now();
            return;
        }
        if (target - self.panel_to).abs() > 0.5 {
            self.panel_from = self.panel_h;
            self.panel_to = target;
            self.panel_spring = spring;
            self.panel_anim = Instant::now();
            self.refresh(); // publish changed content before presentation-only ticks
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
        self.panel_spring > 0.0 || (self.panel_h - self.panel_to).abs() > 0.5
    }

    /// Ease the panel height toward its target each frame (§3.1: 190 ms,
    /// cubic-bezier(0.22, 0.61, 0.36, 1)). Resizes the surface per frame; the
    /// glass, shadow, blur region and content all grow together.
    pub fn tick_panel(&mut self) {
        if self.ui.is_none() || self.mode_merging || !self.panel_animating() {
            return;
        }
        let t = self.panel_anim.elapsed().as_secs_f32();
        let spring = self.panel_spring;
        let p = progress(
            t,
            if spring > 0.0 {
                crate::animation::LIST_EXPAND_SECONDS
            } else {
                0.19
            },
        );
        if spring > 0.0 {
            self.panel_h = crate::animation::list_height(self.panel_from, self.panel_to, spring, p);
        } else {
            let ease = cubic_bezier(0.22, 0.61, 0.36, 1.0, p);
            self.panel_h = self.panel_from + (self.panel_to - self.panel_from) * ease;
        }
        if p >= 1.0 || (spring == 0.0 && (self.panel_h - self.panel_to).abs() <= 0.5) {
            self.panel_h = self.panel_to;
            self.panel_spring = 0.0;
        }
        let h = self.panel_h.round() as i32;
        self.set_panel_height(h);

        // Collapse finished: drop the rows we kept mounted for the shrink.
        if self.collapsing && !self.panel_animating() {
            self.collapsing = false;
            self.render_rows.clear();
            self.refresh();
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
        if self.window_phase != WindowPhase::Opening || self.ui.is_none() || !self.intro_active {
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
        let pose = opening_pose(self.intro_anim.elapsed().as_secs_f32());
        if let Some(r) = self.ui.as_mut().and_then(|u| u.renderer.as_mut()) {
            r.set_transition(pose);
        }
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
            r.set_transition([1.0, 1.0, 1.0, 0.0]);
        }
        self.dirty = true;
    }

    pub fn geometry_animating(&self) -> bool {
        self.ui
            .as_ref()
            .and_then(|u| u.renderer.as_ref())
            .is_some_and(|r| r.geometry_animating())
    }

    pub fn tick_geometry(&mut self) {
        if let Some(r) = self.ui.as_mut().and_then(|u| u.renderer.as_mut())
            && r.tick_geometry()
        {
            self.dirty = true;
        }
    }

    fn panel_position(&self, x: f64, y: f64) -> (f32, f32) {
        if let Some(ui) = self.ui.as_ref()
            && let Some(r) = ui.renderer.as_ref()
            && ui.background_effect.is_some()
        {
            return r.panel_position(x, y, ui.destination);
        }
        (x as f32 * UI_SCALE, y as f32 * UI_SCALE)
    }

    /// Animation sampling order is unchanged, with a single subsequent present.
    fn scope_icon_animating(&self) -> bool {
        self.ui
            .as_ref()
            .and_then(|u| u.renderer.as_ref())
            .is_some_and(|r| r.scope_icon_animating())
    }

    pub fn tick_animations(&mut self) {
        if self.ui.is_none() {
            return;
        }
        if let Some((start, pose)) = self.close_anim {
            let p = (start.elapsed().as_secs_f32() / CLOSE_DUR).clamp(0.0, 1.0);
            if p >= 1.0 {
                self.hide_now();
                return;
            }
            if let Some(r) = self.ui.as_mut().and_then(|u| u.renderer.as_mut()) {
                r.set_transition([pose[0], pose[1], pose[2] * (1.0 - p), 12.0 * p]);
            }
            self.dirty = true;
            return;
        }
        self.tick_key_repeat();
        if self.frame_waiting() {
            return;
        }
        self.tick_scroll();
        self.tick_mode();
        if let Some(r) = self.ui.as_mut().and_then(|u| u.renderer.as_mut()) {
            if r.tick_scope_icon() {
                self.dirty = true;
            }
        }
        self.tick_sel_grow();
        self.tick_panel();
        self.tick_reveal();
        self.tick_intro();
        self.tick_geometry();
    }

    fn needs_animation_frames(&self) -> bool {
        self.close_anim.is_some()
            || self.key_held()
            || (!self.frame_waiting()
                && (self.scrolling()
                    || self.mode_animating()
                    || self.sel_grow_animating()
                    || self.panel_animating()
                    || self.reveal_animating()
                    || self.ui_intro_animating()
                    || self.geometry_animating()
                    || self.scope_icon_animating()))
    }

    fn frame_waiting(&self) -> bool {
        if self.close_anim.is_some() {
            return false;
        }
        self.ui.as_ref().is_some_and(|ui| {
            ui.frame_pacing && ui.frame_callback.is_some() && ui.frame_gate.waiting(Instant::now())
        })
    }

    pub fn frame_poll_budget(&self, elapsed: Duration) -> Duration {
        let normal = crate::frame::poll_budget(
            self.has_ui(),
            self.has_ui() && self.needs_animation_frames(),
            elapsed,
        );
        let Some(ui) = self.ui.as_ref() else {
            return normal;
        };
        if !ui.frame_pacing || self.close_anim.is_some() {
            return normal;
        }
        if let Some(wait) = ui.frame_gate.remaining(Instant::now()) {
            return normal.min(wait);
        }
        if self.dirty && ui.renderer.is_some() {
            return Duration::ZERO;
        }
        normal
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
        let animating = self.close_anim.is_some()
            || self.scrolling()
            || self.mode_animating()
            || self.sel_grow_animating()
            || self.panel_animating()
            || self.reveal_animating()
            || self.ui_intro_animating()
            || self.geometry_animating()
            || self.scope_icon_animating();
        let unlock_tab = self.tab_input_locked
            && !self.mode_animating()
            && !self.panel_animating()
            && !self.scope_icon_animating()
            && !self.reveal_animating();
        if let Some(ui) = self.ui.as_mut()
            && let Some(r) = ui.renderer.as_mut()
        {
            let _frame = crate::perf::span(crate::perf::Stage::Frame);
            if let Some(scale) = self.preferred_scale
                && r.set_render_scale(scale)
            {
                ui.blur_key = None;
                eprintln!("[scale] live raster scale = {scale}");
            }
            r.set_surface_destination(ui.destination);
            // Compositor blur has no opacity control. Clear its region on the
            // first rendered frame at or after 60 ms into dismissal, retaining
            // the existing GPU fade and pointer region.
            let disable_blur = self
                .close_anim
                .as_ref()
                .is_some_and(|(start, _)| start.elapsed() >= CLOSE_BLUR_DELAY);
            if let Some(effect) = &ui.background_effect
                && disable_blur
            {
                if !ui.blur_rects.is_empty() || ui.blur_key.is_some() {
                    let empty = self.compositor.create_region(qh, ());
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
                        let region = self.compositor.create_region(qh, ());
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
                        self.tab_input_locked = false;
                    }
                    if self.window_phase == WindowPhase::Opening && !self.intro_active {
                        self.window_phase = WindowPhase::Visible;
                        if crate::perf::scripted() {
                            drop(_frame);
                            eprintln!(
                                "[profile] visible scale={}",
                                self.preferred_scale.unwrap_or(1.0)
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
    fn refresh_visual(&mut self) {
        let _visual = crate::perf::span(crate::perf::Stage::Visual);
        let Some(surface_height) = self.scrollbar_paint_height() else {
            return;
        };
        let rows = if self.collapsing {
            &self.render_rows
        } else {
            &self.results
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
        let selection = (total > 0)
            .then_some(RESULTS_TOP + row_offset(self.selected, section) - self.scroll_px);
        let hovered = if self.collapsing {
            None
        } else {
            self.hovered_row
                .filter(|&i| i != self.selected && i < total)
        };
        let hover_top = hovered.map(|i| RESULTS_TOP + row_offset(i, section) - self.scroll_px);
        let track_top = if calc {
            RESULTS_TOP + ROW_H + 12.0
        } else {
            RESULTS_TOP
        };
        let (sb_top, sb_h) = scrollbar_geometry(
            total,
            surface_height,
            track_top,
            self.scroll_px,
            max_scroll,
            section,
        );
        let reveal = self.reveal_t();
        let caret = caret_alpha(self.caret_clock.elapsed());
        if let Some(r) = self.ui.as_mut().and_then(|u| u.renderer.as_mut()) {
            r.apply_reveal(reveal);
            r.set_sel_grow(self.sel_grow);
            r.set_scroll_offset(self.scroll_px);
            r.set_selection(selection);
            r.set_hover(hover_top);
            r.set_caret_alpha(caret);
            r.set_scrollbar(sb_top, sb_h, track_top);
        }
        self.dirty = true;
    }

    /// Push the current query + results to the renderer and redraw.
    fn refresh(&mut self) {
        let _refresh = crate::perf::span(crate::perf::Stage::Refresh);
        let Some(surface_height) = self.scrollbar_paint_height() else {
            return;
        };

        let (text, placeholder) = if self.query.is_empty() {
            (self.mode.placeholder().to_owned(), true)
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
        let scroll_height = self.scroll_view_height();
        let section = self.browse_separator();
        let max_scroll = result_scroll_limit(row_count, scroll_height, section);
        self.reconcile_scroll_range(max_scroll);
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
        let mut own_icon_tiles = Vec::with_capacity(rows.len());
        for result in rows {
            titles.push(result.title.clone());
            let subtitle = result
                .subtitle
                .as_deref()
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
        let hovered = if self.collapsing {
            None
        } else {
            self.hovered_row
                .filter(|&i| i != self.selected && i < rows.len())
        };
        let hints: Vec<String> = rows
            .iter()
            .enumerate()
            .map(|(i, r)| {
                if matches!(r.action, Action::None) || i == self.selected {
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
                if i != self.selected {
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

        // Selection plate top (logical px, scroll-adjusted); the shader clips it
        // to the results area, so off-screen selections simply don't draw.
        let selection = if rows.is_empty() {
            None
        } else {
            Some(RESULTS_TOP + row_offset(self.selected, section) - self.scroll_px)
        };
        // Mouse-hover plate top (scroll-adjusted); shader clips it to the results.
        let hover_top = hovered.map(|i| RESULTS_TOP + row_offset(i, section) - self.scroll_px);
        let emphasize = rows.len() == 1 && matches!(rows[0].action, Action::None);

        // Browse-section separator line (unscrolled y of the row boundary the
        // divider sits on; the shader offsets it by scroll_offset like the rows).
        // Nudged down a little under the calculator field so it clears the plate.
        let separator_y = if big_answer.is_some() {
            self.separator_before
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
            self.scroll_px,
            max_scroll,
            section,
        );

        let caret = caret_alpha(self.caret_clock.elapsed());
        let mode_pos = self.mode_pos;
        let mode_index = self.mode.index() as f32;
        let sel_grow = self.sel_grow;
        let reveal_t = self.reveal_t();
        let cursor = self.cursor.min(text.len());
        // A completion is continuation of the main query, not small hint
        // text. The action label remains a separate, smaller run.
        let (completion, inline_hint, calculator_hint) = if self.collapsing
            || self.mode_chooser_active()
            || placeholder
            || self.cursor != self.query.len()
        {
            (String::new(), None, false)
        } else if let Some(answer) = big_answer.as_ref() {
            (String::new(), Some(format!("= {answer}")), true)
        } else if !self.ghost_tail.is_empty() {
            (self.ghost_tail.clone(), None, false)
        } else if let Some(result) = self.results.get(self.selected) {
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
        };
        if let Some(ui) = self.ui.as_mut()
            && let Some(renderer) = ui.renderer.as_mut()
        {
            let _layout = crate::perf::span(crate::perf::Stage::Layout);
            // Set the reveal time first so set_results composes row icons at
            // the right opacity and render() fades the row text to match.
            renderer.apply_reveal(reveal_t);
            renderer.set_sel_grow(sel_grow);
            renderer.set_chip("", 0.0);
            renderer.set_mode_highlight(mode_index, mode_pos, self.mode_merging);
            renderer.set_text(&text, placeholder, cursor);
            renderer.set_ghost(&completion);
            renderer.set_hints(&hints, &sel_hints);
            renderer.set_answer(big_answer.as_deref());
            renderer.set_inline_hint(inline_hint.as_deref(), calculator_hint);
            renderer.set_calc_expr(calc_expr.as_deref());
            // With a calc field the search-row divider drops to below it
            // (drawn as the separator), so hide the one under the bar.
            renderer.set_separator(separator_y, big_answer.is_some());
            renderer.set_scroll_offset(self.scroll_px);
            renderer.set_results(
                &titles,
                &subtitles,
                &icons,
                &own_icon_tiles,
                self.mode == Mode::Clipboard,
                emphasize,
                self.selected,
            );
            renderer.set_selection(selection);
            renderer.set_hover(hover_top);
            renderer.set_caret_alpha(caret);
            renderer.set_scrollbar(sb_top, sb_h, sb_track_top);
        }
        self.dirty = true;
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

fn reconcile_scroll(px: f32, target: f32, max: f32, pinned: bool) -> (f32, f32) {
    let settled = (px - target).abs() < 0.4;
    if pinned {
        (if settled { max } else { px.clamp(0.0, max) }, max)
    } else {
        (px.clamp(0.0, max), target.clamp(0.0, max))
    }
}
fn result_viewport_height(panel_height: f32) -> f32 {
    (panel_height - RESULTS_TOP - RESULTS_END_PAD).max(0.0)
}
fn result_scroll_limit(total: usize, panel_height: f32, section: Option<usize>) -> f32 {
    // Compact single-row panels have smaller end insets. A single
    // fully fitting row must not acquire a fake scrollbar.
    if total == 1 && panel_height >= RESULTS_TOP + ROW_H + INFO_END_PAD {
        return 0.0;
    }
    (row_offset(total, section) - result_viewport_height(panel_height)).max(0.0)
}

fn scrollbar_offset(y: f32, anchor: f32, top: f32, bottom: f32, thumb_h: f32, max: f32) -> f32 {
    let travel = bottom - top - thumb_h;
    if travel <= 0.0 || max <= 0.0 {
        return 0.0;
    }
    let pos = y - anchor.clamp(0.0, 1.0) * thumb_h - top;
    // The last few pointer pixels can represent a full row or more.
    // Reserve a small endpoint capture zone and map the rest monotonically.
    let snap = (ROW_H * 1.25 * travel / max)
        .clamp(3.0, 12.0)
        .min(travel * 0.1);
    if pos <= snap {
        return 0.0;
    }
    if pos >= travel - snap {
        return max;
    }
    (pos / travel).clamp(0.0, 1.0) * max
}

#[cfg(test)]
mod scrollbar_drag_tests {
    use super::*;
    #[test]
    fn drag_maps_track_to_entire_scroll_range() {
        assert_eq!(scrollbar_offset(70.0, 0.5, 60.0, 460.0, 40.0, 1800.0), 0.0);
        assert_eq!(
            scrollbar_offset(260.0, 0.5, 60.0, 460.0, 40.0, 1800.0),
            900.0
        );
        assert_eq!(
            scrollbar_offset(470.0, 0.5, 60.0, 460.0, 40.0, 1800.0),
            1800.0
        );
        assert_eq!(scrollbar_offset(200.0, 0.5, 60.0, 100.0, 40.0, 1800.0), 0.0);
    }
    #[test]
    fn short_info_panel_does_not_scroll() {
        assert_eq!(
            result_scroll_limit(1, RESULTS_TOP + ROW_H + INFO_END_PAD, None),
            0.0
        );
        assert_eq!(
            result_scroll_limit(1, RESULTS_TOP + ROW_H + SINGLE_RESULT_END_PAD, None),
            0.0
        );
    }
    #[test]
    fn final_row_is_fully_visible_at_scroll_limit() {
        for total in [11, 25, 100, 1000] {
            for height in [260.0_f32, 450.0, 600.0, 607.0] {
                let max = result_scroll_limit(total, height, None);
                let last_bottom = RESULTS_TOP + total as f32 * ROW_H - max;
                assert!((last_bottom - (height - RESULTS_END_PAD)).abs() < 0.01);
                let (top, thumb) = scrollbar_geometry(total, height, RESULTS_TOP, max, max, None);
                assert!((top + thumb - (scrollbar_track_bottom(height))).abs() < 0.01);
                assert!(
                    (scrollbar_offset(
                        top + thumb * 0.5,
                        0.5,
                        RESULTS_TOP,
                        scrollbar_track_bottom(height),
                        thumb,
                        max
                    ) - max)
                        .abs()
                        < 0.01
                );
            }
        }
        assert_eq!(
            result_scroll_limit(10, RESULTS_TOP + 10.0 * ROW_H + RESULTS_END_PAD, None),
            0.0
        );
        assert!(result_scroll_limit(5, 260.0, None) > 0.0);
    }
    #[test]
    fn pinned_end_survives_visible_height_change() {
        let n = 150;
        let old = result_scroll_limit(n, 607.0, None);
        let new = result_scroll_limit(n, 570.0, None);
        assert_eq!(reconcile_scroll(old, old, new, true), (new, new));
        assert_eq!(
            reconcile_scroll(old - 100.0, old, new, true),
            (old - 100.0, new)
        );
        assert_eq!(reconcile_scroll(150.0, 150.0, new, false), (150.0, 150.0));
        assert_eq!(
            RESULTS_TOP + n as f32 * ROW_H - new,
            570.0 - RESULTS_END_PAD
        );
    }
    #[test]
    fn rounded_corner_endpoint_captures_last_row() {
        let panel = 607.0;
        let total = 150;
        let max = result_scroll_limit(total, panel, None);
        let bottom = scrollbar_track_bottom(panel);
        let (top, thumb) = scrollbar_geometry(total, panel, RESULTS_TOP, max, max, None);
        for anchor in [0.0_f32, 0.25, 0.5, 1.0] {
            let y = top + anchor * thumb - 2.5;
            assert_eq!(
                scrollbar_offset(y, anchor, RESULTS_TOP, bottom, thumb, max),
                max
            );
        }
        let last_bottom = RESULTS_TOP + total as f32 * ROW_H - max;
        assert!((last_bottom - (panel - RESULTS_END_PAD)).abs() < 0.001);
    }
    #[test]
    fn visible_endpoint_maps_to_last_row_at_fractional_heights() {
        for n in [12, 87, 1000] {
            for h in [260.2_f32, 450.5, 567.8, 607.0] {
                let max = result_scroll_limit(n, h, None);
                let bottom = scrollbar_track_bottom(h);
                let (top, thumb) = scrollbar_geometry(n, h, RESULTS_TOP, max, max, None);
                assert!((top + thumb - bottom).abs() < 0.001);
                for anchor in [0.0_f32, 0.5, 1.0] {
                    assert_eq!(
                        scrollbar_offset(
                            top + thumb * anchor,
                            anchor,
                            RESULTS_TOP,
                            bottom,
                            thumb,
                            max
                        ),
                        max
                    );
                    assert_eq!(
                        scrollbar_offset(bottom + 50.0, anchor, RESULTS_TOP, bottom, thumb, max),
                        max
                    );
                }
                assert!(
                    (RESULTS_TOP + n as f32 * ROW_H - max - (h - RESULTS_END_PAD)).abs() < 0.01
                );
            }
        }
    }
    #[test]
    fn separator_gap_is_not_clickable_and_last_row_remains_visible() {
        let section = Some(6);
        for i in 0..20 {
            assert_eq!(
                row_at(row_offset(i, section) + ROW_H * 0.5, section),
                Some(i)
            );
        }
        assert_eq!(row_at(6.0 * ROW_H + SECTION_GAP * 0.5, section), None);
        let h = 567.0;
        let max = result_scroll_limit(87, h, section);
        assert_eq!(max, result_scroll_limit(87, h, None) + SECTION_GAP);
        let (top, thumb) = scrollbar_geometry(87, h, RESULTS_TOP, max, max, section);
        assert!((top + thumb - scrollbar_track_bottom(h)).abs() < 0.001);
        assert!(
            (RESULTS_TOP + row_offset(87, section) - max - (h - RESULTS_END_PAD)).abs() < 0.001
        );
    }
    #[test]
    fn grabbing_thumb_does_not_jump() {
        let max = 1000.0;
        let scroll = 370.0;
        let (top, height) =
            scrollbar_geometry(MAX_ROWS + 20, 500.0, RESULTS_TOP, scroll, max, None);
        for anchor in [0.0_f32, 0.25, 0.5, 1.0] {
            let next = scrollbar_offset(
                top + anchor * height,
                anchor,
                RESULTS_TOP,
                scrollbar_track_bottom(500.0),
                height,
                max,
            );
            assert!((next - scroll).abs() < 0.001);
        }
    }
}

fn scrollbar_geometry(
    total: usize,
    surface_height: f32,
    track_top: f32,
    scroll_px: f32,
    max_scroll: f32,
    section: Option<usize>,
) -> (f32, f32) {
    if total == 0 || max_scroll <= 0.0 {
        return (0.0, 0.0);
    }
    let track_h = scrollbar_track_bottom(surface_height) - track_top;
    if track_h <= 0.0 {
        return (0.0, 0.0);
    }
    let content = row_offset(total, section);
    let visible = (content - max_scroll).clamp(0.0, content);
    let thumb_h = (visible / content * track_h).max(24.0).min(track_h);
    let frac = if max_scroll > 0.0 {
        (scroll_px / max_scroll).clamp(0.0, 1.0)
    } else {
        0.0
    };
    (track_top + frac * (track_h - thumb_h), thumb_h)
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

impl Dispatch<wayland_client::protocol::wl_callback::WlCallback, ()> for App {
    fn event(
        state: &mut Self,
        proxy: &wayland_client::protocol::wl_callback::WlCallback,
        event: wayland_client::protocol::wl_callback::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        if let wayland_client::protocol::wl_callback::Event::Done { .. } = event {
            let animating = state.close_anim.is_some()
                || state.scrolling()
                || state.mode_animating()
                || state.sel_grow_animating()
                || state.panel_animating()
                || state.reveal_animating()
                || state.ui_intro_animating()
                || state.geometry_animating()
                || state.scope_icon_animating();
            if let Some(ui) = state.ui.as_mut()
                && ui.frame_callback.as_ref() == Some(proxy)
            {
                crate::perf::frame_interval(
                    crate::perf::Stage::CallbackInterval,
                    &mut ui.last_anim_callback,
                    Instant::now(),
                    animating,
                );
                ui.frame_callback = None;
                ui.frame_gate.release();
            }
        }
    }
}

impl LayerShellHandler for App {
    fn closed(
        &mut self,
        _connection: &Connection,
        _queue_handle: &QueueHandle<Self>,
        layer: &LayerSurface,
    ) {
        // An event from a previously destroyed layer must not close its successor.
        if !self
            .ui
            .as_ref()
            .is_some_and(|ui| ui.layer_surface.wl_surface() == layer.wl_surface())
        {
            return;
        }
        self.hide_now();
    }

    fn configure(
        &mut self,
        connection: &Connection,
        _queue_handle: &QueueHandle<Self>,
        layer: &LayerSurface,
        _configure: LayerSurfaceConfigure,
        _serial: u32,
    ) {
        // Configure is asynchronous; never attach to an old surface's event.
        if !self
            .ui
            .as_ref()
            .is_some_and(|ui| ui.layer_surface.wl_surface() == layer.wl_surface())
        {
            return;
        }
        let _configure = crate::perf::span(crate::perf::Stage::Configure);
        // Diagnostic (2.2.1): log the ordering of the first configure vs the
        // first preferred_scale, so we know whether the scale is known by the
        // time the renderer is created — without relying on it as an invariant.
        if !self.first_configure_seen {
            self.first_configure_seen = true;
            eprintln!(
                "[2.2.1] first configure; preferred_scale so far = {:?}",
                self.preferred_scale
            );
        }
        self.ensure_renderer(connection);
        // Fold in the intro stretch so the destination matches the committed
        // surface size (buffer stays design-size → uniform scale).
        let (dw, dh) = self.intro_offset();
        if let Some(ui) = self.ui.as_mut() {
            let (w, h) = (ui.surface_width, ui.surface_height); // design
            if let Some(renderer) = ui.renderer.as_mut() {
                renderer.resize(w as u32, h as u32);
                if ui.canvas_height.is_some() {
                    renderer.set_visual_height(self.panel_h);
                }
            }
            // Viewport maps the design-space buffer down to the on-screen size.
            ui.destination = if let Some(capacity) = ui.canvas_height {
                (
                    (on_screen(w) + 2 * ui.padding).max(1),
                    (on_screen(capacity) + 2 * ui.padding).max(1),
                )
            } else {
                (
                    (on_screen(w) + dw + 2 * ui.padding).max(1),
                    (on_screen(h) + dh + 2 * ui.padding).max(1),
                )
            };
            ui.viewport
                .set_destination(ui.destination.0, ui.destination.1);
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
            // Cursor-shape device for this pointer (if the protocol exists).
            self.cursor_shape_device = self
                .cursor_shape_manager
                .as_ref()
                .map(|mgr| mgr.get_pointer(&pointer, queue_handle, ()));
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
        if capability == Capability::Pointer
            && let Some(pointer) = self.pointer.take()
        {
            pointer.release();
        }
        if capability == Capability::Keyboard
            && let Some(keyboard) = self.keyboard.take()
        {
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

            if self.tab_input_locked {
                // Preserve protocol bookkeeping but discard interaction events.
                match &event.kind {
                    PointerEventKind::Enter { serial } => {
                        self.pointer_serial = *serial;
                        self.cursor_is_pointer = false;
                    }
                    PointerEventKind::Leave { .. } => {
                        self.cursor_is_pointer = false;
                        self.scrollbar_drag = None;
                    }
                    _ => {}
                }
                continue;
            }
            match &event.kind {
                PointerEventKind::Axis { vertical, .. } => {
                    if self.scrollbar_drag.is_some() {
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
                    self.pointer_serial = *serial;
                    let (dx, dy) = self.panel_position(event.position.0, event.position.1);
                    self.cursor_is_pointer = !self.point_is_clickable(dx, dy);
                    self.update_cursor(dx, dy);
                }
                // Left click: coords are on-screen logical → design space ×UI_SCALE.
                PointerEventKind::Press { button, serial, .. } if *button == 0x110 => {
                    self.pointer_serial = *serial;
                    let (dx, dy) = self.panel_position(event.position.0, event.position.1);
                    if self.begin_scrollbar_drag(dx, dy) {
                        scroll_delta = 0;
                        self.update_cursor(dx, dy);
                        continue;
                    }
                    self.handle_click(dx, dy);
                    return;
                }
                PointerEventKind::Release { button, .. } if *button == 0x110 => {
                    if self.scrollbar_drag.take().is_some() {
                        self.report_scroll("drag-release");
                        let (dx, dy) = self.panel_position(event.position.0, event.position.1);
                        self.update_cursor(dx, dy);
                        self.update_hovered_row(Some((dx, dy)));
                    }
                }
                // Track the pointer for the copy-button hover + cursor + row hover.
                PointerEventKind::Motion { .. } => {
                    let (dx, dy) = self.panel_position(event.position.0, event.position.1);
                    if self.scrollbar_drag.is_some() {
                        self.drag_scrollbar(dy);
                        self.update_scrollbar_hover(Some((dx, dy)));
                        continue;
                    }
                    self.update_copy_hover(Some((dx, dy)));
                    self.update_cursor(dx, dy);
                    self.update_hovered_row(Some((dx, dy)));
                }
                PointerEventKind::Leave { .. } => {
                    self.scrollbar_drag = None;
                    self.update_scrollbar_hover(None);
                    self.update_mode_hover(None);
                    self.update_copy_hover(None);
                    self.cursor_is_pointer = false;
                    self.update_hovered_row(None);
                }
                _ => {}
            }
        }

        if scroll_delta != 0
            && !self.mode_merging
            && self.scrollbar_drag.is_none()
            && self.max_scroll_px() > 0.0
        {
            // Nudge the target; tick_scroll eases scroll_px toward it.
            let max = self.max_scroll_px();
            self.scroll_target = (self.scroll_target + scroll_delta as f32 * ROW_H).clamp(0.0, max);
            self.scroll_end_pinned = max > 0.0 && self.scroll_target >= max;
            if self.scroll_end_pinned {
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
        if self.tab_input_locked || self.close_anim.is_some() {
            return;
        }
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
        // A held Tab must not start another transition when the lock clears.
        if matches!(event.keysym, Keysym::Tab | Keysym::ISO_Left_Tab) {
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

// The background-effect capability is advertised on bind and may change.
impl Dispatch<ExtBackgroundEffectManagerV1, ()> for App {
    fn event(
        state: &mut Self,
        _: &ExtBackgroundEffectManagerV1,
        event: ext_background_effect_manager_v1::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        if let ext_background_effect_manager_v1::Event::Capabilities { flags } = event {
            state.blur_supported = matches!(flags, WEnum::Value(value) if value.contains(ext_background_effect_manager_v1::Capability::Blur));
        }
    }
}
impl Dispatch<ExtBackgroundEffectSurfaceV1, ()> for App {
    fn event(
        _: &mut Self,
        _: &ExtBackgroundEffectSurfaceV1,
        _: <ExtBackgroundEffectSurfaceV1 as Proxy>::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
    }
}
impl Dispatch<wl_region::WlRegion, ()> for App {
    fn event(
        _: &mut Self,
        _: &wl_region::WlRegion,
        _: wl_region::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
    }
}

// The fractional-scale manager carries no events.
impl Dispatch<WpFractionalScaleManagerV1, ()> for App {
    fn event(
        _state: &mut Self,
        _proxy: &WpFractionalScaleManagerV1,
        _event: <WpFractionalScaleManagerV1 as Proxy>::Event,
        _data: &(),
        _connection: &Connection,
        _queue_handle: &QueueHandle<Self>,
    ) {
    }
}

impl Dispatch<WpFractionalScaleV1, ()> for App {
    fn event(
        state: &mut Self,
        proxy: &WpFractionalScaleV1,
        event: <WpFractionalScaleV1 as Proxy>::Event,
        _data: &(),
        _connection: &Connection,
        _queue_handle: &QueueHandle<Self>,
    ) {
        if let wp_fractional_scale_v1::Event::PreferredScale { scale } = event {
            if scale == 0
                || !state
                    .ui
                    .as_ref()
                    .and_then(|u| u.fractional_scale.as_ref())
                    .is_some_and(|active| active == proxy)
            {
                return;
            }
            let render_scale = render_scale_from_preferred(scale);
            state.preferred_scale = Some(render_scale);
            state.dirty = true;
            // Diagnostic (2.2.1): raw numerator, computed f32, and whether this
            // arrived before or after the first configure of the current show.
            eprintln!(
                "[2.2.1] preferred_scale raw={scale} -> render_scale={render_scale:.4} \
                 (before_first_configure={})",
                !state.first_configure_seen
            );
        }
    }
}

// Cursor-shape protocol objects carry no events.
impl Dispatch<WpCursorShapeManagerV1, ()> for App {
    fn event(
        _state: &mut Self,
        _proxy: &WpCursorShapeManagerV1,
        _event: <WpCursorShapeManagerV1 as Proxy>::Event,
        _data: &(),
        _connection: &Connection,
        _queue_handle: &QueueHandle<Self>,
    ) {
    }
}

impl Dispatch<WpCursorShapeDeviceV1, ()> for App {
    fn event(
        _state: &mut Self,
        _proxy: &WpCursorShapeDeviceV1,
        _event: <WpCursorShapeDeviceV1 as Proxy>::Event,
        _data: &(),
        _connection: &Connection,
        _queue_handle: &QueueHandle<Self>,
    ) {
    }
}

impl App {
    /// Adopt the compositor-reported logical size of `output`. It comes from
    /// xdg-output, so it's already in layer-shell logical coordinates (fractional
    /// -scale aware, unlike a wl_output mode / integer scale). With a single
    /// output this is the screen the panel is anchored against.
    fn learn_output_size(&mut self, output: &wl_output::WlOutput) {
        if let Some((w, h)) = self.output_state.info(output).and_then(|i| i.logical_size)
            && w > 0
            && h > 0
            && (w, h) != (self.output_width, self.output_height)
        {
            self.output_width = w;
            self.output_height = h;
            eprintln!("[2.1] output logical size = {w}x{h}");
        }
    }
}

impl OutputHandler for App {
    fn output_state(&mut self) -> &mut OutputState {
        &mut self.output_state
    }

    fn new_output(
        &mut self,
        _conn: &Connection,
        _qh: &QueueHandle<Self>,
        output: wl_output::WlOutput,
    ) {
        self.learn_output_size(&output);
    }

    fn update_output(
        &mut self,
        _conn: &Connection,
        _qh: &QueueHandle<Self>,
        output: wl_output::WlOutput,
    ) {
        self.learn_output_size(&output);
    }

    fn output_destroyed(
        &mut self,
        _conn: &Connection,
        _qh: &QueueHandle<Self>,
        _output: wl_output::WlOutput,
    ) {
    }
}

impl ProvidesRegistryState for App {
    fn registry(&mut self) -> &mut RegistryState {
        &mut self.registry_state
    }

    registry_handlers![SeatState, OutputState];
}

delegate_registry!(App);
delegate_seat!(App);
delegate_pointer!(App);
delegate_keyboard!(App);
delegate_layer!(App);
delegate_output!(App);
