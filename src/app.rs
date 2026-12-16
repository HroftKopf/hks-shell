//! Launcher coordinator. Wayland objects and shared services live for the daemon lifetime.

mod activation;
mod frames;
mod input;
mod launcher;
mod modes;
mod panel;
mod render;
mod runtime;
mod scroll;
mod state;
mod wayland;
mod window;

use crate::config::Config;
use crate::renderer::{BAR_H, IconCache, Renderer};
use crate::search::Search;
use smithay_client_toolkit::output::OutputState;
use smithay_client_toolkit::registry::RegistryState;
use smithay_client_toolkit::seat::SeatState;
use smithay_client_toolkit::shell::wlr_layer::{LayerShell, LayerSurface};
use std::cell::RefCell;
use std::rc::Rc;
use std::time::{Instant, SystemTime};
use wayland_client::QueueHandle;
use wayland_client::protocol::wl_compositor;
use wayland_protocols::ext::background_effect::v1::client::ext_background_effect_manager_v1::ExtBackgroundEffectManagerV1;
use wayland_protocols::ext::background_effect::v1::client::ext_background_effect_surface_v1::ExtBackgroundEffectSurfaceV1;
use wayland_protocols::wp::cursor_shape::v1::client::wp_cursor_shape_manager_v1::WpCursorShapeManagerV1;
use wayland_protocols::wp::fractional_scale::v1::client::wp_fractional_scale_manager_v1::WpFractionalScaleManagerV1;
use wayland_protocols::wp::fractional_scale::v1::client::wp_fractional_scale_v1::WpFractionalScaleV1;
use wayland_protocols::wp::viewporter::client::wp_viewport::WpViewport;
use wayland_protocols::wp::viewporter::client::wp_viewporter::WpViewporter;

use runtime::{
    InputState, ListFeedback, LiveConfig, ModeMotion, PanelMotion, ScrollState, WaylandState,
    WindowMotion,
};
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

// Last resort when neither layer configure nor xdg-output provides a height.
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
    /// Lifetime is tied to this surface, never to the last advertised monitor.
    output: Option<wayland_client::protocol::wl_output::WlOutput>,
    measure_height: bool,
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
    /// Persistent icon cache: survives open/close so icons are resolved+decoded
    /// once (per daemon), not on the first query of every open. Pre-warmed.
    icon_cache: Rc<RefCell<IconCache>>,
    launcher: LauncherState,
    activation: activation::Activation,
    search: Search,
    /// Last on-screen size committed to the surface, to skip redundant resizes
    /// (the stretch spans only ~15 integer widths, so most frames are no-ops).
    last_commit_wh: (i32, i32),
    /// Coalesced-redraw flag: animation ticks set this instead of presenting
    /// directly, so a loop iteration with several active animations still does a
    /// single vsync-paced present (overlapping presents otherwise divide the
    /// effective framerate and look janky).
    dirty: bool,
    /// Present only while the launcher is shown; `None` when hidden.
    ui: Option<Ui>,
    window_phase: WindowPhase,
    // Detached renderer: no live WGPU surface or raw wl_surface handle.
    parked_renderer: Option<Renderer>,
    /// In-memory clipboard history (most recent first), updated on Wayland
    /// selection changes. Never persisted to disk.
    clipboard_history: Vec<crate::clipboard::Clip>,
    wayland: WaylandState,
    config: LiveConfig,
    input: InputState,
    feedback: ListFeedback,
    scroll: ScrollState,
    panel: PanelMotion,
    transition: WindowMotion,
    modes: ModeMotion,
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
            .unwrap_or_else(|e| crate::diagnostics::wayland_failure("wl_compositor", e));
        let layer_shell = LayerShell::bind(globals, queue_handle)
            .unwrap_or_else(|e| crate::diagnostics::wayland_failure("zwlr_layer_shell_v1", e));
        let viewporter: WpViewporter = globals
            .bind(queue_handle, 1..=1, ())
            .unwrap_or_else(|e| crate::diagnostics::wayland_failure("wp_viewporter", e));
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
            icon_cache,
            launcher: LauncherState::default(),
            activation: Default::default(),
            search,
            last_commit_wh: (-1, -1),
            dirty: false,
            ui: None,
            window_phase: WindowPhase::Hidden,
            parked_renderer: None,
            clipboard_history: Vec::new(),
            wayland: WaylandState {
                registry_state,
                seat_state,
                output_state,
                output_height: DEFAULT_OUTPUT_HEIGHT,
                compositor,
                layer_shell,
                viewporter,
                fractional_scale_manager,
                background_manager,
                blur_supported: false,
                preferred_scale: None,
                first_configure_seen: false,
            },
            config: LiveConfig {
                glass_params: config.glass_params(),
                surface_width: config.launcher_width(),
                vertical_anchor: config.vertical_anchor(),
                path: config_path.clone(),
                stamp: config_path.as_deref().and_then(config_stamp),
            },
            input: InputState::new(cursor_shape_manager),
            feedback: ListFeedback::default(),
            scroll: ScrollState::default(),
            panel: PanelMotion::default(),
            transition: WindowMotion::default(),
            modes: ModeMotion::default(),
        }
    }

    pub fn has_ui(&self) -> bool {
        self.ui.is_some()
    }

    /// Dismissing the UI leaves an in-flight launch alive. Its reply pipe
    /// would be lost on exec, along with any successful launch to record.
    pub(crate) fn ready_for_update(&self) -> bool {
        !self.has_ui() && !self.activation.pending()
    }

    /// Reload on atomic replacement and on normal edits. Also refresh
    /// unconditionally on each opening, before reattaching a parked GPU.
    pub fn reload_config_if_changed(&mut self) {
        let stamp = self.config.path.as_deref().and_then(config_stamp);
        if stamp != self.config.stamp {
            self.reload_config_now();
        }
    }

    fn reload_config_now(&mut self) -> Config {
        self.config.stamp = self.config.path.as_deref().and_then(config_stamp);
        let config = Config::load();
        self.config.glass_params = config.glass_params();
        self.config.surface_width = config.launcher_width();
        let last_anchor = self.config.vertical_anchor;
        self.config.vertical_anchor = config.vertical_anchor();
        if self.config.vertical_anchor != last_anchor {
            self.reposition();
        }
        if std::env::var_os("HKS_APPEARANCE_DEBUG").is_some() {
            eprintln!(
                "[appearance] config={:?} theme={} glass_level={:?} alpha={:.3} tint={:?} reduce_transparency={}",
                self.config.path,
                config.theme.key(),
                config.glass.liquid_glass_level,
                self.config.glass_params.base_alpha,
                self.config.glass_params.tint_rgb,
                config.glass.reduce_transparency
            );
        }

        let glass_params = self.config.glass_params;
        if let Some(ui) = self.ui.as_mut()
            && let Some(renderer) = ui.renderer.as_mut()
        {
            renderer.set_glass_params(glass_params);
            self.dirty = true;
        }
        config
    }
}
