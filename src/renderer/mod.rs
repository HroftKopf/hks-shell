//! Launcher renderer, shared scale and scene composition modules.
//! Pipeline creation and frame submission live in pipeline and draw.
//! Standalone windows use the group renderer and the same Wayland binding.

use glyphon::{
    Buffer, Color as TextColor, CustomGlyph, FontSystem, SwashCache, TextAtlas, TextRenderer,
    Viewport,
};
use resources::CurveCache;
use scale::RenderContext;
use scene::Presentation;
use std::cell::RefCell;
use std::rc::Rc;

pub use glass::GlassParams;
mod backdrop;
mod composition;
mod draw;
mod glass;
mod glyphs;
#[cfg(full_shell)]
pub(crate) mod groups;
#[cfg(full_shell)]
pub(crate) mod hierarchy;
mod icons;
mod layers;
#[cfg(full_shell)]
pub(crate) mod layout;
pub(crate) mod mode_selector;
#[cfg(full_shell)]
pub(crate) mod panels;
mod pipeline;
mod resources;
mod results;
pub(crate) mod scale;
mod scene;
#[cfg(full_shell)]
mod scene_text;
mod surface;
mod symbols;
mod text;
pub(crate) mod theme;

mod gpu_profile;
mod mode_symbols;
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

/// Presentation errors are distinct from a normal skipped frame.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum RenderOutcome {
    Presented,
    Retry,
    SurfaceInvalid,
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

    buffers: GlyphBuffers,
    /// Logical width of the current query text, so the ghost starts at its end.
    query_line_w: f32,
    text_color: TextColor,
    /// Animated highlight position (fractional segment index) and horizontal
    /// stretch (px) for the liquid move between segments.
    mode_pos: f32,
    mode_stretch: f32,
    mode_merging: bool,
    mode_hover: Option<usize>,
    scope_icon_blend: mode_selector::ScopeIconBlend,
    inline_hint_key: Option<String>,
    inline_hint_calculator: bool,
    has_answer: bool,
    has_calc_expr: bool,
    chip_width: f32,
    chip_text_left: f32,
    input_left: f32,

    /// Cache from icon name to its glyph id. `None` records a *miss* so a
    /// failing freedesktop lookup (which scans every theme dir) runs once, not
    /// on every refresh — this is the difference between smooth and ~180ms/frame.
    /// Shared, persistent icon cache (lives in `App`, survives open/close).
    icon_cache: Rc<RefCell<IconCache>>,
}

// The prepared batches borrow only these buffers, leaving the GPU atlas,
// renderers and font system available for mutable access.
struct GlyphBuffers {
    text_buffer: Buffer,
    /// Completion suffix, shaped at the same size and weight as the query.
    ghost_buffer: Buffer,
    results_buffer: Buffer,
    subs_buffer: Buffer,
    icon_anchor: Buffer,
    /// Mode-selector icons (Apps/Files/Clipboard), positioned in set_mode_geometry.
    mode_glyphs: Vec<CustomGlyph>,
    /// Big calculator answer drawn over the first result row (empty = none).
    answer_buffer: Buffer,
    inline_hint_buffer: Buffer,
    /// Small "expr =" line drawn above the big answer (empty = none).
    calc_expr_buffer: Buffer,
    /// Mode chip (scope label before the input) + derived input position.
    chip_buffer: Buffer,
    /// Right-aligned per-row hints ("apps" / "image" / …) for non-selected rows.
    hint_buffer: Buffer,
    /// Same layout as `hint_buffer` but only the selected row's "↵ open" — its
    /// own buffer so it can be brighter and nudged 1px right.
    sel_hint_buffer: Buffer,
    icon_glyphs: Vec<CustomGlyph>,
}
