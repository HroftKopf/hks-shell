//! GPU rendering of the glass surface (wgpu).
//!
//! The client draws only the surface silhouette mask (shape + tint + rim) as
//! premultiplied alpha; the actual blur/refraction is applied by the niri-glass
//! compositor via the layer-rule. This module is shared by every hks-shell
//! surface (launcher, bar, popups) so the glass code lives in exactly one place.

use std::ffi::c_void;
use std::ptr::NonNull;

use raw_window_handle::{
    RawDisplayHandle, RawWindowHandle, WaylandDisplayHandle, WaylandWindowHandle,
};

use glyphon::{
    Attrs, Buffer, Cache as GlyphonCache, Color as TextColor, CustomGlyph, Family, FontSystem,
    Metrics, Resolution, Shaping, SwashCache, TextAtlas, TextBounds, TextRenderer, Viewport,
};

mod icons;
pub(crate) mod theme;
use theme::Palette;
mod composition;
#[cfg(not(feature = "launcher-only"))]
pub(crate) mod groups;
#[cfg(not(feature = "launcher-only"))]
pub(crate) mod hierarchy;
mod layers;
#[cfg(not(feature = "launcher-only"))]
pub(crate) mod layout;
pub(crate) mod mode_selector;
#[cfg(not(feature = "launcher-only"))]
pub(crate) mod panels;
mod resources;
pub(crate) mod scale;
mod scene;
#[cfg(not(feature = "launcher-only"))]
mod scene_text;
use resources::CurveCache;
mod gpu_profile;
mod mode_symbols;
use composition::{
    GlyphBatch, GlyphCommand, LAUNCHER_PASSES, PassKind, RasterPlacement, begin_color_pass,
};
use layers::{GlassLayer, IconLayer, ShapeLayer, TextLayer};
use scale::{LogicalPx, RenderContext};
use scene::{CalculatorPaint, Presentation, ResultsPaint, Scene, SearchPaint, SelectionPaint};
use std::cell::RefCell;
use std::rc::Rc;

pub use icons::IconCache;

pub(crate) fn gpu_instance() -> wgpu::Instance {
    let mut desc = wgpu::InstanceDescriptor::new_without_display_handle_from_env();
    if std::env::var_os("WGPU_BACKEND").is_none() {
        desc.backends = wgpu::Backends::VULKAN;
    }
    wgpu::Instance::new(desc)
}
pub(crate) fn memory_hints() -> wgpu::MemoryHints {
    if std::env::var_os("HKS_LOW_MEMORY").is_some_and(|v| v == "0") {
        wgpu::MemoryHints::default()
    } else {
        wgpu::MemoryHints::MemoryUsage
    }
}

// Search-row text layout (logical px). Row is BAR_H=54 tall (native, no downscale).
const TEXT_TOP: f32 = 16.6;
const FONT_SIZE: f32 = 20.0; // input font
const LINE_HEIGHT: f32 = 24.0;
// Mode chip (shows the current scope, before the input).
const CHIP_LEFT: f32 = 48.0; // after the magnifier (height 29 hardcoded in shader)
const CHIP_GAP: f32 = 11.0; // gap chip -> input
const CHIP_FONT: f32 = 12.0;
const CHIP_TOP: f32 = 17.5; // baseline nudge to center in the row
const HINT_FONT: f32 = 12.0; // right-aligned row hint
// Detached mode buttons: All is the implicit default, not a button.
const MODE_ICON: f32 = 27.6; // +15%; SVG strokes compensated to preserve logical thickness
const MODE_ICONS: [&str; 3] = [
    "filetype:mode-apps",
    "filetype:mode-files",
    icons::COPY_ICON,
];

/// Logical px -> physical (buffer) px at the given output scale. The buffer is
/// rendered at `scale`× the logical size (physical resolution) and a wp_viewport
/// maps it back to the logical size, so the fractional-scale output shows a crisp
/// 1:1 image. The scale is the compositor's preferred output scale (see
/// `Renderer::render_scale`), no longer a compile-time constant.
fn physical(logical: u32, scale: f32) -> u32 {
    ((logical as f32) * scale).round().max(1.0) as u32
}

/// Search-bar height, and per-result row height. `pub` so the app sizes the
/// panel to fit the result count using the same layout numbers.
pub const BAR_H: f32 = crate::geometry::COMPACT_HEIGHT; // search-row height
pub const ROW_H: f32 = 53.0; // result-row height
pub(crate) const SECTION_GAP: f32 = 8.0;
pub(crate) fn row_gap_before(index: usize, separator: Option<usize>) -> f32 {
    if separator.is_some_and(|s| index >= s) {
        SECTION_GAP
    } else {
        0.0
    }
}
pub(crate) fn row_offset(index: usize, separator: Option<usize>) -> f32 {
    index as f32 * ROW_H + row_gap_before(index, separator)
}
pub(crate) fn row_at(offset: f32, separator: Option<usize>) -> Option<usize> {
    if offset < 0.0 {
        return None;
    }
    let mut y = offset;
    if let Some(s) = separator {
        let start = s as f32 * ROW_H;
        if y >= start && y < start + SECTION_GAP {
            return None;
        }
        if y >= start + SECTION_GAP {
            y -= SECTION_GAP;
        }
    }
    Some((y / ROW_H).floor() as usize)
}
const RESULT_FONT: f32 = 14.0; // app name
const COMPACT_FONT: f32 = 12.0; // clipboard rows (entries can be long)
const SUB_FONT: f32 = 11.5;
const ANSWER_FONT: f32 = 22.0; // big calculator result
const CALC_EXPR_FONT: f32 = 11.5; // small "expr =" line above the answer
const CALC_LEFT: f32 = 34.0; // calc field text left pad (no row icon)
const RESULT_LEFT: f32 = 69.6; // name start (tile-left + tile + gap), +3px right
pub const RESULTS_TOP: f32 = BAR_H + 7.0; // results top padding
// Visual endpoint is independent of the last row's content clearance.
pub const SCROLLBAR_BOTTOM_PAD: f32 = 21.0;
pub(crate) fn scrollbar_track_bottom(height: f32) -> f32 {
    (height - SCROLLBAR_BOTTOM_PAD).max(0.0)
}
// cosmic-text centers the line within ROW_H; small nudge for font-metric bias.
const NAME_DY: f32 = 13.0;
const ICON_LEFT: f32 = 20.0; // icon tile left
const ICON_SIZE: f32 = 34.0; // app icon tile
const ICON_INNER: f32 = 27.0; // app icon inside the tile

// Two vec4<u32> words in WGSL: 256 row flags, beyond the current 150-row
// catalogue cap. Aligned to 16 bytes for the uniform address space.
type OwnIconTiles = [[u32; 4]; 2];
fn pack_own_icon_tiles(flags: &[bool]) -> OwnIconTiles {
    let mut mask = [[0u32; 4]; 2];
    for (row, &own) in flags.iter().take(256).enumerate() {
        if own {
            mask[row / 128][(row / 32) % 4] |= 1u32 << (row % 32);
        }
    }
    mask
}
fn own_icon_tile(mask: &OwnIconTiles, row: usize) -> bool {
    row < 256 && (mask[row / 128][(row / 32) % 4] & (1u32 << (row % 32))) != 0
}
#[cfg(test)]
#[test]
fn own_icon_tile_flags_follow_rows() {
    let mut flags = vec![false; 257];
    for row in [0, 31, 32, 127, 128, 255, 256] {
        flags[row] = true;
    }
    let mask = pack_own_icon_tiles(&flags);
    for row in [0, 31, 32, 127, 128, 255] {
        assert!(own_icon_tile(&mask, row));
    }
    for row in [1, 30, 33, 126, 129, 254, 256] {
        assert!(!own_icon_tile(&mask, row));
    }
    assert_eq!(pack_own_icon_tiles(&[]), [[0; 4]; 2]);
}

// Result content fades together with the growing panel; clipping reveals
// each row as the body reaches it. Kept in sync with glass.wgsl.
pub(crate) const REVEAL_FADE: f32 = 0.19;
pub const REVEAL_IDLE: f32 = 1.0e6;

/// Per-row reveal opacity at reveal time `t` (seconds since the list appeared),
/// matching the shader's `reveal_a`. `t == REVEAL_IDLE` => fully opaque.
fn reveal_alpha(t: f32, _row: usize) -> f32 {
    crate::animation::list_reveal(t / REVEAL_FADE)
}

/// Tunable glass appearance — the former `GlassStyle`, now feeding a GPU uniform.
#[derive(Clone, Copy)]
pub struct GlassParams {
    pub palette: Palette,
    pub radius: f32,
    pub edge_feather: f32,
    pub material_fade_width: f32,
    pub edge_alpha_scale: f32,
    pub base_alpha: f32,
    pub border_width: f32,
    pub highlight_strength: f32,
    pub tint_rgb: [f32; 3],
    /// Corner smoothing per element (0 = plain circular arc, ~0.6–0.8 = soft
    /// oval continuous corners). Size-independent, so the same values hold at
    /// any width/height/scale. `_panel` is the outer launcher silhouette;
    /// `_row` the selected-result plate; `_card` the calculator plate; `_small`
    /// the chips, mode segments, icon tiles, caret and scrollbar.
    pub corner_smoothing_panel: f32,
    pub corner_transition: f32,
    pub outline_width: f32,
    pub outline_opacity: f32,
    pub outline_rgb: [f32; 3],
    pub shadow_opacity: f32,
    pub shadow_softness: f32,
    pub shadow_offset_y: f32,
    pub corner_smoothing_row: f32,
    pub corner_smoothing_card: f32,
    pub corner_smoothing_small: f32,
}

impl Default for GlassParams {
    fn default() -> Self {
        // Glass Launcher spec material.
        Self {
            palette: Palette::LIGHT,
            radius: crate::config::CORNER_RADIUS,
            edge_feather: 2.5,
            material_fade_width: 16.0,
            edge_alpha_scale: 1.0,
            base_alpha: 0.18,
            border_width: 1.0,
            highlight_strength: 0.14, // subtle top inner highlight (spec)
            tint_rgb: [0.0196, 0.0196, 0.0196], // rgb(5,5,5), near-black neutral
            // Continuous (squircle) corners: moderate on the panel so it stays
            // rectangular, softer/oval on the selected row and calculator card.
            corner_smoothing_panel: 0.6,
            corner_transition: crate::config::CORNER_TRANSITION,
            outline_width: 0.9,
            outline_opacity: 0.35,
            outline_rgb: [1.0; 3],
            shadow_opacity: 0.16,
            shadow_softness: 14.0,
            shadow_offset_y: 4.0,
            corner_smoothing_row: 0.7,
            corner_smoothing_card: 0.8,
            corner_smoothing_small: 0.4,
        }
    }
}

#[repr(C)]
#[derive(Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
struct Uniforms {
    resolution: [f32; 2],
    radius: f32,
    edge_feather: f32,
    material_fade_width: f32,
    edge_alpha_scale: f32,
    base_alpha: f32,
    border_width: f32,
    highlight_strength: f32,
    // Selected-row highlight band (sel_height <= 0 => no selection).
    sel_top: f32,
    sel_height: f32,
    row_count: f32,
    tint: [f32; 3],
    caret_x: f32,
    scrollbar_top: f32,
    scrollbar_height: f32,
    caret_alpha: f32,
    scroll_offset: f32,
    /// x = active mode index; yzw padding.
    mode_sel: [f32; 4],
    /// x = list stagger-reveal time (s since the list appeared; large = idle).
    anim: [f32; 4],
    /// x = browse-section separator line y (logical px; <= 0 => none); yzw pad.
    misc: [f32; 4],
    /// Per-element corner smoothing: x = panel, y = selected row, z = calculator
    /// card, w = small bits (chips/segments/tiles/caret/scrollbar).
    corners: [f32; 4],
    /// x = calculator card downward growth (logical px); y = hover-row top;
    /// z = logical→physical render scale (physical→logical conversion in WGSL);
    /// w padding.
    extra: [f32; 4],
    // half width, half height, radius, span ratio (zero = legacy path).
    panel: [f32; 4],
    outline: [f32; 4], // RGB and opacity
    effects: [f32; 4], // outline width, shadow opacity, softness, y offset
    margin: [f32; 4],  // physical margin in x/y, logical scrollbar bottom in z
    planes: [[f32; 4]; crate::geometry::PLANES],
    mode_profile: mode_selector::PackedProfile,
    mode_centers: [f32; 4],
    shape_rects: [[f32; 4]; 8],
    shape_planes: [[[f32; 4]; 32]; 8],
    palette: [[f32; 4]; 5],
    inline_hint: [f32; 4],
    merge: [f32; 4],
    interaction: [f32; 4], // x = scrollbar hover/drag, y = magnifier blend weight
    query_selection: [f32; 4], // x/y = clipped logical text selection edges
    own_icon_tiles: OwnIconTiles,
}

// Portable minimum uniform binding limit (16 KiB).
const _: () = assert!(std::mem::size_of::<Uniforms>() <= 16 * 1024);
struct PanelGeometry<'a> {
    curve: &'a crate::geometry::Curve,
    continuous: bool,
    pad_px: u32,
    destination: Option<(i32, i32)>,
    visual_height: Option<f32>,
}

impl Uniforms {
    fn new(
        params: &GlassParams,
        context: RenderContext,
        scene: Scene,
        geometry: PanelGeometry<'_>,
        inner_curves: &mut CurveCache,
    ) -> Self {
        let PanelGeometry {
            curve,
            continuous,
            pad_px,
            destination,
            visual_height,
        } = geometry;
        let SelectionPaint {
            sel_top,
            sel_height,
            row_count,
            sel_grow,
            hover_top,
        } = scene.selection;
        let SearchPaint {
            caret_x,
            caret_alpha,
            mode_pos,
            mode_stretch,
            chip_width,
        } = scene.search;
        let ResultsPaint {
            scrollbar_top,
            scrollbar_height,
            scroll_offset,
            reveal_t,
            separator_top,
            hide_bar_divider,
            sb_track_top,
        } = scene.results;
        let CalculatorPaint {
            copy_hover,
            calc_grow,
        } = scene.calculator;
        let [content_scale_x, content_scale_y] = scene.presentation.scale;
        let content_fade = scene.presentation.opacity;
        let layer = GlassLayer::resolve(
            params,
            context,
            curve,
            continuous,
            pad_px,
            destination,
            scene.presentation,
        );
        let [lw, lh] = layer.logical_size;
        let [sx, sy] = context.raster_scale();
        let h = visual_height.unwrap_or(lh);
        let row_w = (lw - 24.0).max(0.002);
        let small = params.corner_smoothing_small;
        // Indices are shared with the analytic shader. The actual flat
        // lengths, not launcher height, determine each control's ramps.
        let specs: [(f32, f32, f32, f32); 8] = [
            (1.8, 22.6, 0.9, small),
            (row_w, 48.0, 17.0, params.corner_smoothing_row),
            (
                row_w,
                (sel_height - 5.0).max(0.002),
                17.0,
                params.corner_smoothing_row,
            ),
            (
                row_w,
                54.0 + calc_grow.max(0.0),
                18.0,
                params.corner_smoothing_card,
            ),
            (34.0, 34.0, 12.0, small),
            (34.0, 34.0, 12.0, small),
            (
                3.0,
                (scrollbar_track_bottom(h) - sb_track_top).max(0.002),
                1.5,
                small,
            ),
            (5.0, scrollbar_height.max(0.002), 2.5, small),
        ];
        let mut shape_rects = [[0.0; 4]; 8];
        let mut shape_planes = [[[0.0; 4]; 32]; 8];
        for (i, (width, height, radius, strength)) in specs.into_iter().enumerate() {
            let radius = radius.min(width * 0.5).min(height * 0.5).max(0.001);
            // Exact circles and explicitly disabled smoothing use analytic
            // circular distance. Otherwise sample the common 128-plane
            // geometry at 32 points for these small controls.
            if strength <= 0.0
                || ((width * 0.5 - radius).abs() < 0.0001 && (height * 0.5 - radius).abs() < 0.0001)
            {
                shape_rects[i] = [width * 0.5, height * 0.5, radius, 0.0];
                continue;
            }
            let c = inner_curves.get_rect(strength, radius, width, height);
            let (hw, hh, e) = c.rect_panel(width, height);
            shape_rects[i] = [hw, hh, e, c.span];
            for (j, plane) in shape_planes[i].iter_mut().enumerate() {
                *plane = c.planes[j * 4 + 1];
            }
        }
        Self {
            resolution: [lw, lh],
            radius: params.radius,
            edge_feather: params.edge_feather,
            material_fade_width: params.material_fade_width,
            edge_alpha_scale: params.edge_alpha_scale,
            base_alpha: params.base_alpha,
            border_width: params.border_width,
            highlight_strength: params.highlight_strength,
            sel_top,
            sel_height,
            row_count,
            tint: params.tint_rgb,
            caret_x,
            scrollbar_top,
            scrollbar_height,
            caret_alpha,
            scroll_offset,
            mode_sel: [mode_pos, mode_stretch, chip_width, sel_grow],
            // Open-flourish channels: y = sub-pixel horizontal content scale,
            // z = sub-pixel vertical content scale, w = opacity fade (1 = solid).
            anim: [reveal_t, content_scale_x, content_scale_y, content_fade],
            misc: [separator_top, hide_bar_divider, sb_track_top, copy_hover],
            corners: ShapeLayer::resolve(params).corners,
            // extra.z carries the logical→physical render scale for the shader's
            // physical→logical conversion; extra.w stays reserved (0).
            extra: [calc_grow, hover_top, sx, sy],
            panel: layer.panel,
            outline: layer.outline,
            effects: layer.effects,
            margin: [
                layer.margin[0],
                layer.margin[1],
                scrollbar_track_bottom(h),
                if separator_top > 0.0 && hide_bar_divider < 0.5 {
                    SECTION_GAP
                } else {
                    0.0
                },
            ],
            planes: curve.planes,
            mode_profile: if h <= BAR_H + 0.01
                && mode_selector::compact_render_weight(mode_stretch) > 0.0
            {
                mode_selector::profile(curve, lw, mode_stretch)
            } else {
                [[0.0; 4]; mode_selector::PROFILE_VECS]
            },
            mode_centers: [
                mode_selector::center(lw, mode_stretch, 0),
                mode_selector::center(lw, mode_stretch, 1),
                mode_selector::center(lw, mode_stretch, 2),
                mode_selector::radius_x(lw, 1.0, 0),
            ],
            shape_rects,
            shape_planes,
            palette: params.palette.uniforms(),
            inline_hint: [0.0; 4],
            merge: [0.0; 4],
            interaction: [0.0, 1.0, 1.0, 0.0],
            query_selection: [0.0; 4],
            own_icon_tiles: [[0; 4]; 2],
        }
    }
}

/// Presentation errors are distinct from a normal skipped frame.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum RenderOutcome {
    Presented,
    Retry,
    SurfaceInvalid,
}

/// A successful reconfiguration can supply this same frame. Give it one
/// immediate attempt before yielding to the event loop. Occlusion, timeouts
/// and a second Outdated must yield, even if the driver keeps reporting them.
fn acquire_with_retry(
    mut acquire: impl FnMut() -> Option<wgpu::CurrentSurfaceTexture>,
    reconfigure: impl FnOnce() -> bool,
) -> Option<wgpu::CurrentSurfaceTexture> {
    use wgpu::CurrentSurfaceTexture::*;
    match acquire()? {
        Outdated => {
            if !reconfigure() {
                return None;
            }
            let frame = acquire()?;
            if matches!(frame, Success(_) | Suboptimal(_)) {
                crate::perf::surface_event("outdated_recovered");
            }
            Some(frame)
        }
        frame => Some(frame),
    }
}

#[test]
fn outdated_retries_once_only_after_successful_reconfigure() {
    use wgpu::CurrentSurfaceTexture::*;
    let mut attempts = [Outdated, Outdated].into_iter();
    let mut configured = false;
    let result = acquire_with_retry(
        || attempts.next(),
        || {
            configured = true;
            true
        },
    );
    assert!(configured && matches!(result, Some(Outdated)));
    assert_eq!(attempts.len(), 0);

    let mut attempts = [Outdated, Timeout].into_iter();
    assert!(acquire_with_retry(|| attempts.next(), || false).is_none());
    assert_eq!(attempts.len(), 1);
}

#[test]
fn non_outdated_acquisitions_do_not_reconfigure() {
    use wgpu::CurrentSurfaceTexture::*;
    for frame in [Timeout, Occluded, Validation, Lost] {
        let mut frames = [frame].into_iter();
        assert!(
            acquire_with_retry(|| frames.next(), || panic!("unexpected reconfigure")).is_some()
        );
    }
    assert!(acquire_with_retry(|| None, || panic!("invalid surface")).is_none());
}

/// Configuration shared by a fresh renderer and an existing GPU context
/// being attached to a new Wayland surface.
#[derive(Clone, Copy)]
pub(crate) struct SurfaceConfig {
    pub size: (u32, u32),
    pub scale: f32,
    pub params: GlassParams,
    pub continuous: bool,
    pub canvas_height: Option<u32>,
}

#[derive(Default)]
pub(crate) struct ResultRows<'a> {
    pub titles: &'a [String],
    pub subtitles: &'a [String],
    pub icons: &'a [Option<String>],
    pub own_icon_tiles: &'a [bool],
    pub compact: bool,
    pub emphasize: bool,
    pub selected: usize,
}

struct RowShapeKey {
    width: u32,
    compact: bool,
    emphasize: bool,
    titles: Vec<String>,
    subtitles: Vec<String>,
}

pub struct Renderer {
    surface: Option<wgpu::Surface<'static>>,
    instance: wgpu::Instance,
    adapter: wgpu::Adapter,
    device: wgpu::Device,
    queue: wgpu::Queue,
    config: wgpu::SurfaceConfiguration,
    pipeline: wgpu::RenderPipeline,
    mode_symbols: mode_symbols::ModeSymbols,
    root_effect: composition::RootEffect,
    result_effect: composition::RootEffect,
    gpu_profile: Option<gpu_profile::GpuProfile>,
    cleanup_pending: bool,
    transition_pose: [f32; 4],
    uniform_buffer: wgpu::Buffer,
    uniforms_dirty: std::cell::Cell<bool>,
    row_shape_key: Option<RowShapeKey>,
    hint_shape_key: Option<(u32, Vec<String>, Vec<String>)>,
    input_shape_key: Option<String>,
    chip_shape_key: Option<String>,
    ghost_shape_key: Option<String>,
    answer_shape_key: Option<(u32, Option<String>)>,
    expr_shape_key: Option<(u32, Option<String>)>,
    glyphs_dirty: bool,
    icon_names_key: Option<(bool, Vec<Option<String>>)>,
    bind_group: wgpu::BindGroup,
    params: GlassParams,
    curve: crate::geometry::Curve,
    curve_cache: CurveCache,
    inner_curves: RefCell<CurveCache>,
    continuous: bool,
    panel_px: (u32, u32),
    canvas_height: Option<u32>,
    visual_height: Option<f32>,
    context: RenderContext,
    pad_px: u32,
    destination: Option<(i32, i32)>,
    geometry_tween: Option<(std::time::Instant, [f32; 2], [f32; 2])>,
    /// Logical→physical scale this renderer draws at (buffer size, glyphon text
    /// scale, and the WGSL physical→logical conversion all share this one value).
    /// Seeded from the compositor's preferred output scale (fallback 1.0).
    render_scale: f32,
    sel_top: f32,
    sel_height: f32,
    row_count: f32,
    caret_base_x: f32,
    /// Caret x relative to the input's left edge (so it tracks chip-width anim).
    caret_offset: f32,
    /// Horizontal scroll of the input text (logical px shifted left) so a long
    /// query keeps its caret/tail visible instead of running under the mode
    /// buttons. 0 until the text overflows the input area.
    input_scroll: f32,
    query_selection: Option<std::ops::Range<usize>>,
    /// Left edge for result titles (physical px): smaller for the icon-less
    /// empty-state message so it isn't indented under a missing tile.
    results_left: f32,
    /// Selection-lift factor (0..~1.1): scales the selected row's icon/tile
    /// grow and its "↵ open" slide-in. Driven by the app's animation.
    sel_grow: f32,
    /// List stagger-reveal time (s since the list appeared; `REVEAL_IDLE` = off).
    /// Fades result rows in one after another (text alpha + icon bucket + tile).
    reveal_t: f32,
    /// Current animated presentation, distinct from design geometry.
    presentation: Presentation,
    /// Browse-section separator line y (logical px; `<= 0` => no line).
    separator_top: f32,
    /// When set, the search-row divider (under the bar) is hidden — used so the
    /// calculator field sits flush under the bar with its divider below it
    /// instead (the divider "moves down").
    hide_bar_divider: f32,
    /// Scrollbar track top (logical px). Drops below the calculator field so the
    /// scrollbar covers only the scrollable list, not the pinned calc field.
    sb_track_top: f32,
    /// Calculator copy-button hover (0 = idle, 1 = pointer over it): brightens
    /// the round copy button on the calc card.
    copy_hover: f32,
    /// Calculator card downward growth (logical px): how much taller the card is
    /// drawn to fit a tall/wrapped answer. 0 for a normal one-line answer's slack.
    calc_grow: f32,
    /// Mouse-hover highlight: top edge (logical px, scroll-adjusted) of the row
    /// the pointer is over, or `<= 0` for none. Drawn as a subtle plate.
    hover_top: f32,
    /// Number of wrapped lines in the current answer (1 = fits on one line).
    answer_lines: usize,
    /// Number of wrapped lines in the current "expr =" line (1 = one line). Extra
    /// lines push the answer down and grow the card.
    expr_lines: usize,
    /// Currently selected row index (for the reveal-fade of its "↵ open" hint).
    selected: usize,
    /// Number of result rows currently laid out (title lines), for the per-row
    /// reveal-faded TextAreas. Includes the single empty-state message row.
    n_rows: usize,
    /// Base icon id + row index for each entry in `icon_glyphs`, so the reveal
    /// can recompose faded glyph ids per frame without reshaping the rows.
    icon_bases: Vec<u16>,
    icon_rows: Vec<usize>,
    own_icon_tiles: OwnIconTiles,
    caret_alpha: f32,
    scrollbar_top: f32,
    scrollbar_height: f32,
    scrollbar_hover: bool,
    /// Results scrolled up by this many logical px (smooth mouse scroll).
    scroll_offset: f32,

    // Text rendering (glyphon).
    font_system: FontSystem,
    swash_cache: SwashCache,
    viewport: Viewport,
    text_atlas: TextAtlas,
    text_renderer: TextRenderer,
    result_renderer: TextRenderer,
    text_buffer: Buffer,
    /// Completion suffix, shaped at the same size and weight as the query.
    ghost_buffer: Buffer,
    /// Logical width of the current query text, so the ghost starts at its end.
    query_line_w: f32,
    results_buffer: Buffer,
    subs_buffer: Buffer,
    icon_anchor: Buffer,
    text_color: TextColor,
    /// Right-aligned scope label ("Apps"/"Files") shown in the search bar.
    /// Mode-selector icons (Apps/Files/Clipboard), positioned in set_mode_geometry.
    mode_glyphs: Vec<CustomGlyph>,
    /// Animated highlight position (fractional segment index) and horizontal
    /// stretch (px) for the liquid move between segments.
    mode_pos: f32,
    mode_stretch: f32,
    mode_merging: bool,
    mode_hover: Option<usize>,
    scope_icon_blend: mode_selector::ScopeIconBlend,
    /// Big calculator answer drawn over the first result row (empty = none).
    answer_buffer: Buffer,
    inline_hint_buffer: Buffer,
    inline_hint_key: Option<String>,
    inline_hint_calculator: bool,
    has_answer: bool,
    /// Small "expr =" line drawn above the big answer (empty = none).
    calc_expr_buffer: Buffer,
    has_calc_expr: bool,
    /// Mode chip (scope label before the input) + derived input position.
    chip_buffer: Buffer,
    chip_width: f32,
    chip_text_left: f32,
    input_left: f32,
    /// Right-aligned per-row hints ("apps" / "image" / …) for non-selected rows.
    hint_buffer: Buffer,
    /// Same layout as `hint_buffer` but only the selected row's "↵ open" — its
    /// own buffer so it can be brighter and nudged 1px right.
    sel_hint_buffer: Buffer,

    /// Cache from icon name to its glyph id. `None` records a *miss* so a
    /// failing freedesktop lookup (which scans every theme dir) runs once, not
    /// on every refresh — this is the difference between smooth and ~180ms/frame.
    /// Shared, persistent icon cache (lives in `App`, survives open/close).
    icon_cache: Rc<RefCell<IconCache>>,
    icon_glyphs: Vec<CustomGlyph>,
}

impl Renderer {
    /// Create a renderer bound to an existing Wayland surface.
    ///
    /// # Safety
    /// `display_ptr` / `surface_ptr` must be valid pointers to the live
    /// `wl_display` / `wl_surface` and outlive this renderer.
    fn create_surface(
        instance: &wgpu::Instance,
        display_ptr: *mut c_void,
        surface_ptr: *mut c_void,
    ) -> Result<wgpu::Surface<'static>, wgpu::CreateSurfaceError> {
        let raw_display = RawDisplayHandle::Wayland(WaylandDisplayHandle::new(
            NonNull::new(display_ptr).expect("null wl_display pointer"),
        ));
        let raw_window = RawWindowHandle::Wayland(WaylandWindowHandle::new(
            NonNull::new(surface_ptr).expect("null wl_surface pointer"),
        ));

        unsafe {
            instance.create_surface_unsafe(wgpu::SurfaceTargetUnsafe::RawHandle {
                raw_display_handle: Some(raw_display),
                raw_window_handle: raw_window,
            })
        }
    }

    pub fn new(
        display_ptr: *mut c_void,
        surface_ptr: *mut c_void,
        config: SurfaceConfig,
        icon_cache: Rc<RefCell<IconCache>>,
    ) -> Result<Self, String> {
        Self::initialize(display_ptr, surface_ptr, config, icon_cache, true)
    }

    pub fn prewarm(
        display_ptr: *mut c_void,
        surface_ptr: *mut c_void,
        config: SurfaceConfig,
        icon_cache: Rc<RefCell<IconCache>>,
    ) -> Result<Self, String> {
        Self::initialize(display_ptr, surface_ptr, config, icon_cache, false)
    }

    /// Some drivers defer compilation until the first draw. Submit the real
    /// compact scene once, without configuring, acquiring or presenting a surface.
    /// The first UI frame will use the same pipelines and glyph atlas.
    pub fn warm_first_frame(&mut self, placeholder: &str) {
        debug_assert!(self.surface.is_none());
        let target = composition::ColorTarget::new(
            &self.device,
            self.config.format,
            (self.config.width, self.config.height),
            "launcher warmup",
        );
        // Match the empty All-mode refresh, including buffers with no rows.
        // This also resolves their font faces before the first hotkey.
        self.set_chip("", 0.0);
        self.set_text(placeholder, true, 0);
        self.set_ghost("");
        self.set_hints(&[], &[]);
        self.set_answer(None);
        self.set_calc_expr(None);
        self.set_results(ResultRows::default());
        // Exercise the transition pass as well as the content underneath.
        self.set_transition([1.0, 1.0, 0.5, 0.0]);
        self.draw_to(target.view);
        self.set_transition([1.0, 1.0, 1.0, 0.0]);
        self.root_effect.release();
        self.cleanup_pending = true;
        if crate::perf::scripted() {
            // Charge the complete GPU warmup to the reported startup time.
            // A regular daemon never waits here and can handle IPC immediately.
            self.device
                .poll(wgpu::PollType::Wait {
                    submission_index: None,
                    timeout: Some(std::time::Duration::from_secs(30)),
                })
                .expect("profile warmup did not finish");
            self.cleanup_pending = false;
        }
    }

    fn initialize(
        display_ptr: *mut c_void,
        surface_ptr: *mut c_void,
        config: SurfaceConfig,
        icon_cache: Rc<RefCell<IconCache>>,
        attach: bool,
    ) -> Result<Self, String> {
        let SurfaceConfig {
            size: (width, height),
            scale: render_scale,
            params,
            continuous,
            canvas_height,
        } = config;
        let instance = gpu_instance();

        let surface = Self::create_surface(&instance, display_ptr, surface_ptr)
            .map_err(|error| format!("cannot create Wayland GPU surface: {error}"))?;

        let adapter = pollster::block_on(instance.request_adapter(&wgpu::RequestAdapterOptions {
            power_preference: wgpu::PowerPreference::LowPower,
            compatible_surface: Some(&surface),
            force_fallback_adapter: false,
            apply_limit_buckets: false,
        }))
        .map_err(|error| format!("no suitable GPU adapter (check Vulkan driver): {error}"))?;

        let (device, queue) = pollster::block_on(adapter.request_device(&wgpu::DeviceDescriptor {
            label: Some("hks-shell device"),
            required_features: gpu_profile::GpuProfile::features(&adapter),
            required_limits: wgpu::Limits {
                max_texture_dimension_2d: adapter.limits().max_texture_dimension_2d,
                ..wgpu::Limits::downlevel_defaults()
            },
            experimental_features: wgpu::ExperimentalFeatures::default(),
            memory_hints: memory_hints(),
            trace: wgpu::Trace::Off,
        }))
        .map_err(|error| format!("cannot initialize GPU device: {error}"))?;

        let caps = surface.get_capabilities(&adapter);
        // Prefer a plain (non-sRGB) UNORM format so shader colors map directly.
        let format = caps
            .formats
            .iter()
            .copied()
            .find(|f| {
                matches!(
                    f,
                    wgpu::TextureFormat::Bgra8Unorm | wgpu::TextureFormat::Rgba8Unorm
                )
            })
            .or_else(|| caps.formats.first().copied())
            .ok_or("GPU surface has no supported formats")?;
        // Prefer premultiplied alpha for the translucent surface.
        let alpha_mode = caps
            .alpha_modes
            .iter()
            .copied()
            .find(|m| *m == wgpu::CompositeAlphaMode::PreMultiplied)
            .or_else(|| caps.alpha_modes.first().copied())
            .ok_or("GPU surface has no supported alpha modes")?;

        let context = RenderContext::new(width, height, render_scale, render_scale);
        let panel_px = context.buffer;
        let pad_px = physical(crate::geometry::SHADOW_PAD as u32, render_scale);
        let canvas_height = canvas_height.map(|h| h.max(height));
        let backing = RenderContext::new(
            width,
            canvas_height.unwrap_or(height),
            render_scale,
            render_scale,
        );
        let mut config = surface
            .get_default_config(
                &adapter,
                backing.buffer.0 + 2 * pad_px,
                backing.buffer.1 + 2 * pad_px,
            )
            .ok_or("surface not supported by adapter")?;
        config.usage = wgpu::TextureUsages::RENDER_ATTACHMENT;
        config.format = format;
        config.alpha_mode = alpha_mode;
        config.present_mode = wgpu::PresentMode::Fifo;
        if attach {
            crate::perf::surface_event("configure_new");
            let _swap = crate::perf::span(crate::perf::Stage::Swapchain);
            surface.configure(&device, &config);
        }

        // Text rendering setup (glyphon). Bundle Inter so the shell looks the
        // same regardless of what fonts the system has installed.
        let mut font_system = FontSystem::new();
        font_system
            .db_mut()
            .load_font_data(include_bytes!("../../assets/fonts/Inter-Bold.ttf").to_vec());
        let swash_cache = SwashCache::new();
        let glyphon_cache = GlyphonCache::new(&device);
        let viewport = Viewport::new(&device, &glyphon_cache);
        // The glass shader writes display-encoded RGB into a plain UNORM
        // target. Match that convention instead of converting glyph colors
        // to linear RGB a second time. An sRGB fallback target needs Accurate.
        let color_mode = if format.is_srgb() {
            glyphon::ColorMode::Accurate
        } else {
            glyphon::ColorMode::Web
        };
        let mut text_atlas =
            TextAtlas::with_color_mode(&device, &queue, &glyphon_cache, format, color_mode);
        let text_renderer = TextRenderer::new(
            &mut text_atlas,
            &device,
            wgpu::MultisampleState::default(),
            None,
        );
        let result_renderer = TextRenderer::new(
            &mut text_atlas,
            &device,
            wgpu::MultisampleState::default(),
            None,
        );
        let mut text_buffer = Buffer::new(&mut font_system, Metrics::new(FONT_SIZE, LINE_HEIGHT));
        text_buffer.set_size(Some(width as f32), Some(height as f32));
        // The search input stays on a single line — long queries scroll
        // horizontally (see set_text) instead of wrapping onto a second line.
        text_buffer.set_wrap(glyphon::cosmic_text::Wrap::None);
        text_buffer.shape_until_scroll(&mut font_system, false);
        let mut ghost_buffer = Buffer::new(&mut font_system, Metrics::new(FONT_SIZE, LINE_HEIGHT));
        ghost_buffer.set_size(Some(width as f32), Some(height as f32));
        ghost_buffer.set_wrap(glyphon::cosmic_text::Wrap::None);
        ghost_buffer.shape_until_scroll(&mut font_system, false);
        let mut results_buffer = Buffer::new(&mut font_system, Metrics::new(RESULT_FONT, ROW_H));
        results_buffer.set_size(Some(width as f32), Some(height as f32));
        results_buffer.shape_until_scroll(&mut font_system, false);
        let mut subs_buffer = Buffer::new(&mut font_system, Metrics::new(SUB_FONT, ROW_H));
        subs_buffer.set_size(Some(width as f32), Some(height as f32));
        subs_buffer.shape_until_scroll(&mut font_system, false);
        // Empty buffer at (0,0) that carries the icon custom-glyphs so their
        // positions are absolute (glyph coords are relative to the TextArea).
        let mut icon_anchor = Buffer::new(&mut font_system, Metrics::new(RESULT_FONT, ROW_H));
        icon_anchor.set_size(Some(width as f32), Some(height as f32));
        let mut answer_buffer = Buffer::new(
            &mut font_system,
            Metrics::new(ANSWER_FONT, ANSWER_FONT + 4.0),
        );
        answer_buffer.set_size(Some(width as f32), Some(height as f32));
        let mut inline_hint_buffer = Buffer::new(&mut font_system, Metrics::new(14.0, LINE_HEIGHT));
        inline_hint_buffer.set_size(Some(width as f32), Some(BAR_H));
        inline_hint_buffer.set_wrap(glyphon::cosmic_text::Wrap::None);
        inline_hint_buffer.shape_until_scroll(&mut font_system, false);
        let mut calc_expr_buffer = Buffer::new(
            &mut font_system,
            Metrics::new(CALC_EXPR_FONT, CALC_EXPR_FONT + 3.0),
        );
        calc_expr_buffer.set_size(Some(width as f32), Some(height as f32));
        // A long expression wraps onto more lines; the answer below it moves down
        // and the card grows to fit (see set_calc_expr / recompute_calc_grow).
        calc_expr_buffer.set_wrap(glyphon::cosmic_text::Wrap::WordOrGlyph);
        calc_expr_buffer.shape_until_scroll(&mut font_system, false);
        let mut chip_buffer = Buffer::new(&mut font_system, Metrics::new(CHIP_FONT, LINE_HEIGHT));
        chip_buffer.set_size(Some(width as f32), Some(height as f32));
        chip_buffer.shape_until_scroll(&mut font_system, false);
        let mut hint_buffer = Buffer::new(&mut font_system, Metrics::new(HINT_FONT, ROW_H));
        hint_buffer.set_size(Some(width as f32), Some(height as f32));
        hint_buffer.shape_until_scroll(&mut font_system, false);
        let mut sel_hint_buffer = Buffer::new(&mut font_system, Metrics::new(HINT_FONT, ROW_H));
        sel_hint_buffer.set_size(Some(width as f32), Some(height as f32));
        sel_hint_buffer.shape_until_scroll(&mut font_system, false);
        answer_buffer.shape_until_scroll(&mut font_system, false);
        let text_color = Palette::color(params.palette.symbol, 255);

        let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("glass shader"),
            source: wgpu::ShaderSource::Wgsl(
                include_str!("../../assets/shaders/glass.wgsl").into(),
            ),
        });

        let curve = crate::geometry::Curve::for_height(
            params.corner_transition,
            params.radius,
            height as f32,
        );
        let mut inner_curves = CurveCache::default();
        let uniforms = Uniforms::new(
            &params,
            context,
            Scene {
                selection: SelectionPaint {
                    sel_top: 0.0,
                    sel_height: 0.0,
                    row_count: 0.0,
                    sel_grow: 1.0,
                    hover_top: 0.0,
                },
                search: SearchPaint {
                    caret_x: -1.0,
                    caret_alpha: 1.0,
                    mode_pos: 0.0,
                    mode_stretch: 0.0,
                    chip_width: 0.0,
                },
                results: ResultsPaint {
                    scrollbar_top: 0.0,
                    scrollbar_height: 0.0,
                    scroll_offset: 0.0,
                    reveal_t: REVEAL_IDLE,
                    separator_top: 0.0,
                    hide_bar_divider: 0.0,
                    sb_track_top: RESULTS_TOP + 1.0,
                },
                calculator: CalculatorPaint {
                    copy_hover: 0.0,
                    calc_grow: 0.0,
                },
                presentation: Presentation::default(),
            },
            PanelGeometry {
                curve: &curve,
                continuous,
                pad_px,
                destination: None,
                visual_height: None,
            },
            &mut inner_curves,
        );
        let uniform_buffer = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("glass uniforms"),
            size: std::mem::size_of::<Uniforms>() as u64,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        queue.write_buffer(&uniform_buffer, 0, bytemuck::bytes_of(&uniforms));

        let bind_group_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("glass bind group layout"),
            entries: &[wgpu::BindGroupLayoutEntry {
                binding: 0,
                visibility: wgpu::ShaderStages::VERTEX_FRAGMENT,
                ty: wgpu::BindingType::Buffer {
                    ty: wgpu::BufferBindingType::Uniform,
                    has_dynamic_offset: false,
                    min_binding_size: None,
                },
                count: None,
            }],
        });

        let bind_group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("glass bind group"),
            layout: &bind_group_layout,
            entries: &[wgpu::BindGroupEntry {
                binding: 0,
                resource: uniform_buffer.as_entire_binding(),
            }],
        });

        let pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("glass pipeline layout"),
            bind_group_layouts: &[Some(&bind_group_layout)],
            immediate_size: 0,
        });

        let pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("glass pipeline"),
            layout: Some(&pipeline_layout),
            vertex: wgpu::VertexState {
                module: &shader,
                entry_point: Some("vs_main"),
                buffers: &[],
                compilation_options: wgpu::PipelineCompilationOptions::default(),
            },
            fragment: Some(wgpu::FragmentState {
                module: &shader,
                entry_point: Some("fs_main"),
                targets: &[Some(wgpu::ColorTargetState {
                    format,
                    blend: None,
                    write_mask: wgpu::ColorWrites::ALL,
                })],
                compilation_options: wgpu::PipelineCompilationOptions::default(),
            }),
            primitive: wgpu::PrimitiveState::default(),
            depth_stencil: None,
            multisample: wgpu::MultisampleState::default(),
            multiview_mask: None,
            cache: None,
        });

        let mode_symbols = mode_symbols::ModeSymbols::new(&device, &queue, format);
        let root_effect = composition::RootEffect::new(&device, format);
        let result_effect = composition::RootEffect::new_overlay(&device, format);
        let gpu_profile = gpu_profile::GpuProfile::new(&device, &queue);
        let mut renderer = Self {
            surface: if attach { Some(surface) } else { None },
            instance,
            adapter,
            device,
            queue,
            config,
            pipeline,
            mode_symbols,
            root_effect,
            result_effect,
            gpu_profile,
            cleanup_pending: false,
            transition_pose: [1.0, 1.0, 1.0, 0.0],
            uniform_buffer,
            uniforms_dirty: std::cell::Cell::new(canvas_height.is_some()),
            row_shape_key: None,
            hint_shape_key: None,
            input_shape_key: None,
            chip_shape_key: None,
            ghost_shape_key: None,
            answer_shape_key: None,
            expr_shape_key: None,
            glyphs_dirty: true,
            icon_names_key: None,
            bind_group,
            params,
            curve,
            curve_cache: CurveCache::default(),
            inner_curves: RefCell::new(inner_curves),
            continuous,
            panel_px,
            canvas_height,
            visual_height: canvas_height.map(|_| height as f32),
            context,
            pad_px,
            destination: None,
            geometry_tween: None,
            render_scale,
            sel_top: 0.0,
            sel_height: 0.0,
            row_count: 0.0,
            caret_base_x: CHIP_LEFT + 62.0 + CHIP_GAP,
            caret_offset: -0.9,
            input_scroll: 0.0,
            query_selection: None,
            results_left: RESULT_LEFT,
            sel_grow: 1.0,
            reveal_t: REVEAL_IDLE,
            presentation: Presentation::default(),
            separator_top: 0.0,
            hide_bar_divider: 0.0,
            sb_track_top: RESULTS_TOP + 1.0,
            copy_hover: 0.0,
            calc_grow: 0.0,
            hover_top: 0.0,
            answer_lines: 1,
            expr_lines: 1,
            selected: 0,
            n_rows: 0,
            icon_bases: Vec::new(),
            icon_rows: Vec::new(),
            own_icon_tiles: [[0; 4]; 2],
            caret_alpha: 1.0,
            scrollbar_top: 0.0,
            scrollbar_height: 0.0,
            scrollbar_hover: false,
            scroll_offset: 0.0,

            font_system,
            swash_cache,
            viewport,
            text_atlas,
            text_renderer,
            result_renderer,
            text_buffer,
            ghost_buffer,
            query_line_w: 0.0,
            results_buffer,
            subs_buffer,
            icon_anchor,
            text_color,
            mode_glyphs: Vec::new(),
            mode_pos: 0.0,
            mode_stretch: 0.0,
            mode_merging: false,
            mode_hover: None,
            scope_icon_blend: mode_selector::ScopeIconBlend::default(),
            answer_buffer,
            inline_hint_buffer,
            inline_hint_key: None,
            inline_hint_calculator: false,
            has_answer: false,
            calc_expr_buffer,
            has_calc_expr: false,
            chip_buffer,
            chip_width: 0.0,
            chip_text_left: CHIP_LEFT * render_scale,
            input_left: CHIP_LEFT * render_scale,
            hint_buffer,
            sel_hint_buffer,

            icon_cache,
            icon_glyphs: Vec::new(),
        };
        renderer.rebuild_mode_glyphs();
        Ok(renderer)
    }

    /// Retained icon batch: blurred icons come into focus as droplets settle.
    fn rebuild_mode_glyphs(&mut self) {
        self.mode_glyphs.clear();
        // Header only: draw outgoing/incoming symbols together. The
        // magnifier remains analytic in WGSL, driven by weight zero.
        for (index, &name) in MODE_ICONS.iter().enumerate() {
            let weight = self.scope_icon_blend.weights[index + 1].clamp(0.0, 1.0);
            let alpha = weight * self.presentation.opacity;
            if alpha <= 0.0 {
                continue;
            }
            let Some(base) = self.icon_id(name) else {
                continue;
            };
            let level = ((1.0 - weight) * mode_selector::BLUR_LEVELS as f32).round() as u8;
            let blurred = if level > 0 {
                self.icon_cache.borrow_mut().mode_blur_id(base, level)
            } else {
                None
            };
            // Existing blur assets have transparent padding. Keep the
            // inner symbol at 25.3 logical px, with a fixed center.
            let size = if blurred.is_some() {
                25.3 * 4.0 / 3.0
            } else {
                25.3
            };
            self.mode_glyphs.push(CustomGlyph {
                id: IconCache::compose(blurred.unwrap_or(base), alpha),
                left: 28.0 - size * 0.5,
                top: 26.0 - size * 0.5,
                width: size,
                height: size,
                color: Some(Palette::color(self.params.palette.symbol, 255)),
                snap_to_physical_pixel: true,
                metadata: 0,
            });
        }
        // Detached symbols are drawn by ModeSymbols with fractional GPU quads.
    }

    /// Set the result rows: title, (possibly empty) subtitle, and optional icon
    /// name per row.
    pub fn set_results(&mut self, rows: ResultRows<'_>) {
        let ResultRows {
            titles,
            subtitles,
            icons,
            own_icon_tiles,
            compact,
            emphasize,
            selected,
        } = rows;
        let attrs = Attrs::new().family(Family::Name("Inter"));
        let base = if compact { COMPACT_FONT } else { RESULT_FONT };
        // Empty-state message (a single informational row) reads a bit large.
        let font = if emphasize { base * 1.15 } else { base };
        // Size the buffers to hold every row: tying height to the (still-growing)
        // panel would leave `shape_until_scroll` clipping the lower rows' text.
        let lw = self.context.logical.0 as f32;
        let bh = (titles.len() as f32 + 1.0) * ROW_H;
        let width = self.context.logical.0;
        let changed = !self.row_shape_key.as_ref().is_some_and(|key| {
            key.width == width
                && key.compact == compact
                && key.emphasize == emphasize
                && key.titles == titles
                && key.subtitles == subtitles
        });
        if changed {
            self.glyphs_dirty = true;
            self.results_buffer.set_size(Some(lw), Some(bh));
            self.subs_buffer.set_size(Some(lw), Some(bh));
            self.results_buffer.set_metrics(Metrics::new(font, ROW_H));
            // One physical line per row: long clipboard entries must not soft-wrap
            // onto a second line (they're clipped at the row's right edge instead).
            self.results_buffer
                .set_wrap(glyphon::cosmic_text::Wrap::None);
            self.results_buffer.set_text(
                &titles.join("\n"),
                &attrs.clone().weight(glyphon::cosmic_text::Weight::MEDIUM),
                Shaping::Advanced,
                None,
            );
            self.results_buffer
                .shape_until_scroll(&mut self.font_system, false);
            self.subs_buffer.set_wrap(glyphon::cosmic_text::Wrap::None);
            self.subs_buffer
                .set_text(&subtitles.join("\n"), &attrs, Shaping::Advanced, None);
            self.subs_buffer
                .shape_until_scroll(&mut self.font_system, false);
            self.row_shape_key = Some(RowShapeKey {
                width,
                compact,
                emphasize,
                titles: titles.to_vec(),
                subtitles: subtitles.to_vec(),
            });
        }

        // Empty-state rows carry no icon tile — just the message at the left pad.
        self.results_left = if emphasize { 26.0 } else { RESULT_LEFT };
        self.row_count = if emphasize { 0.0 } else { titles.len() as f32 };
        self.n_rows = titles.len();
        let mask = pack_own_icon_tiles(own_icon_tiles);
        if self.own_icon_tiles != mask {
            self.own_icon_tiles = mask;
            self.write_uniforms();
            self.glyphs_dirty = true;
        }
        if self.selected != selected {
            self.glyphs_dirty = true;
        }
        self.selected = selected;
        if !self
            .icon_names_key
            .as_ref()
            .is_some_and(|(e, n)| *e == emphasize && n.as_slice() == icons)
        {
            self.icon_names_key = Some((emphasize, icons.to_vec()));
            self.glyphs_dirty = true;
            self.icon_glyphs.clear();
            self.icon_bases.clear();
            self.icon_rows.clear();
            for (i, icon) in icons.iter().enumerate().filter(|_| !emphasize) {
                let Some(name) = icon else { continue };
                let Some(base) = self.icon_id(name) else {
                    continue;
                };
                self.icon_bases.push(base);
                self.icon_rows.push(i);
                self.icon_glyphs.push(CustomGlyph {
                    id: 0,
                    left: 0.0,
                    top: 0.0,
                    width: 0.0,
                    height: 0.0,
                    color: None,
                    snap_to_physical_pixel: true,
                    metadata: 0,
                });
            }
        }
        self.update_row_glyphs();
    }
    fn merge_content_alpha(&self) -> f32 {
        if self.mode_merging {
            mode_selector::merge_list_alpha(1.0 - self.mode_stretch)
        } else {
            1.0
        }
    }
    fn row_alpha(&self, i: usize) -> f32 {
        reveal_alpha(self.reveal_t, i) * self.merge_content_alpha()
    }
    fn update_row_glyphs(&mut self) {
        for k in 0..self.icon_glyphs.len() {
            let i = self.icon_rows[k];
            let size = if own_icon_tile(&self.own_icon_tiles, i) {
                ICON_SIZE
            } else {
                ICON_INNER
            };
            let left = ICON_LEFT + ICON_SIZE * 0.5 - size * 0.5;
            let top = RESULTS_TOP + row_offset(i, self.browse_separator()) + ROW_H * 0.5
                - self.scroll_offset
                - size * 0.5;
            let id = IconCache::compose(self.icon_bases[k], self.row_alpha(i));
            let glyph = &mut self.icon_glyphs[k];
            if glyph.id != id
                || glyph.left != left
                || glyph.top != top
                || glyph.width != size
                || glyph.height != size
            {
                glyph.id = id;
                glyph.left = left;
                glyph.top = top;
                glyph.width = size;
                glyph.height = size;
                self.glyphs_dirty = true;
            }
        }
    }

    /// Advance the list stagger-reveal to time `t` (seconds since the list
    /// appeared; `REVEAL_IDLE` = fully revealed): recompose each row icon's
    /// faded glyph id and push the reveal time to the shader (tiles + selection).
    /// Text row alphas are applied at render time. Caller renders afterwards.
    pub fn apply_reveal(&mut self, t: f32) {
        if self.reveal_t == t {
            return;
        }
        self.glyphs_dirty = true;
        self.reveal_t = t;
        for k in 0..self.icon_glyphs.len() {
            let a = self.row_alpha(self.icon_rows[k]);
            self.icon_glyphs[k].id = IconCache::compose(self.icon_bases[k], a);
        }
        self.write_uniforms();
    }

    /// Get (resolving+decoding on first use) a stable custom-glyph id for an
    /// icon name; `None` if it can't be resolved. Backed by the shared cache.
    fn icon_id(&mut self, name: &str) -> Option<u16> {
        self.icon_cache.borrow_mut().id(name)
    }

    /// Set the search-bar text (the query, or a dimmer placeholder when empty)
    /// and the caret byte offset (`cursor`) within it.
    pub fn set_text(&mut self, text: &str, placeholder: bool, cursor: usize) {
        // Cursor/placeholder affect placement, even when the shape is unchanged.
        let previous = (
            self.text_color,
            self.input_scroll,
            self.query_line_w,
            self.caret_base_x,
        );
        self.text_color = Palette::color(
            if placeholder {
                self.params.palette.symbol
            } else {
                self.params.palette.foreground
            },
            255,
        );
        if self.input_shape_key.as_deref() != Some(text) {
            self.glyphs_dirty = true;
            self.text_buffer.set_text(
                text,
                &Attrs::new()
                    .family(Family::Name("Inter"))
                    .weight(glyphon::cosmic_text::Weight::MEDIUM),
                Shaping::Advanced,
                None,
            );
            self.text_buffer
                .shape_until_scroll(&mut self.font_system, false);
            self.input_shape_key = Some(text.to_owned());
        }

        // glyphon treats TextArea.left as PHYSICAL px (it doesn't scale `left`),
        // so the text sits at TEXT_LEFT / self.render_scale in the shader's logical
        // space. Match the caret to that, otherwise it drifts right by the scale.
        let left = self.input_left / self.render_scale;
        let line_w = || {
            self.text_buffer
                .layout_runs()
                .map(|run| run.line_w)
                .fold(0.0_f32, f32::max)
        };
        let raw_caret = if placeholder {
            left - 0.9 // right edge of the 1.8px caret touches the text origin
        } else if cursor >= text.len() {
            left + line_w() + 0.9 // caret immediately after the final glyph advance
        } else {
            // Caret before the glyph that begins at/after the cursor byte.
            let x = self
                .text_buffer
                .layout_runs()
                .flat_map(|run| run.glyphs.iter())
                .find(|g| g.start >= cursor)
                .map_or_else(&line_w, |g| g.x);
            left + x - 0.9
        };
        // Horizontal scroll: when the caret would run under the mode buttons on
        // the right, shift the whole input left so the caret/tail stays visible.
        let bar_w = self.context.logical.0 as f32;
        let avail_right = self.mode_input_right(bar_w);
        self.input_scroll = (raw_caret - avail_right).max(0.0);
        // Caret offset is measured unshifted (so set_chip can re-derive it as the
        // chip animates); the scroll is applied on top.
        self.caret_offset = raw_caret - left;
        self.caret_base_x = raw_caret - self.input_scroll;
        // Where the inline ghost completion begins (end of the query text).
        self.query_line_w = if placeholder { 0.0 } else { line_w() };
        if previous
            != (
                self.text_color,
                self.input_scroll,
                self.query_line_w,
                self.caret_base_x,
            )
        {
            self.glyphs_dirty = true;
            self.write_uniforms();
        }
    }

    // The search glyphs are shaped in logical coordinates. Interpolate within
    // a glyph cluster rather than assuming a fixed width for Cyrillic or Latin.
    fn query_x(&self, text: &str, pos: usize) -> f32 {
        if pos == 0 {
            return 0.0;
        }
        if pos >= text.len() {
            return self.query_line_w;
        }
        for glyph in self.text_buffer.layout_runs().flat_map(|run| run.glyphs.iter()) {
            if glyph.start <= pos && pos < glyph.end
                && let (Some(cluster), Some(prefix)) = (
                    text.get(glyph.start..glyph.end),
                    text.get(glyph.start..pos),
                )
            {
                let fraction = prefix.chars().count() as f32 / cluster.chars().count().max(1) as f32;
                return glyph.x + glyph.w * fraction;
            }
        }
        self.query_line_w
    }

    pub(super) fn query_hit(&self, x: f32, y: f32) -> bool {
        (0.0..BAR_H).contains(&y)
            && x >= self.input_left / self.render_scale
            && x <= self.mode_input_right(self.context.logical.0 as f32)
    }

    pub(super) fn query_byte_at(&self, x: f32, text: &str) -> usize {
        let x = x - self.input_left / self.render_scale + self.input_scroll;
        text.char_indices()
            .map(|(i, _)| i)
            .chain(std::iter::once(text.len()))
            .min_by(|&a, &b| {
                (self.query_x(text, a) - x)
                    .abs()
                    .total_cmp(&(self.query_x(text, b) - x).abs())
            })
            .unwrap_or(0)
    }

    pub(super) fn set_query_selection(&mut self, selection: Option<std::ops::Range<usize>>) {
        if self.query_selection != selection {
            self.query_selection = selection;
            self.write_uniforms();
        }
    }

    fn query_selection_edges(&self) -> [f32; 4] {
        let (Some(range), Some(text)) = (&self.query_selection, &self.input_shape_key) else {
            return [0.0; 4];
        };
        let left = self.input_left / self.render_scale;
        let right = self.mode_input_right(self.context.logical.0 as f32).max(left);
        let offset = left - self.input_scroll;
        let a = (offset + self.query_x(text, range.start)).clamp(left, right);
        let b = (offset + self.query_x(text, range.end)).clamp(left, right);
        [a.min(b), a.max(b), 0.0, 0.0]
    }

    /// Set the inline `in:<dir>` completion shown dim after the query (empty
    /// string clears it). Positioned in `render` at the end of the query text.
    pub fn set_ghost(&mut self, tail: &str) {
        if self.ghost_shape_key.as_deref() == Some(tail) {
            return;
        }
        self.ghost_shape_key = Some(tail.to_owned());
        self.glyphs_dirty = true;
        self.ghost_buffer.set_text(
            tail,
            &Attrs::new()
                .family(Family::Name("Inter"))
                .weight(glyphon::cosmic_text::Weight::MEDIUM),
            Shaping::Advanced,
            None,
        );
        self.ghost_buffer
            .shape_until_scroll(&mut self.font_system, false);
        self.write_uniforms();
    }

    /// Set the mode chip: `label` (scope name) + its fixed `width` (logical px).
    /// Derives the centered chip-text position and the input's left edge.
    pub fn set_chip(&mut self, label: &str, width: f32) {
        if self.chip_width != width {
            self.glyphs_dirty = true;
        }
        if self.chip_shape_key.as_deref() != Some(label) {
            self.glyphs_dirty = true;
            self.chip_buffer.set_text(
                label,
                &Attrs::new().family(Family::Name("Inter")),
                Shaping::Advanced,
                None,
            );
            self.chip_buffer
                .shape_until_scroll(&mut self.font_system, false);
            self.chip_shape_key = Some(label.to_owned());
        }
        let text_w = self
            .chip_buffer
            .layout_runs()
            .map(|run| run.line_w)
            .fold(0.0_f32, f32::max);
        self.chip_width = width;
        // glyphon TextArea.left is physical; the shader pill is logical — so
        // positions here are `logical * self.render_scale`.
        self.chip_text_left = (CHIP_LEFT + (width - text_w) * 0.5) * self.render_scale;
        self.input_left =
            (CHIP_LEFT + if width > 0.0 { width + CHIP_GAP } else { 0.0 }) * self.render_scale;
        // Keep the caret glued to the (moving) input left edge, minus any scroll.
        self.caret_base_x =
            self.input_left / self.render_scale + self.caret_offset - self.input_scroll;
        self.write_uniforms();
    }

    /// Set the selection-lift factor (0 = flat, 1 = full grow; may slightly
    /// overshoot). Feeds the tile grow (uniform), icon size, and hint slide.
    pub fn set_sel_grow(&mut self, g: f32) {
        if self.sel_grow == g {
            return;
        }
        self.glyphs_dirty = true;
        self.sel_grow = g;
        self.update_row_glyphs();
        self.write_uniforms();
    }

    /// Set the right-aligned per-row hints (one line per visible row). `hints`
    /// are the dim kind-labels (selected row blank); `sel_hints` carry only the
    /// selected row's "↵ open" (all other lines blank) in a parallel buffer.
    pub fn set_hints(&mut self, hints: &[String], sel_hints: &[String]) {
        let attrs = Attrs::new().family(Family::Name("Inter"));
        let align = Some(glyphon::cosmic_text::Align::Right);
        // Size to fit every row (see set_results); otherwise the lower rows'
        // hints get clipped by the buffer height while the panel is short.
        let lw = self.context.logical.0 as f32;
        let bh = (hints.len() as f32 + 1.0) * ROW_H;
        let width = self.context.logical.0;
        if self.hint_shape_key.as_ref().is_some_and(|(w, h, s)| {
            *w == width && h.as_slice() == hints && s.as_slice() == sel_hints
        }) {
            return;
        }
        self.glyphs_dirty = true;
        self.hint_buffer.set_size(Some(lw), Some(bh));
        self.sel_hint_buffer.set_size(Some(lw), Some(bh));
        self.hint_buffer
            .set_text(&hints.join("\n"), &attrs, Shaping::Advanced, align);
        self.hint_buffer
            .shape_until_scroll(&mut self.font_system, false);
        self.sel_hint_buffer
            .set_text(&sel_hints.join("\n"), &attrs, Shaping::Advanced, align);
        self.sel_hint_buffer
            .shape_until_scroll(&mut self.font_system, false);
        self.hint_shape_key = Some((width, hints.to_vec(), sel_hints.to_vec()));
    }

    /// Shared inline assistant: formatted display text only. Acceptance and
    /// activation remain in the app, never in the paint layer.
    pub fn set_inline_hint(&mut self, hint: Option<&str>, calculator: bool) {
        if self.inline_hint_key.as_deref() == hint && self.inline_hint_calculator == calculator {
            return;
        }
        self.inline_hint_key = hint.map(str::to_owned);
        self.inline_hint_calculator = calculator;
        self.inline_hint_buffer.set_text(
            hint.unwrap_or(""),
            &Attrs::new()
                .family(Family::Name("Inter"))
                .weight(glyphon::cosmic_text::Weight::MEDIUM),
            Shaping::Advanced,
            None,
        );
        self.inline_hint_buffer
            .shape_until_scroll(&mut self.font_system, false);
        self.glyphs_dirty = true;
        self.write_uniforms();
    }
    // x, width, header calculator icon visible, action text offset.
    fn inline_hint_layout(&self) -> [f32; 4] {
        let has_tail = self
            .ghost_shape_key
            .as_deref()
            .is_some_and(|s| !s.is_empty());
        let has_action = self
            .inline_hint_key
            .as_deref()
            .is_some_and(|s| !s.is_empty());
        if (!has_tail && !has_action) || self.mode_stretch > 0.001 || self.query_line_w <= 0.0 {
            return [0.0; 4];
        }
        let end = self.input_left / self.render_scale - self.input_scroll + self.query_line_w;
        let width = self.context.logical.0 as f32;
        let icon = if self.inline_hint_calculator && end < width - 58.0 {
            1.0
        } else {
            0.0
        };
        let tail_w = if has_tail {
            self.ghost_buffer
                .layout_runs()
                .map(|run| run.line_w)
                .fold(0.0_f32, f32::max)
        } else {
            0.0
        };
        let action_w = if has_action {
            self.inline_hint_buffer
                .layout_runs()
                .map(|run| run.line_w)
                .fold(0.0_f32, f32::max)
        } else {
            0.0
        };
        // The text joins the typed query with zero gap; the white plate
        // begins 2px before the join, covering only the completion area.
        let x = if has_tail { end - 2.0 } else { end + 4.0 };
        let action_offset = if has_tail { 2.0 + tail_w + 7.0 } else { 5.0 };
        let pill_w = if has_action {
            action_offset + action_w + 5.0
        } else {
            2.0 + tail_w + 5.0
        };
        let right = if icon > 0.0 {
            width - 54.0
        } else {
            mode_selector::input_right(width, self.mode_stretch)
        };
        if x + pill_w > right || x < self.input_left / self.render_scale || tail_w + action_w <= 0.0
        {
            return [0.0, 0.0, icon, 0.0];
        }
        [x, pill_w, icon, action_offset]
    }

    /// Set the big calculator answer drawn over the first result row (`None`
    /// clears it, restoring the normal row title).
    pub fn set_answer(&mut self, text: Option<&str>) {
        let width = self.context.logical.0;
        if self
            .answer_shape_key
            .as_ref()
            .is_some_and(|(w, s)| *w == width && s.as_deref() == text)
        {
            return;
        }
        self.answer_shape_key = Some((width, text.map(str::to_owned)));
        self.glyphs_dirty = true;
        self.has_answer = text.is_some();
        // Wrap a very long number so the card grows downward instead of clipping
        // it. Wrap width = the answer area (left pad → before the copy button),
        // in buffer units (rendered at self.render_scale); matches the render clip.
        let wrap_w = (self.context.logical.0 as f32 - 98.0).max(1.0);
        self.answer_buffer.set_size(Some(wrap_w), Some(160.0));
        self.answer_buffer
            .set_wrap(glyphon::cosmic_text::Wrap::Glyph);
        self.answer_buffer.set_text(
            text.unwrap_or(""),
            &Attrs::new().family(Family::Name("Inter")),
            Shaping::Advanced,
            None,
        );
        self.answer_buffer
            .shape_until_scroll(&mut self.font_system, false);
        // Measure the wrapped line count → how much taller the card must be.
        self.answer_lines = self.answer_buffer.layout_runs().count().max(1);
        self.recompute_calc_grow();
    }

    /// Recompute the calculator card's downward growth from the wrapped line
    /// counts of the expression and the answer, and push it to the shader.
    /// Extra expression lines and extra answer lines each add their line height,
    /// plus a little bottom slack so the answer isn't clipped.
    fn recompute_calc_grow(&mut self) {
        self.calc_grow = if self.has_answer {
            (self.expr_lines.saturating_sub(1)) as f32 * (CALC_EXPR_FONT + 3.0)
                + (self.answer_lines.saturating_sub(1)) as f32 * (ANSWER_FONT + 4.0)
                + 1.0
        } else {
            0.0
        };
        self.write_uniforms();
    }

    /// Set the small "expr =" line drawn above the big calculator answer
    /// (`None` clears it).
    pub fn set_calc_expr(&mut self, text: Option<&str>) {
        let width = self.context.logical.0;
        if self
            .expr_shape_key
            .as_ref()
            .is_some_and(|(w, s)| *w == width && s.as_deref() == text)
        {
            return;
        }
        self.expr_shape_key = Some((width, text.map(str::to_owned)));
        self.glyphs_dirty = true;
        self.has_calc_expr = text.is_some();
        // Wrap at the same width as the answer (left pad → before the copy
        // button) so a long expression flows onto more lines instead of clipping.
        let wrap_w = (self.context.logical.0 as f32 - 98.0).max(1.0);
        self.calc_expr_buffer.set_size(Some(wrap_w), Some(160.0));
        self.calc_expr_buffer.set_text(
            text.unwrap_or(""),
            &Attrs::new().family(Family::Name("Inter")),
            Shaping::Advanced,
            None,
        );
        self.calc_expr_buffer
            .shape_until_scroll(&mut self.font_system, false);
        self.expr_lines = self.calc_expr_buffer.layout_runs().count().max(1);
        self.recompute_calc_grow();
    }

    /// Set the mode highlight: `pos` is the fractional segment index (animated),
    /// `stretch` is the horizontal stretch in px (0 = circle).
    fn mode_input_right(&self, w: f32) -> f32 {
        if self.mode_merging {
            mode_selector::merge_shape(w, 1.0 - self.mode_stretch)[0] - 10.0
        } else {
            mode_selector::input_right(w, self.mode_stretch)
        }
    }
    // Hover only changes the tint of the detached mode symbol. Reuse
    // the same atlas entry; no rasterization or extra GPU pass.
    pub fn set_mode_hover(&mut self, hover: Option<usize>) -> bool {
        let hover = hover
            .filter(|&i| i < MODE_ICONS.len() && self.mode_stretch >= 1.0 && !self.mode_merging);
        if self.mode_hover == hover {
            return false;
        }
        self.mode_hover = hover;
        self.rebuild_mode_glyphs();
        self.glyphs_dirty = true;
        true
    }
    pub fn set_mode_highlight(&mut self, pos: f32, progress: f32, merging: bool) {
        let p = progress.clamp(0.0, 1.0);
        if self.mode_pos == pos && self.mode_stretch == p && self.mode_merging == merging {
            return;
        }
        if self.mode_pos != pos {
            self.scope_icon_blend
                .retarget(pos.round() as usize, std::time::Instant::now());
        }
        self.mode_pos = pos;
        let progress_changed = self.mode_stretch != p || self.mode_merging != merging;
        let update_rows = progress_changed && (self.mode_merging || merging);
        self.mode_stretch = p;
        self.mode_merging = merging;
        if p < 1.0 || merging {
            self.mode_hover = None;
        }
        self.glyphs_dirty = true;
        self.rebuild_mode_glyphs();
        if update_rows {
            self.update_row_glyphs();
        }
        if progress_changed {
            let raw = self.input_left / self.render_scale + self.caret_offset;
            self.input_scroll =
                (raw - self.mode_input_right(self.context.logical.0 as f32)).max(0.0);
            self.caret_base_x = raw - self.input_scroll;
        }
        self.write_uniforms();
    }

    pub(crate) fn scope_icon_animating(&self) -> bool {
        self.scope_icon_blend.animating()
    }
    pub(crate) fn tick_scope_icon(&mut self) -> bool {
        if !self.scope_icon_blend.tick(std::time::Instant::now()) {
            return false;
        }
        self.rebuild_mode_glyphs();
        self.glyphs_dirty = true;
        self.write_uniforms();
        true
    }

    /// Change only raster density; preserve logical layout and animation state.
    pub fn set_canvas_height(&mut self, height: u32) {
        self.canvas_height = Some(height.max(self.context.logical.1));
        if self.visual_height.is_none() {
            self.visual_height = Some(self.context.logical.1 as f32);
        }
        self.configure_canvas();
        self.write_uniforms();
    }
    fn configure_canvas(&mut self) {
        let height = self.canvas_height.unwrap_or(self.context.logical.1);
        let canvas = RenderContext::new(
            self.context.logical.0,
            height,
            self.render_scale,
            self.render_scale,
        );
        let (w, h) = (
            canvas.buffer.0 + 2 * self.pad_px,
            canvas.buffer.1 + 2 * self.pad_px,
        );
        if (self.config.width, self.config.height) != (w, h) {
            self.config.width = w;
            self.config.height = h;
            if let Some(surface) = self.surface.as_ref() {
                crate::perf::surface_event("configure_canvas");
                let _swap = crate::perf::span(crate::perf::Stage::Swapchain);
                surface.configure(&self.device, &self.config);
            }
        }
    }
    pub fn set_visual_height(&mut self, height: f32) {
        if self.canvas_height.is_none() || !height.is_finite() {
            return;
        }
        let height = height.max(BAR_H).min(self.canvas_height.unwrap() as f32);
        if self.visual_height == Some(height) {
            return;
        }
        self.visual_height = Some(height);
        self.glyphs_dirty = true; // the rounded content clip follows the visible height
        self.rebuild_panel_curve();
        self.write_uniforms();
    }
    pub fn set_render_scale(&mut self, scale: f32) -> bool {
        if !scale.is_finite() || scale <= 0.0 || scale == self.render_scale {
            return false;
        }
        let (w, h) = self.context.logical;
        let next = RenderContext::new(w, h, scale, scale);
        let pad = physical(crate::geometry::SHADOW_PAD as u32, scale);
        let limit = self.device.limits().max_texture_dimension_2d;
        let Some(width) = next.buffer.0.checked_add(pad.saturating_mul(2)) else {
            return false;
        };
        let canvas = RenderContext::new(w, self.canvas_height.unwrap_or(h), scale, scale);
        let Some(height) = canvas.buffer.1.checked_add(pad.saturating_mul(2)) else {
            return false;
        };
        if width > limit || height > limit {
            return false;
        }
        let ratio = scale / self.render_scale;
        self.chip_text_left *= ratio;
        self.input_left *= ratio;
        self.glyphs_dirty = true;
        self.render_scale = scale;
        self.context = next;
        self.panel_px = next.buffer;
        self.pad_px = pad;
        self.config.width = width;
        self.config.height = height;
        if let Some(surface) = self.surface.as_ref() {
            crate::perf::surface_event("configure_scale");
            let _swap = crate::perf::span(crate::perf::Stage::Swapchain);
            surface.configure(&self.device, &self.config);
        }
        self.write_uniforms();
        true
    }

    pub fn resize(&mut self, width: u32, height: u32) {
        let _resize = crate::perf::span(crate::perf::Stage::Resize);
        if width == 0 || height == 0 {
            return;
        }
        let next = self.context.resized(width, height);
        let (pw, ph) = next.buffer;
        // Skip the costly swapchain reconfigure + buffer reshape when the
        // design size is unchanged (e.g. every frame of the open stretch, which
        // only breathes the on-screen viewport, not the design-space buffer).
        if self.context == next {
            return;
        }
        let height_changed = self.context.logical.1 != height;
        let width_changed = self.context.logical.0 != width;
        self.glyphs_dirty = true;
        self.context = next;
        self.panel_px = (pw, ph);
        if height_changed
            && self.visual_height.is_none()
            && self.continuous
            && self.params.corner_transition > 0.0
        {
            self.rebuild_panel_curve();
        }
        self.configure_canvas();
        // Full-row buffers are sized by set_results/set_hints, never by the
        // animated surface height. Re-shape only when their logical width changes.
        if width_changed {
            self.row_shape_key = None;
            self.hint_shape_key = None;
            self.input_shape_key = None;
            self.chip_shape_key = None;
            self.text_buffer.set_size(Some(width as f32), Some(BAR_H));
            self.icon_anchor
                .set_size(Some(width as f32), Some(height as f32));
            self.rebuild_mode_glyphs();
        }
        self.write_uniforms();
    }

    /// Sample the current model/presentation without changing the backend.
    fn paint_scene(&self) -> Scene {
        Scene {
            selection: SelectionPaint {
                sel_top: self.sel_top,
                sel_height: self.sel_height,
                row_count: self.row_count,
                sel_grow: self.sel_grow,
                hover_top: self.hover_top,
            },
            search: SearchPaint {
                caret_x: self.caret_base_x,
                caret_alpha: self.caret_alpha,
                mode_pos: self.mode_pos,
                mode_stretch: self.mode_stretch,
                chip_width: self.chip_width,
            },
            results: ResultsPaint {
                scrollbar_top: self.scrollbar_top,
                scrollbar_height: self.scrollbar_height,
                scroll_offset: self.scroll_offset,
                reveal_t: self.reveal_t,
                separator_top: self.separator_top,
                hide_bar_divider: self.hide_bar_divider,
                sb_track_top: self.sb_track_top,
            },
            calculator: CalculatorPaint {
                copy_hover: self.copy_hover,
                calc_grow: self.calc_grow,
            },
            presentation: self.presentation,
        }
    }

    fn write_uniforms(&self) {
        self.uniforms_dirty.set(true);
    }

    fn flush_uniforms(&self) {
        if !self.uniforms_dirty.replace(false) {
            return;
        }
        let mut uniforms = Uniforms::new(
            &self.params,
            self.context,
            self.paint_scene(),
            PanelGeometry {
                curve: &self.curve,
                continuous: self.continuous,
                pad_px: self.pad_px,
                destination: self.destination,
                visual_height: self.visual_height,
            },
            &mut self.inner_curves.borrow_mut(),
        );
        if let Some(height) = self.visual_height {
            uniforms.resolution[1] = height;
            let (hw, hh, rr) =
                self.curve
                    .panel(self.context.logical.0 as f32, height, self.params.radius);
            uniforms.panel[0] = hw;
            uniforms.panel[1] = hh;
            uniforms.panel[2] = rr;
            uniforms.extra[3] = self.render_scale;
            let [opacity, sigma, offset] = crate::geometry::shadow_profile(
                self.context.logical.0 as f32 * self.presentation.scale[0],
                height,
                self.params.shadow_opacity,
                self.params.shadow_softness,
                self.params.shadow_offset_y,
            );
            uniforms.effects[1] = opacity;
            uniforms.effects[2] = sigma;
            uniforms.effects[3] = offset;
        }
        let compact = uniforms.resolution[1] <= BAR_H + 0.01;
        let settled_chooser = !self.mode_merging && compact && self.mode_stretch > 0.88;
        // At the chooser endpoint use the very same analytic body/lobes as
        // the first frame of list expansion, including its edge filter.
        if self.mode_merging || settled_chooser {
            let w = uniforms.resolution[0];
            uniforms.merge = mode_selector::merge_shape(
                w,
                if self.mode_merging {
                    1.0 - self.mode_stretch
                } else {
                    0.0
                },
            );
            uniforms.mode_centers = [
                mode_selector::center(w, 1.0, 0),
                mode_selector::center(w, 1.0, 1),
                mode_selector::center(w, 1.0, 2),
                mode_selector::radius_x(w, 1.0, 0),
            ];
        }
        uniforms.own_icon_tiles = self.own_icon_tiles;
        uniforms.inline_hint = self.inline_hint_layout();
        uniforms.query_selection = self.query_selection_edges();
        uniforms.interaction[0] = if self.scrollbar_hover { 1.0 } else { 0.0 };
        uniforms.interaction[1] = self.scope_icon_blend.weights[0];
        uniforms.interaction[2] = self.merge_content_alpha();
        uniforms.interaction[3] = if compact && !self.mode_merging {
            mode_selector::compact_render_weight(self.mode_stretch)
        } else {
            0.0
        };
        self.queue
            .write_buffer(&self.uniform_buffer, 0, bytemuck::bytes_of(&uniforms));
    }

    /// Set the mouse-hover row highlight top (logical px, scroll-adjusted), or
    /// `None` to clear it.
    pub fn set_hover(&mut self, top: Option<f32>) {
        self.hover_top = top.unwrap_or(0.0);
        self.write_uniforms();
    }

    /// Calculator card downward growth (logical px) needed for the current
    /// answer, so the caller can size the panel to match.
    pub fn calc_grow(&self) -> f32 {
        self.calc_grow
    }

    /// Set whether the calculator copy button is hovered (brightens it).
    pub fn set_copy_hover(&mut self, hover: bool) {
        self.copy_hover = if hover { 1.0 } else { 0.0 };
        self.write_uniforms();
    }

    /// Set the browse-section separator line position (logical px), or `None`
    /// to hide it. Drawn as a thin rule like the search-row divider.
    fn browse_separator(&self) -> Option<usize> {
        if self.separator_top > 0.0 && self.hide_bar_divider < 0.5 {
            Some(
                ((self.separator_top - RESULTS_TOP - SECTION_GAP * 0.5) / ROW_H)
                    .round()
                    .max(0.0) as usize,
            )
        } else {
            None
        }
    }
    pub fn set_separator(&mut self, top: Option<f32>, hide_bar_divider: bool) {
        let old = self.browse_separator();
        self.separator_top = top.unwrap_or(0.0);
        let next = if hide_bar_divider { 1.0 } else { 0.0 };
        if self.hide_bar_divider != next {
            self.glyphs_dirty = true;
        }
        self.hide_bar_divider = next;
        if old != self.browse_separator() {
            self.glyphs_dirty = true;
            self.update_row_glyphs();
        }
        self.write_uniforms();
    }

    /// Set the open-flourish uniforms: sub-pixel content scale per axis and the
    /// opacity fade (all 1.0 = neutral). Writing is enough; the next `render()`
    /// picks them up.
    pub fn set_transition(&mut self, pose: [f32; 4]) {
        self.transition_pose = pose;
    }

    pub(crate) fn visible_panel_height(&self) -> f32 {
        self.visual_height.unwrap_or(self.context.logical.1 as f32)
    }
    /// Set the smooth-scroll offset (logical px the results are shifted up by).
    pub fn set_scroll_offset(&mut self, px: f32) {
        if self.scroll_offset == px {
            return;
        }
        self.glyphs_dirty = true;
        self.scroll_offset = px;
        self.update_row_glyphs();
        self.write_uniforms();
    }

    fn rebuild_panel_curve(&mut self) {
        self.curve = self.curve_cache.get(
            self.params.corner_transition,
            self.params.radius,
            self.visual_height.unwrap_or(self.context.logical.1 as f32),
        );
    }

    /// The viewport may change without a buffer resize (intro animation).
    /// Update the shadow uniforms before presenting the matching frame.
    pub fn set_surface_destination(&mut self, destination: (i32, i32)) {
        if self.destination != Some(destination) {
            self.destination = Some(destination);
            self.write_uniforms();
        }
    }

    /// Replace the glass appearance and redraw (used by config live-reload).
    pub fn set_glass_params(&mut self, params: GlassParams) {
        let from = [self.params.corner_transition, self.params.radius];
        let target = [params.corner_transition, params.radius];
        let placeholder = self.text_color == Palette::color(self.params.palette.symbol, 255);
        self.params = params;
        self.text_color = Palette::color(
            if placeholder {
                params.palette.symbol
            } else {
                params.palette.foreground
            },
            255,
        );
        self.glyphs_dirty = true;
        self.rebuild_mode_glyphs();
        if self.continuous
            && from != target
            && target.iter().all(|v| v.is_finite())
            && from.iter().all(|v| v.is_finite())
        {
            self.params.corner_transition = from[0];
            self.params.radius = from[1];
            self.geometry_tween = Some((std::time::Instant::now(), from, target));
        } else {
            self.geometry_tween = None;
            self.rebuild_panel_curve();
        }
        self.write_uniforms();
    }

    pub fn geometry_animating(&self) -> bool {
        self.geometry_tween.is_some()
    }

    /// Advance radius and smoothing together; the same frame's blur region is
    /// derived from these exact uniforms. Both radius and smoothing affect
    /// the length of the vertical-side curvature ramp.
    pub fn tick_geometry(&mut self) -> bool {
        let Some((start, from, to)) = self.geometry_tween else {
            return false;
        };
        let t = (start.elapsed().as_secs_f32() / 0.18).clamp(0.0, 1.0);
        let e = t * t * (3.0 - 2.0 * t);
        let smooth = if t >= 1.0 {
            to[0]
        } else {
            from[0] + (to[0] - from[0]) * e
        };
        let radius = if t >= 1.0 {
            to[1]
        } else {
            from[1] + (to[1] - from[1]) * e
        };
        if self.params.corner_transition != smooth || self.params.radius != radius {
            self.params.corner_transition = smooth;
            self.params.radius = radius;
            self.rebuild_panel_curve();
        }
        if t >= 1.0 {
            self.geometry_tween = None;
        }
        self.write_uniforms();
        true
    }

    /// Map Wayland surface coordinates back into the unpadded panel space.
    pub fn panel_position(&self, x: f64, y: f64, dest: (i32, i32)) -> (f32, f32) {
        if self.canvas_height.is_some() {
            let h = self.visual_height.unwrap_or(self.context.logical.1 as f32);
            let center = [
                self.config.width as f32 * 0.5,
                self.pad_px as f32 + h * self.render_scale * 0.5,
            ];
            let [px, py] = scale::inverse_root(
                [x as f32, y as f32],
                dest,
                (self.config.width, self.config.height),
                center,
                self.transition_pose,
            );
            let sx = self.context.raster_scale()[0];
            let cx = self.context.logical.0 as f32 * 0.5;
            return (
                cx + ((px - self.pad_px as f32) / sx - cx) / self.presentation.scale[0].max(0.001),
                (py - self.pad_px as f32)
                    / self.render_scale
                    / self.presentation.scale[1].max(0.001),
            );
        }
        let [x, y] = self.context.surface_to_logical(
            [x as f32, y as f32],
            dest,
            self.pad_px,
            [self.presentation.scale[0], self.presentation.scale[1]],
        );
        (x, y)
    }

    /// Skip rebuilding the region during caret, scrolling and text-only redraws.
    pub fn blur_geometry_key(&self, destination: (i32, i32)) -> [u32; 10] {
        [
            self.context.logical.0,
            self.visual_height
                .map(f32::to_bits)
                .unwrap_or(self.context.logical.1),
            destination.0 as u32,
            destination.1 as u32,
            self.render_scale.to_bits(),
            self.transition_pose[0].to_bits(),
            self.transition_pose[1].to_bits(),
            self.params.radius.to_bits(),
            self.params.corner_transition.to_bits(),
            self.mode_stretch.to_bits() ^ (if self.mode_merging { 0x80000000 } else { 0 }),
        ]
    }

    /// Region is computed from the actual buffer geometry and viewport, not a
    /// second approximation of the requested design dimensions.
    pub fn blur_region(&self, destination: (i32, i32)) -> Vec<[i32; 4]> {
        let w = self.context.logical.0 as f32;
        let h = self.visual_height.unwrap_or(self.context.logical.1 as f32);
        if self.mode_merging && (self.mode_stretch < 0.99999 || h > BAR_H + 0.01) {
            let vx = destination.0 as f32 / self.config.width as f32;
            let vy = destination.1 as f32 / self.config.height as f32;
            let sx = self.context.raster_scale()[0] * vx;
            let sy = if self.visual_height.is_some() {
                self.render_scale * vy
            } else {
                self.context.raster_scale()[1] * vy
            };
            return mode_selector::merge_region(
                &self.curve,
                w,
                h,
                1.0 - self.mode_stretch,
                destination,
                (sx, sy),
                [self.pad_px as f32 * vx, self.pad_px as f32 * vy],
            );
        }
        if h <= BAR_H + 0.01 {
            let (dw, dh) = destination;
            if dw <= 0 || dh <= 0 {
                return Vec::new();
            }
            let (sx, sy, cy) = if self.visual_height.is_some() {
                let vx = dw as f32 / self.config.width as f32;
                let vy = dh as f32 / self.config.height as f32;
                (
                    self.context.raster_scale()[0] * vx * self.transition_pose[0],
                    self.render_scale * vy * self.transition_pose[1],
                    self.pad_px as f32 * vy + h * self.render_scale * vy * 0.5,
                )
            } else {
                let pad = self.context.logical_padding(self.pad_px);
                let vx = dw as f32 / (w + 2.0 * pad[0]);
                let vy = dh as f32 / (h + 2.0 * pad[1]);
                (
                    vx * self.transition_pose[0],
                    vy * self.transition_pose[1],
                    pad[1] * vy + h * 0.5 * vy * self.transition_pose[1],
                )
            };
            return mode_selector::region(
                &self.curve,
                w,
                self.mode_stretch,
                destination,
                (sx, sy),
                [dw as f32 * 0.5, cy],
            );
        }
        if let Some(h) = self.visual_height {
            let w = self.context.logical.0 as f32;
            let vx = destination.0 as f32 / self.config.width as f32;
            let vy = destination.1 as f32 / self.config.height as f32;
            let sx = self.context.raster_scale()[0] * vx * self.transition_pose[0];
            let sy = self.render_scale * vy * self.transition_pose[1];
            let center = [
                destination.0 as f32 * 0.5,
                self.pad_px as f32 * vy + h * self.render_scale * vy * 0.5,
            ];
            return self
                .curve
                .region_at((w, h), destination, (sx, sy), self.params.radius, center);
        }
        self.curve.region_padded_axes(
            (self.context.logical.0 as f32, self.context.logical.1 as f32),
            destination,
            (self.transition_pose[0], self.transition_pose[1]),
            self.params.radius,
            self.context.logical_padding(self.pad_px),
        )
    }

    /// Set the caret opacity (0..1) for the smooth blink.
    pub fn set_caret_alpha(&mut self, alpha: f32) {
        self.caret_alpha = alpha;
        self.write_uniforms();
    }

    /// Set the scrollbar thumb geometry (logical px); height <= 0 hides it.
    pub fn set_scrollbar(&mut self, top: f32, height: f32, track_top: f32) {
        self.scrollbar_top = top;
        self.scrollbar_height = height;
        if height <= 0.0 {
            self.scrollbar_hover = false;
        }
        self.sb_track_top = track_top;
        self.write_uniforms();
    }

    /// Hover affects only the existing analytic thumb, never glyphs or layout.
    pub fn set_scrollbar_hover(&mut self, hover: bool) -> bool {
        let hover = hover && self.scrollbar_height > 0.0;
        if self.scrollbar_hover == hover {
            return false;
        }
        self.scrollbar_hover = hover;
        self.write_uniforms();
        true
    }

    /// Set the highlighted row's top edge (logical px, already scroll-adjusted
    /// by the caller), or clear the highlight with `None`.
    pub fn set_selection(&mut self, sel_top: Option<f32>) {
        match sel_top {
            Some(top) => {
                self.sel_top = top;
                self.sel_height = ROW_H;
            }
            None => self.sel_height = 0.0,
        }
        self.write_uniforms();
    }

    /// Must run before the owner destroys the raw wl_surface.
    pub fn detach_surface(&mut self) {
        self.surface.take();
        self.root_effect.release();
        self.result_effect.release();
        self.cleanup_pending = true;
        self.destination = None;
    }

    /// Reuse GPU resources on a new Wayland surface. Reject incompatible
    /// adapters/formats instead of reusing pipelines with the wrong format.
    pub fn reattach_surface(
        &mut self,
        display_ptr: *mut c_void,
        surface_ptr: *mut c_void,
        config: SurfaceConfig,
    ) -> bool {
        let SurfaceConfig {
            size: (width, height),
            scale,
            params,
            continuous,
            canvas_height,
        } = config;
        if self.surface.is_some() || !scale.is_finite() || scale <= 0.0 || width == 0 || height == 0
        {
            return false;
        }
        let Ok(surface) = Self::create_surface(&self.instance, display_ptr, surface_ptr) else {
            return false;
        };
        let caps = surface.get_capabilities(&self.adapter);
        if !caps.formats.contains(&self.config.format)
            || !caps.alpha_modes.contains(&self.config.alpha_mode)
            || !caps.present_modes.contains(&wgpu::PresentMode::Fifo)
        {
            return false;
        }
        let context = RenderContext::new(width, height, scale, scale);
        let pad = physical(crate::geometry::SHADOW_PAD as u32, scale);
        let Some(w) = context.buffer.0.checked_add(pad.saturating_mul(2)) else {
            return false;
        };
        let canvas_height = canvas_height.map(|h| h.max(height));
        let backing = RenderContext::new(width, canvas_height.unwrap_or(height), scale, scale);
        let Some(h) = backing.buffer.1.checked_add(pad.saturating_mul(2)) else {
            return false;
        };
        let limit = self.device.limits().max_texture_dimension_2d;
        if w > limit || h > limit {
            return false;
        }
        // Reset all per-opening presentation; retain expensive font and GPU objects.
        let layout_changed = self.context.logical != context.logical;
        self.canvas_height = canvas_height;
        self.visual_height = canvas_height.map(|_| height as f32);
        self.params = params;
        self.continuous = continuous;
        self.geometry_tween = None;
        self.presentation = Presentation::default();
        self.transition_pose = [1.0, 1.0, 1.0, 0.0];
        self.context = context;
        self.panel_px = context.buffer;
        self.pad_px = pad;
        self.render_scale = scale;
        self.config.width = w;
        self.config.height = h;
        self.destination = None;
        // Shaping uses logical coordinates. A new surface or physical scale
        // requires fresh glyph placement, but the same text still has the
        // same layout. The setters check content and mode on every refresh.
        if layout_changed {
            self.row_shape_key = None;
            self.hint_shape_key = None;
            self.input_shape_key = None;
            self.chip_shape_key = None;
            self.ghost_shape_key = None;
            self.answer_shape_key = None;
            self.expr_shape_key = None;
        }
        self.icon_names_key = None;
        self.icon_bases.clear();
        self.icon_rows.clear();
        self.icon_glyphs.clear();
        self.own_icon_tiles = [[0; 4]; 2];
        self.glyphs_dirty = true;
        self.text_buffer
            .set_size(Some(width as f32), Some(height as f32));
        self.ghost_buffer
            .set_size(Some(width as f32), Some(height as f32));
        self.icon_anchor
            .set_size(Some(width as f32), Some(height as f32));
        self.chip_buffer
            .set_size(Some(width as f32), Some(height as f32));
        self.chip_width = 0.0;
        self.mode_pos = 0.0;
        self.mode_stretch = 0.0;
        self.mode_merging = false;
        self.mode_hover = None;
        self.scope_icon_blend = mode_selector::ScopeIconBlend::default();
        self.chip_text_left = CHIP_LEFT * scale;
        self.input_left = CHIP_LEFT * scale;
        self.input_scroll = 0.0;
        self.query_selection = None;
        self.query_line_w = 0.0;
        self.caret_offset = -0.9;
        self.inline_hint_key = None;
        self.inline_hint_calculator = false;
        self.copy_hover = 0.0;
        self.hover_top = 0.0;
        self.scrollbar_hover = false;
        self.rebuild_panel_curve();
        self.rebuild_mode_glyphs();
        self.write_uniforms();
        {
            crate::perf::surface_event("configure_reattach");
            let _swap = crate::perf::span(crate::perf::Stage::Swapchain);
            let scope = self.device.push_error_scope(wgpu::ErrorFilter::Validation);
            surface.configure(&self.device, &self.config);
            if let Some(error) = pollster::block_on(scope.pop()) {
                eprintln!("[gpu-lifetime] reattach validation: {error}");
                return false;
            }
        }
        self.surface = Some(surface);
        self.cleanup_pending = false;
        true
    }

    /// Once the last submission completes, wgpu can retire its resources
    /// even if the launcher stays hidden. Never wait for the GPU on the UI thread.
    pub fn poll_parked(&mut self) {
        if self.cleanup_pending {
            self.cleanup_pending = self
                .device
                .poll(wgpu::PollType::Poll)
                .is_ok_and(|status| !status.is_queue_empty());
        }
        self.collect_gpu_profile();
    }

    pub fn collect_gpu_profile(&mut self) {
        if let Some(p) = self.gpu_profile.as_mut() {
            p.collect(&self.device);
        }
    }

    fn acquire(&self, surface: &wgpu::Surface<'_>) -> Option<wgpu::CurrentSurfaceTexture> {
        let _acquire = crate::perf::span(crate::perf::Stage::Acquire);
        // wgpu 30 may report validation via an error scope, or panic before
        // locating a configured device. Recover only the observed acquisition
        // panic; unrelated panics retain their original diagnostics.
        let acquired = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            let scope = self.device.push_error_scope(wgpu::ErrorFilter::Validation);
            let frame = surface.get_current_texture();
            let error = pollster::block_on(scope.pop());
            (frame, error)
        }));
        let (frame, error) = match acquired {
            Ok(value) => value,
            Err(payload) => {
                let message = payload
                    .downcast_ref::<String>()
                    .map(String::as_str)
                    .or_else(|| payload.downcast_ref::<&str>().copied())
                    .unwrap_or("");
                if !message.contains("Surface is not configured for presentation") {
                    std::panic::resume_unwind(payload);
                }
                crate::perf::surface_event("unconfigured");
                eprintln!("[gpu-lifetime] unconfigured surface during acquisition");
                return None;
            }
        };
        if let Some(error) = error {
            crate::perf::surface_event("acquire_validation");
            eprintln!("[gpu-lifetime] surface acquisition validation: {error}");
            return None;
        }
        Some(frame)
    }

    pub(crate) fn render(
        &mut self,
        before_first_present: bool,
        before_present: impl FnOnce(),
    ) -> RenderOutcome {
        self.collect_gpu_profile();
        let Some(surface) = self.surface.as_ref() else {
            return RenderOutcome::SurfaceInvalid;
        };
        let Some(frame) = acquire_with_retry(
            || self.acquire(surface),
            || {
                crate::perf::surface_event("configure_outdated");
                if before_first_present {
                    crate::perf::surface_event("outdated_before_first_present");
                }
                let _swap = crate::perf::span(crate::perf::Stage::Swapchain);
                let scope = self.device.push_error_scope(wgpu::ErrorFilter::Validation);
                surface.configure(&self.device, &self.config);
                if let Some(error) = pollster::block_on(scope.pop()) {
                    eprintln!("[gpu-lifetime] surface reconfigure validation: {error}");
                    return false;
                }
                true
            },
        ) else {
            return RenderOutcome::SurfaceInvalid;
        };
        let frame = match frame {
            wgpu::CurrentSurfaceTexture::Success(t)
            | wgpu::CurrentSurfaceTexture::Suboptimal(t) => t,
            wgpu::CurrentSurfaceTexture::Outdated => {
                crate::perf::surface_event("outdated_deferred");
                return RenderOutcome::Retry;
            }
            wgpu::CurrentSurfaceTexture::Lost => {
                crate::perf::surface_event("lost");
                return RenderOutcome::SurfaceInvalid;
            }
            wgpu::CurrentSurfaceTexture::Timeout => {
                crate::perf::surface_event("retry_timeout");
                return RenderOutcome::Retry;
            }
            wgpu::CurrentSurfaceTexture::Occluded => {
                crate::perf::surface_event("retry_occluded");
                return RenderOutcome::Retry;
            }
            wgpu::CurrentSurfaceTexture::Validation => {
                crate::perf::surface_event("retry_validation");
                return RenderOutcome::Retry;
            }
        };

        {
            let _prepare = crate::perf::span(crate::perf::Stage::Prepare);
            self.draw_to(frame.texture.create_view(&Default::default()));
        }
        {
            before_present();
            let _present = crate::perf::span(crate::perf::Stage::Present);
            self.queue.present(frame);
        }
        RenderOutcome::Presented
    }

    fn draw_to(&mut self, view: wgpu::TextureView) {
        {
            let _uniforms = crate::perf::span(crate::perf::Stage::Uniforms);
            self.flush_uniforms();
        }

        let source_view = self.root_effect.prepare(
            &self.device,
            self.config.format,
            (self.config.width, self.config.height),
            self.transition_pose,
        );

        let result_alpha = self.row_alpha(0);
        let result_blur = if result_alpha > 0.0 && result_alpha < 1.0 {
            3.0 * (1.0 - result_alpha)
        } else {
            0.0
        };
        let result_view = self.result_effect.prepare(
            &self.device,
            self.config.format,
            (self.config.width, self.config.height),
            [1.0, 1.0, 1.0, result_blur],
        );
        let mut result_clip_bands = Vec::new();
        let glyphs = crate::perf::span(crate::perf::Stage::Glyphs);
        // During blur, prepare both batches and the matching contour each frame.
        if self.glyphs_dirty || result_view.is_some() {
            self.text_atlas.trim();
            self.viewport.update(
                &self.queue,
                Resolution {
                    width: self.panel_px.0,
                    height: self.panel_px.1,
                },
            );
            // Use the same embedded two-document SVG for the Clipboard scope and
            // copy actions. Position it at the shader's existing calculator button
            // center; keep the button background, hover and hit testing unchanged.
            let copy_glyph = if self.has_answer && self.hide_bar_divider > 0.5 {
                self.icon_id(icons::COPY_ICON).map(|base| {
                    let size = 22.425;
                    CustomGlyph {
                        id: IconCache::compose(base, self.presentation.opacity * self.row_alpha(0)),
                        left: self.context.logical.0 as f32 - 34.0 - size * 0.5,
                        top: RESULTS_TOP + 28.5 - self.scroll_offset - size * 0.5,
                        width: size,
                        height: size,
                        color: Some(Palette::color(self.params.palette.symbol, 255)),
                        snap_to_physical_pixel: true,
                        metadata: 0,
                    }
                })
            } else {
                None
            };
            let inline_hint = self.inline_hint_layout();
            let calc_header_glyph = if inline_hint[2] > 0.5 {
                self.icon_id("filetype:calc").map(|base| {
                    let size = 23.0;
                    CustomGlyph {
                        id: IconCache::compose(base, self.presentation.opacity),
                        left: self.context.logical.0 as f32 - 29.0 - size * 0.5,
                        top: 27.0 - size * 0.5,
                        width: size,
                        height: size,
                        color: None,
                        snap_to_physical_pixel: true,
                        metadata: 0,
                    }
                })
            } else {
                None
            };
            let icon_cache = self.icon_cache.borrow();
            // Results reach the lower outline. Only the curved corner portion
            // needs additional raster clip bands; the rest is one rectangle.
            // These particular legacy text anchors were tuned in physical pixels
            // at scale 1.2. Preserve that approved layout, then scale proportionally.
            // Use nominal scale, not the height-dependent rounded raster ratio:
            // otherwise glyph cache sizes and baselines can change every animation frame.
            let ctx = self.context;
            let reference_px = |v: f32| LogicalPx::from_reference_raster(v).raster(ctx);
            let scroll_shift = self.scroll_offset * self.render_scale;
            let section = self.browse_separator();
            let visible_h = self.visual_height.unwrap_or(ctx.logical.1 as f32);
            let sx = self.panel_px.0 as f32 / ctx.logical.0 as f32;
            let sy = if self.visual_height.is_some() {
                self.render_scale
            } else {
                self.panel_px.1 as f32 / ctx.logical.1 as f32
            };
            let rim = self.params.outline_width.max(0.0) + 0.25;
            let clip_bottom = ((visible_h - rim) * sy)
                .floor()
                .max(0.0)
                .min(self.panel_px.1 as f32) as i32;
            let clip_top =
                (((RESULTS_TOP - 1.0) * self.render_scale).ceil() as i32).min(clip_bottom);
            let clip_left = (12.0 * self.render_scale).ceil() as i32;
            let body_width = if self.mode_merging {
                mode_selector::merge_shape(ctx.logical.0 as f32, 1.0 - self.mode_stretch)[0]
            } else {
                ctx.logical.0 as f32
            };
            let clip_right = ((body_width * sx).floor() as i32 - clip_left).max(clip_left);
            let clip_bands = if self.merge_content_alpha() <= 0.0 {
                Vec::new()
            } else {
                self.curve.bottom_clip_bands(
                    body_width,
                    visible_h,
                    self.params.radius,
                    [sx, sy],
                    rim,
                    [clip_left, clip_top, clip_right, clip_bottom],
                )
            };
            let merge_input_right =
                self.mode_input_right(self.panel_px.0 as f32 / self.render_scale);
            let merge_alpha = self.merge_content_alpha();
            let (mut header_areas, result_areas) = {
                let row_top = reference_px(RESULTS_TOP + NAME_DY) - scroll_shift;
                let row_adv = ROW_H * self.render_scale; // physical per-row advance
                // Each visible row gets its own fractional baseline
                // correction. Do not round the row pitch (cumulative
                // drift) or change logical hit-test/scroll geometry.
                let aligned_top = |i: usize| {
                    let gap = row_gap_before(i, section) * self.render_scale;
                    let y = row_top + i as f32 * row_adv + gap;
                    row_top + gap + (y.round() - y)
                };
                let title_right = (self.panel_px.0 as f32 - 92.0 * self.render_scale) as i32;
                // Input scroll + clip: the query text shifts left by
                // `input_scroll` when long and is clipped to the input area
                // (between the chip and the mode buttons) so it never runs
                // under the buttons. The caret follows via `caret_base_x`.
                let q_left = self.input_left - self.input_scroll * self.render_scale;
                let q_bounds_left = self.input_left as i32;
                let input_right = (merge_input_right * self.render_scale) as i32;
                // Calculator answer/expression clip: stop before the copy
                // button on the card's right so big numbers don't overlap it,
                // and at the card's bottom edge so a low-sitting answer can't
                // poke out under the plate.
                let calc_right =
                    (self.panel_px.0 as i32 - reference_px(64.0).round() as i32).min(clip_right);
                let calc_bottom = (((RESULTS_TOP + 55.5 + self.calc_grow) * self.render_scale)
                    as i32)
                    .min(clip_bottom);
                // The answer sits below the (possibly wrapped) expression line.
                let calc_answer_top = RESULTS_TOP
                    + 40.0
                    + (self.expr_lines.saturating_sub(1)) as f32 * (CALC_EXPR_FONT + 3.0);
                // Spawn fade: scale every text alpha by the open-flourish
                // opacity (1.0 = solid). Colored icons fade via `compose`.
                let cf = self.presentation.opacity.clamp(0.0, 1.0);
                let fade =
                    |c: TextColor| TextColor::rgba(c.r(), c.g(), c.b(), (c.a() as f32 * cf) as u8);
                let palette = self.params.palette;
                let mut areas = GlyphBatch::new();
                let mut result_areas = GlyphBatch::new();
                // Single clean search glyph layer.
                areas.push(GlyphCommand::Text(TextLayer {
                    buffer: &self.text_buffer,
                    left: q_left,
                    top: reference_px(TEXT_TOP),
                    scale: self.render_scale,
                    bounds: TextBounds {
                        left: q_bounds_left,
                        top: 0,
                        right: input_right,
                        bottom: self.panel_px.1 as i32,
                    },
                    default_color: fade(self.text_color),
                }));
                // Inline `in:<dir>` completion, dim, right after the query.
                if inline_hint[1] > 0.0
                    && self
                        .ghost_shape_key
                        .as_deref()
                        .is_some_and(|s| !s.is_empty())
                {
                    areas.push(GlyphCommand::Text(TextLayer {
                        buffer: &self.ghost_buffer,
                        left: q_left + self.query_line_w * self.render_scale,
                        top: reference_px(TEXT_TOP),
                        scale: self.render_scale,
                        bounds: TextBounds {
                            left: q_bounds_left,
                            top: 0,
                            right: input_right,
                            bottom: self.panel_px.1 as i32,
                        },
                        default_color: fade(Palette::inline_plate_color(true)),
                    }));
                }
                if inline_hint[1] > 0.0 && self.inline_hint_key.is_some() {
                    areas.push(GlyphCommand::Text(TextLayer {
                        buffer: &self.inline_hint_buffer,
                        left: ((inline_hint[0] + inline_hint[3]) * self.render_scale).round(),
                        top: (TEXT_TOP * self.render_scale).round(),
                        scale: self.render_scale,
                        bounds: TextBounds {
                            left: 0,
                            top: 0,
                            right: input_right,
                            bottom: (BAR_H * self.render_scale) as i32,
                        },
                        default_color: fade(Palette::inline_plate_color(
                            self.inline_hint_calculator,
                        )),
                    }));
                }
                if let Some(ref glyph) = calc_header_glyph {
                    areas.push(GlyphCommand::Icon(IconLayer {
                        buffer: &self.icon_anchor,
                        left: 0.0,
                        top: 0.0,
                        scale: self.render_scale,
                        bounds: TextBounds {
                            left: 0,
                            top: 0,
                            right: self.panel_px.0 as i32,
                            bottom: (BAR_H * self.render_scale) as i32,
                        },
                        default_color: fade(TextColor::rgba(255, 255, 255, 255)),
                        glyphs: std::slice::from_ref(glyph),
                    }));
                }
                // Mode chip label (centered). Rendered twice with a small
                // horizontal offset to fake a heavier weight (only Inter-Bold
                // is bundled).
                areas.push(GlyphCommand::Text(TextLayer {
                    buffer: &self.chip_buffer,
                    left: self.chip_text_left + reference_px(0.7),
                    top: reference_px(CHIP_TOP),
                    scale: self.render_scale,
                    bounds: TextBounds {
                        left: 0,
                        top: 0,
                        right: self.panel_px.0 as i32,
                        bottom: self.panel_px.1 as i32,
                    },
                    default_color: fade(Palette::color(palette.foreground, 255)),
                }));
                areas.push(GlyphCommand::Text(TextLayer {
                    buffer: &self.chip_buffer,
                    left: self.chip_text_left,
                    top: reference_px(CHIP_TOP),
                    scale: self.render_scale,
                    bounds: TextBounds {
                        left: 0,
                        top: 0,
                        right: self.panel_px.0 as i32,
                        bottom: self.panel_px.1 as i32,
                    },
                    default_color: fade(Palette::color(palette.foreground, 255)),
                }));
                // Selected row's "↵ open": brightens (210→255) and slides up
                // to 2px right as the selection lift ramps in.
                result_areas.push(GlyphCommand::Text(TextLayer {
                    buffer: &self.sel_hint_buffer,
                    left: ((-25.0 + 2.0 * self.sel_grow) * self.render_scale).round(),
                    top: aligned_top(self.selected),
                    scale: self.render_scale,
                    bounds: TextBounds {
                        left: clip_left,
                        top: clip_top,
                        right: clip_right,
                        bottom: clip_bottom,
                    },
                    default_color: Palette::color(
                        palette.on_accent,
                        ((210.0 + 45.0 * self.sel_grow.clamp(0.0, 1.0))
                            * (reveal_alpha(self.reveal_t, self.selected) * merge_alpha))
                            as u8,
                    ),
                }));
                areas.push(GlyphCommand::Icon(IconLayer {
                    buffer: &self.icon_anchor,
                    left: 0.0,
                    top: 0.0,
                    scale: self.render_scale,
                    bounds: TextBounds {
                        left: 0,
                        top: 0,
                        right: self.panel_px.0 as i32,
                        bottom: self.panel_px.1 as i32,
                    },
                    default_color: fade(TextColor::rgba(255, 255, 255, 255)),
                    glyphs: &self.mode_glyphs,
                }));
                // Small "expr =" line above the answer (empty otherwise).
                result_areas.push(GlyphCommand::Text(TextLayer {
                    buffer: &self.calc_expr_buffer,
                    left: reference_px(CALC_LEFT),
                    top: reference_px(RESULTS_TOP + 22.0),
                    scale: self.render_scale,
                    bounds: TextBounds {
                        left: 0,
                        top: clip_top,
                        right: calc_right,
                        bottom: calc_bottom,
                    },
                    default_color: fade(Palette::color(
                        palette.secondary,
                        (255.0 * result_alpha) as u8,
                    )),
                }));
                // Big calculator answer over the first row (empty otherwise).
                result_areas.push(GlyphCommand::Text(TextLayer {
                    buffer: &self.answer_buffer,
                    left: reference_px(CALC_LEFT),
                    top: reference_px(calc_answer_top),
                    scale: self.render_scale,
                    bounds: TextBounds {
                        left: 0,
                        top: clip_top,
                        right: calc_right,
                        bottom: calc_bottom,
                    },
                    default_color: fade(Palette::color(
                        palette.foreground,
                        (255.0 * result_alpha) as u8,
                    )),
                }));
                // Copy glyph is part of the existing glyph batch.
                if let Some(ref glyph) = copy_glyph {
                    result_areas.push(GlyphCommand::Icon(IconLayer {
                        buffer: &self.icon_anchor,
                        left: 0.0,
                        top: 0.0,
                        scale: self.render_scale,
                        bounds: TextBounds {
                            left: clip_left,
                            top: clip_top,
                            right: clip_right,
                            bottom: clip_bottom,
                        },
                        default_color: fade(TextColor::rgba(255, 255, 255, 255)),
                        glyphs: std::slice::from_ref(glyph),
                    }));
                }
                // Row icons (custom glyphs), anchored at (0,0) so the glyph
                // positions set in set_results() are absolute; top-clipped.
                result_areas.push(GlyphCommand::Icon(IconLayer {
                    buffer: &self.icon_anchor,
                    left: 0.0,
                    top: 0.0,
                    scale: self.render_scale,
                    bounds: TextBounds {
                        left: clip_left,
                        top: clip_top,
                        right: clip_right,
                        bottom: clip_bottom,
                    },
                    default_color: fade(TextColor::rgba(255, 255, 255, 255)),
                    glyphs: &self.icon_glyphs,
                }));

                // Per-row title + hint areas, each faded by its own reveal
                // alpha so the list appears one row at a time. (Icons fade
                // via their glyph id; tiles + selection fade in the shader.)
                for i in 0..self.n_rows {
                    let a = reveal_alpha(self.reveal_t, i) * merge_alpha;
                    let band_start = RESULTS_TOP * self.render_scale - scroll_shift
                        + i as f32 * row_adv
                        + row_gap_before(i, section) * self.render_scale;
                    let band_bot = ((band_start + row_adv).ceil() as i32).min(clip_bottom);
                    let top = (band_start.floor() as i32).max(clip_top);
                    let detailed = self
                        .row_shape_key
                        .as_ref()
                        .and_then(|key| key.subtitles.get(i))
                        .is_some_and(|s| !s.is_empty())
                        && self.row_count > 0.0;
                    if top >= band_bot {
                        continue;
                    }
                    result_areas.push(GlyphCommand::Text(TextLayer {
                        buffer: &self.results_buffer,
                        left: reference_px(self.results_left).round(),
                        top: aligned_top(i)
                            - if detailed {
                                (7.5 * self.render_scale).round()
                            } else {
                                0.0
                            },
                        scale: self.render_scale,
                        bounds: TextBounds {
                            left: clip_left,
                            top,
                            right: title_right.min(clip_right).max(clip_left),
                            bottom: band_bot,
                        },
                        default_color: Palette::color(
                            if i == self.selected
                                && self.row_count > 0.0
                                && !(self.has_answer && i == 0)
                            {
                                palette.on_accent
                            } else {
                                palette.foreground
                            },
                            (255.0 * a) as u8,
                        ),
                    }));
                    if detailed {
                        result_areas.push(GlyphCommand::Text(TextLayer {
                            buffer: &self.subs_buffer,
                            left: reference_px(self.results_left).round(),
                            top: aligned_top(i) + (9.0 * self.render_scale).round(),
                            scale: self.render_scale,
                            bounds: TextBounds {
                                left: clip_left,
                                top,
                                right: title_right.min(clip_right).max(clip_left),
                                bottom: band_bot,
                            },
                            default_color: Palette::color(
                                if i == self.selected {
                                    palette.on_accent
                                } else {
                                    palette.secondary
                                },
                                ((if i == self.selected { 255.0 } else { 245.0 }) * a) as u8,
                            ),
                        }));
                    }
                    result_areas.push(GlyphCommand::Text(TextLayer {
                        buffer: &self.hint_buffer,
                        left: (-25.0 * self.render_scale).round(),
                        top: aligned_top(i),
                        scale: self.render_scale,
                        bounds: TextBounds {
                            left: clip_left,
                            top,
                            right: clip_right,
                            bottom: band_bot,
                        },
                        default_color: Palette::color(
                            if i == self.selected
                                && self.row_count > 0.0
                                && !(self.has_answer && i == 0)
                            {
                                palette.on_accent
                            } else {
                                palette.secondary
                            },
                            (240.0 * a) as u8,
                        ),
                    }));
                }
                (
                    areas.into_areas(),
                    result_areas.into_areas_with_result_clip(clip_top, &clip_bands),
                )
            };
            if result_view.is_some() {
                self.result_renderer
                    .prepare_with_custom(
                        &self.device,
                        &self.queue,
                        &mut self.font_system,
                        &mut self.text_atlas,
                        &self.viewport,
                        result_areas,
                        &mut self.swash_cache,
                        |req| icon_cache.rasterize(req),
                    )
                    .expect("result text prepare failed");
                result_clip_bands = clip_bands;
            } else {
                header_areas.extend(result_areas);
            }
            self.text_renderer
                .prepare_with_custom(
                    &self.device,
                    &self.queue,
                    &mut self.font_system,
                    &mut self.text_atlas,
                    &self.viewport,
                    header_areas,
                    &mut self.swash_cache,
                    |req| icon_cache.rasterize(req),
                )
                .expect("text prepare failed");
            self.glyphs_dirty = false;
        }
        drop(glyphs);
        let encode = crate::perf::span(crate::perf::Stage::Encode);
        let draw_mode_symbols = self.mode_symbols.prepare(
            &self.queue,
            self.context,
            mode_symbols::ModePaint {
                stretch: self.mode_stretch,
                merging: self.mode_merging,
                selected: self.mode_pos,
                hover: self.mode_hover,
                symbol: self.params.palette.symbol,
                opacity: self.presentation.opacity,
            },
        );

        let mut encoder = self
            .device
            .create_command_encoder(&wgpu::CommandEncoderDescriptor {
                label: Some("glass encoder"),
            });

        let gpu_slot = self
            .gpu_profile
            .as_mut()
            .filter(|_| self.surface.is_some())
            .and_then(|p| p.begin(source_view.is_some()));
        if let (Some(p), Some(i)) = (&self.gpu_profile, gpu_slot) {
            p.stamp(&mut encoder, i, 0);
        }
        {
            let mut pass = begin_color_pass(
                &mut encoder,
                source_view.as_ref().unwrap_or(&view),
                wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT),
                "glass pass",
            );
            // The analytic launcher shader is still a single background command.
            // Keep glyphs batched above it in the same render pass.
            let placement = RasterPlacement::panel(self.panel_px, self.pad_px);
            for kind in LAUNCHER_PASSES {
                match kind {
                    PassKind::Analytic => {
                        if let Some(h) = self.visual_height {
                            let bottom = scale::canvas_paint_height(
                                h,
                                self.render_scale,
                                self.pad_px,
                                self.config.height,
                            );
                            pass.set_scissor_rect(0, 0, self.config.width, bottom);
                        }
                        pass.set_pipeline(&self.pipeline);
                        pass.set_bind_group(0, &self.bind_group, &[]);
                        pass.draw(0..3, 0..1);
                    }
                    PassKind::Glyphs => {
                        placement.apply(&mut pass);
                        self.text_renderer
                            .render(&self.text_atlas, &self.viewport, &mut pass)
                            .expect("text render failed");
                        if draw_mode_symbols {
                            self.mode_symbols.draw(&mut pass);
                        }
                    }
                }
            }
        }

        if let Some(result_view) = result_view.as_ref() {
            {
                let mut pass = begin_color_pass(
                    &mut encoder,
                    result_view,
                    wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT),
                    "result glyph isolation",
                );
                RasterPlacement::panel(self.panel_px, self.pad_px).apply(&mut pass);
                self.result_renderer
                    .render(&self.text_atlas, &self.viewport, &mut pass)
                    .expect("result text render failed");
            }
            self.result_effect.encode_overlay(
                composition::CompositeTarget {
                    queue: &self.queue,
                    encoder: &mut encoder,
                    destination: source_view.as_ref().unwrap_or(&view),
                    scale: self.render_scale,
                    size: (self.config.width, self.config.height),
                },
                result_blur,
                self.pad_px,
                &result_clip_bands,
            );
        }
        if let (Some(p), Some(i)) = (&self.gpu_profile, gpu_slot) {
            p.stamp(&mut encoder, i, 1);
        }
        if source_view.is_some() {
            if let (Some(p), Some(i)) = (&self.gpu_profile, gpu_slot) {
                p.stamp(&mut encoder, i, 2);
            }
            let center_y = self.pad_px as f32
                + self
                    .visual_height
                    .map(|h| h * self.render_scale)
                    .unwrap_or(self.panel_px.1 as f32)
                    * 0.5;
            let paint_bottom = self.visual_height.map(|h| {
                scale::canvas_paint_height(h, self.render_scale, self.pad_px, self.config.height)
            });
            self.root_effect.encode(
                composition::CompositeTarget {
                    queue: &self.queue,
                    encoder: &mut encoder,
                    destination: &view,
                    scale: self.render_scale,
                    size: (self.config.width, self.config.height),
                },
                self.transition_pose,
                [self.config.width as f32 * 0.5, center_y],
                paint_bottom,
            );
        }
        if let (Some(p), Some(i)) = (&self.gpu_profile, gpu_slot) {
            if source_view.is_some() {
                p.stamp(&mut encoder, i, 3);
            }
            p.resolve(&mut encoder, i);
        }
        let commands = encoder.finish();
        drop(encode);
        {
            let _submit = crate::perf::span(crate::perf::Stage::Submit);
            self.queue.submit(Some(commands));
        }
        if let (Some(p), Some(i)) = (&mut self.gpu_profile, gpu_slot) {
            p.submitted(i);
        }
    }
}
