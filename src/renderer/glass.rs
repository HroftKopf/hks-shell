//! Glass parameters, scene sampling and the WGSL uniform layout.

use super::layers::{GlassLayer, ShapeLayer};
use super::resources::CurveCache;
use super::scale::RenderContext;
use super::scene::{
    CalculatorPaint, Presentation, ResultsPaint, Scene, SearchPaint, SelectionPaint,
};
use super::theme::Palette;
use super::{
    BAR_H, OwnIconTiles, RESULTS_TOP, REVEAL_IDLE, Renderer, SECTION_GAP, mode_selector,
    scrollbar_track_bottom,
};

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
pub(super) struct Uniforms {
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

impl Uniforms {
    pub(super) fn initial(
        params: &GlassParams,
        context: RenderContext,
        curve: &crate::geometry::Curve,
        continuous: bool,
        pad_px: u32,
        inner_curves: &mut CurveCache,
    ) -> Self {
        Self::new(
            params,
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
                curve,
                continuous,
                pad_px,
                destination: None,
                visual_height: None,
            },
            inner_curves,
        )
    }
}

impl Renderer {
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

    pub(super) fn write_uniforms(&self) {
        self.uniforms_dirty.set(true);
    }

    pub(super) fn flush_uniforms(&self) {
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
}
