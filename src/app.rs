//! Launcher coordinator. Wayland objects and shared services live for the daemon lifetime.

mod frames;
mod input;
mod launcher;
mod modes;
mod panel;
mod render;
mod scroll;
mod state;
mod wayland;
mod window;

use crate::config::Config;
use crate::renderer::{BAR_H, GlassParams, IconCache, Renderer};
use crate::search::Search;
use smithay_client_toolkit::output::OutputState;
use smithay_client_toolkit::registry::RegistryState;
use smithay_client_toolkit::seat::SeatState;
use smithay_client_toolkit::seat::keyboard::Keysym;
use smithay_client_toolkit::shell::wlr_layer::{LayerShell, LayerSurface};
use std::cell::RefCell;
use std::path::PathBuf;
use std::rc::Rc;
use std::time::{Duration, Instant, SystemTime};
use wayland_client::QueueHandle;
use wayland_client::protocol::{wl_compositor, wl_keyboard, wl_pointer};
use wayland_protocols::ext::background_effect::v1::client::ext_background_effect_manager_v1::ExtBackgroundEffectManagerV1;
use wayland_protocols::ext::background_effect::v1::client::ext_background_effect_surface_v1::ExtBackgroundEffectSurfaceV1;
use wayland_protocols::wp::cursor_shape::v1::client::wp_cursor_shape_device_v1::{
    Shape, WpCursorShapeDeviceV1,
};
use wayland_protocols::wp::cursor_shape::v1::client::wp_cursor_shape_manager_v1::WpCursorShapeManagerV1;
use wayland_protocols::wp::fractional_scale::v1::client::wp_fractional_scale_manager_v1::WpFractionalScaleManagerV1;
use wayland_protocols::wp::fractional_scale::v1::client::wp_fractional_scale_v1::WpFractionalScaleV1;
use wayland_protocols::wp::viewporter::client::wp_viewport::WpViewport;
use wayland_protocols::wp::viewporter::client::wp_viewporter::WpViewporter;

use state::LauncherState;
use window::WindowPhase;

/// Maximum number of visible result rows.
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

pub struct App {
    pub(crate) presentation_trace: Option<crate::perf::presentation::Trace>,
    registry_state: RegistryState,
    seat_state: SeatState,
    output_state: OutputState,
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
    pointer_shape: Option<Shape>,

    launcher: LauncherState,
    /// Reference time for the caret blink phase (reset on keystroke).
    caret_clock: Instant,
    /// Last caret alpha pushed to the renderer (skip redundant re-renders so the
    /// panel isn't redrawn every tick while the caret is solid).
    last_caret_alpha: f32,

    search: Search,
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
    held_key: Option<(Keysym, u32)>,
    keyboard_ctrl: bool,
    keyboard_shift: bool,
    repeat_timing: Option<(Duration, Duration)>,
    pending_paste: Option<std::sync::mpsc::Receiver<Option<String>>>,
    paste_cancelled: bool,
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
    pub fn new(
        globals: &wayland_client::globals::GlobalList,
        queue_handle: &QueueHandle<Self>,
    ) -> Self {
        let registry_state = RegistryState::new(globals);
        let seat_state = SeatState::new(globals, queue_handle);
        let output_state = OutputState::new(globals, queue_handle);

        let compositor: wl_compositor::WlCompositor = globals
            .bind(queue_handle, 1..=6, ())
            .expect("compositor not available");
        let layer_shell =
            LayerShell::bind(globals, queue_handle).expect("layer shell not available");
        let viewporter: WpViewporter = globals
            .bind(queue_handle, 1..=1, ())
            .expect("wp_viewporter not available");
        // Optional: lets us switch the pointer to a "hand" over clickable elements.
        // Absent on compositors without the cursor-shape protocol (cursor unchanged).
        let cursor_shape_manager: Option<WpCursorShapeManagerV1> =
            globals.bind(queue_handle, 1..=1, ()).ok();
        // Optional: reports the output's fractional scale so we can render crisply at
        // any scale. Absent on compositors without the protocol (we fall back to 1.0).
        let fractional_scale_manager: Option<WpFractionalScaleManagerV1> =
            globals.bind(queue_handle, 1..=1, ()).ok();

        let background_manager: Option<ExtBackgroundEffectManagerV1> =
            globals.bind(queue_handle, 1..=1, ()).ok();

        let search = Search::new();
        let config = Config::load();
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
            pointer_shape: None,
            launcher: LauncherState::default(),
            caret_clock: Instant::now(),
            last_caret_alpha: -1.0,
            search,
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
            panel_anim: Instant::now(),
            panel_spring: 0.0,
            revealing: false,
            reveal_anim: Instant::now(),
            reveal_armed: false,
            ui: None,
            window_phase: WindowPhase::Hidden,
            parked_renderer: None,
            held_key: None,
            keyboard_ctrl: false,
            keyboard_shift: false,
            repeat_timing: Some((Duration::from_millis(250), Duration::from_millis(28))),
            pending_paste: None,
            paste_cancelled: false,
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
}
