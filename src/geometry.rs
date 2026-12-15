//! One outline for the GPU material and compositor blur. Based on the
//! approved Spotlight HTML: symmetric curvature ramps with a true circular
//! middle arc. Normalize isotropically, preserving the configured arc radius.
pub(crate) mod smoothing;
pub const PLANES: usize = 128;
/// Transparent margin for client-side shadow, in logical pixels.
// Dynamic shadow: 3.25 * maximum sigma (25) + maximum offset (7) < 96.
pub const SHADOW_PAD: i32 = 96;
pub const MAX_SHADOW_SIGMA: f32 = 25.0;
pub const MAX_SHADOW_OFFSET: f32 = 7.0;
const STEPS: usize = 512;

#[derive(Clone)]
pub struct Curve {
    pub span: f32,
    // Vertical corner extent per unit of actual circular arc radius.
    extent_per_radius: f32,
    // Vertical corner extent including the side ramp.
    corner_extent: f32,
    // Unit outward normal (x, y), support distance, padding.
    pub planes: [[f32; 4]; PLANES],
}

const DEFAULT_CORNER_RADIUS: f32 = COMPACT_HEIGHT * 0.5;
// Shared logical height, with a 0.5px inset on both sides.
pub const COMPACT_HEIGHT: f32 = 54.0;
const COMPACT_EXTENT: f32 = COMPACT_HEIGHT * 0.5;

/// Smoothly scale the approved compact shadow from actual displayed area.
/// Inputs are logical pixels, excluding the transparent shadow margin.
/// Returns opacity, Gaussian sigma, and downward offset.
pub fn shadow_profile(width: f32, height: f32, opacity: f32, sigma: f32, offset: f32) -> [f32; 3] {
    let area_scale = ((width.max(1.0) * height.max(1.0)) / (580.0 * COMPACT_HEIGHT)).sqrt();
    let t = ((area_scale - 1.0) / 2.2).clamp(0.0, 1.0);
    let ease = t * t * (3.0 - 2.0 * t);
    let opacity = if opacity.is_finite() {
        opacity.clamp(0.0, 1.0)
    } else {
        0.16
    };
    let sigma = if sigma.is_finite() {
        sigma.clamp(1.0, 18.0)
    } else {
        14.0
    };
    let offset = if offset.is_finite() {
        offset.clamp(0.0, 5.0)
    } else {
        4.0
    };
    // Retain the compact look as the panel grows: only a modest
    // increase in softness and offset, not a long bottom-heavy halo.
    [
        opacity * (1.0 - 0.18 * ease),
        (sigma + 2.5 * ease).min(MAX_SHADOW_SIGMA),
        (offset + 0.5 * ease).min(MAX_SHADOW_OFFSET),
    ]
}

impl Curve {
    fn smoothing(s: f32) -> f64 {
        f64::from(if s.is_finite() {
            s.clamp(0.0, 1.0)
        } else {
            1.0
        })
    }

    /// One symmetric Spotlight corner for every panel height. Radius now
    /// means total corner extent, including the curvature transitions.
    #[cfg(test)]
    pub fn fixed(smoothing: f32, radius: f32) -> Self {
        Self::fixed_at_scale(smoothing, radius, 1.0)
    }

    #[cfg(test)]
    pub fn fixed_at_scale(smoothing: f32, radius: f32, _render_scale: f32) -> Self {
        Self::for_height(smoothing, radius, COMPACT_HEIGHT)
    }

    /// Same horizontal curvature ramp and circular radius at every height.
    /// The vertical ramp uses the identical smoothstep curvature law, with
    /// its length growing only as the straight side becomes available.
    pub fn for_height(smoothing: f32, radius: f32, height: f32) -> Self {
        let f = 0.45 * Self::smoothing(smoothing);
        let compact_half = COMPACT_HEIGHT * 0.5;
        let nominal = if radius.is_finite() {
            radius
        } else {
            DEFAULT_CORNER_RADIUS
        };
        let extent = nominal.clamp(0.5, COMPACT_EXTENT).min(compact_half);
        let available = (height * 0.5 - compact_half).max(0.0);
        let mut base = Self::integrate(f, 0.0);
        base.corner_extent = extent;
        if f == 0.0 || available <= 0.0 {
            return base;
        }
        let r = f64::from(extent) / f64::from(base.extent_per_radius);
        let horizontal = std::f64::consts::FRAC_PI_2 * f / (1.0 - f * 0.5);
        // All lengths below are expressed in units of the true arc radius.
        // Match horizontal and vertical ramp lengths at full expansion.
        // Reserve a little extra side length for the ramp. The old hard min
        // changed its slope midway through the transition. A C2 envelope
        // approaches the same full corner with zero velocity at both ends.
        let budget = (r * horizontal).max(1e-9);
        let t = (f64::from(available) / (1.5 * budget)).clamp(0.0, 1.0);
        let eased = t * t * t * (10.0 + t * (-15.0 + 6.0 * t));
        let vertical = smoothing::fit_length(horizontal * eased, f64::from(available) / r);
        if vertical < 1e-8 {
            return base;
        }
        // Both normal panels and sampled morph profiles use these same
        // curvature ramps. The short side is independently constrained.
        let (f, g) = smoothing::quarter_fractions(1.0, horizontal, vertical);
        let mut curve = Self::integrate(f, g);
        curve.corner_extent = (r * f64::from(curve.extent_per_radius)) as f32;
        // The vertical extension is bounded by the vertical ramp length,
        // which is no greater than the available side length.
        curve
    }

    /// General rectangle: each curvature ramp gets its own straight-edge
    /// budget. A capsule still smooths the long sides; a circle has no flats
    /// and therefore no transition. Radius is the nominal circular radius.
    pub fn for_rect(strength: f32, radius: f32, width: f32, height: f32) -> Self {
        let hw = (width * 0.5).max(0.001);
        let hh = (height * 0.5).max(0.001);
        let r = radius.max(0.001).min(hw).min(hh);
        let f = 0.45 * Self::smoothing(strength);
        let target = f64::from(r) * std::f64::consts::FRAC_PI_2 * f / (1.0 - f * 0.5);
        let a = smoothing::fit_length(target, f64::from(hw - r));
        let b = smoothing::fit_length(target, f64::from(hh - r));
        let (f, g) = smoothing::quarter_fractions(f64::from(r), a, b);
        let mut curve = Self::integrate(f, g);
        curve.corner_extent = (r * curve.extent_per_radius).min(hh).min(hw / curve.span);
        curve
    }

    /// Exact requested bounds, without the launcher-specific half-pixel inset.
    pub fn rect_panel(&self, width: f32, height: f32) -> (f32, f32, f32) {
        let hw = (width * 0.5).max(0.001);
        let hh = (height * 0.5).max(0.001);
        (hw, hh, self.corner_extent.min(hh).min(hw / self.span))
    }

    fn sample(f: f64, g: f64) -> ([[f64; 2]; PLANES + 1], f64, f64) {
        let mut points = [[0.0_f64; 2]; PLANES + 1];
        let (mut x, mut y) = (0.0, 0.0);
        for i in 0..STEPS {
            let t = (i as f64 + 0.5) / STEPS as f64;
            let area = if t < f {
                let z = t / f;
                f * smoothing::ramp_integral(z)
            } else if g > 0.0 && t > 1.0 - g {
                let z = (1.0 - t) / g;
                1.0 - (f + g) / 2.0 - g * smoothing::ramp_integral(z)
            } else {
                t - f / 2.0
            };
            let a = std::f64::consts::FRAC_PI_2 * area / (1.0 - (f + g) / 2.0);
            x += a.cos() / STEPS as f64;
            y += a.sin() / STEPS as f64;
            if (i + 1) % (STEPS / PLANES) == 0 {
                points[(i + 1) / (STEPS / PLANES)] = [x, y];
            }
        }
        (points, x, y)
    }

    fn integrate(f: f64, g: f64) -> Self {
        let (mut points, x, y) = Self::sample(f, g);
        for p in &mut points {
            p[0] /= y;
            p[1] /= y;
        }
        Self::from_points(
            &points,
            x / y,
            y * std::f64::consts::FRAC_PI_2 / (1.0 - (f + g) / 2.0),
        )
    }

    fn from_points(points: &[[f64; 2]; PLANES + 1], span: f64, extent_per_radius: f64) -> Self {
        let mut planes = [[0.0; 4]; PLANES];
        for i in 0..PLANES {
            let a = [points[i][0], 1.0 - points[i][1]];
            let b = [points[i + 1][0], 1.0 - points[i + 1][1]];
            let dx = b[0] - a[0];
            let dy = b[1] - a[1];
            let len = dx.hypot(dy);
            let nx = -dy / len;
            let ny = dx / len;
            planes[i] = [nx as f32, ny as f32, (nx * a[0] + ny * a[1]) as f32, 0.0];
        }
        Self {
            span: span as f32,
            extent_per_radius: extent_per_radius as f32,
            corner_extent: 0.0,
            planes,
        }
    }

    /// Preserve the actual arc radius; defensively fit undersized surfaces.
    pub fn panel(&self, width: f32, height: f32, _radius: f32) -> (f32, f32, f32) {
        let hw = (width * 0.5 - 0.5).max(0.5);
        let hh = (height * 0.5).max(0.5);
        let r = self.corner_extent.min(hh).min(hw / self.span);
        (hw, hh, r)
    }

    /// Evaluate the SAME convex contour as the shader, as a signed
    /// squared-height profile. This is the inverse of extent(): instead
    /// of solving each support plane for x, solve it for y.
    /// Use the nominal bounds (no legacy half-pixel inset) if requested.
    pub(crate) fn horizontal_section(&self, width: f32, height: f32) -> HorizontalSection<'_> {
        let (hw, hh, r) = self.panel(width, height, 0.0);
        HorizontalSection {
            curve: self,
            center: width * 0.5,
            hw,
            hh,
            r,
        }
    }

    /// Rightmost extent at an absolute y from panel centre. Intersect the same
    /// support half-planes used in WGSL, not an independent ellipse.
    fn extent(&self, hw: f32, hh: f32, r: f32, y: f32) -> f32 {
        if y > hh {
            return 0.0;
        }
        let qy = y - (hh - r);
        if qy <= 0.0 {
            return hw;
        }
        let mut x = self.span * r;
        for &[nx, ny, b, _] in &self.planes {
            if nx > 1e-8 {
                x = x.min((b * r - ny * qy) / nx);
            }
        }
        (hw - self.span * r + x).clamp(0.0, hw)
    }

    /// Disjoint raster-space bands inside the lower contour. Straight
    /// interior coalesces into one rectangle; only the corner is stepped.
    /// The inward rim protects the antialiased outer outline.
    pub(crate) fn bottom_clip_bands(
        &self,
        width: f32,
        height: f32,
        radius: f32,
        [sx, sy]: [f32; 2],
        rim: f32,
        bounds: [i32; 4],
    ) -> Vec<[i32; 4]> {
        let [left, top, right, bottom] = bounds;
        if top >= bottom || left >= right {
            return Vec::new();
        }
        let (hw, hh, r) = self.panel(width, height, radius);
        let straight = ((height - r - rim) * sy).floor() as i32;
        let mut bands: Vec<[i32; 4]> = Vec::new();
        let start = straight.clamp(top, bottom);
        if start > top {
            bands.push([left, top, right, start]);
        }
        for y in start..bottom {
            // Use the entire pixel's lower edge, with inward padding.
            let yy = ((y + 1) as f32 / sy + rim - hh).max(0.0);
            let e = self.extent(hw, hh, r, yy);
            let l = left.max(((width * 0.5 - e + rim) * sx).ceil() as i32);
            let rr = right.min(((width * 0.5 + e - rim) * sx).floor() as i32);
            if l >= rr {
                continue;
            }
            if let Some(last) = bands.last_mut()
                && last[0] == l
                && last[2] == rr
                && last[3] == y
            {
                last[3] = y + 1;
                continue;
            }
            bands.push([l, y, rr, y + 1]);
        }
        bands
    }

    /// Surface-local integer rectangles, conservatively INSIDE the outline.
    /// Adjacent equal-width scanlines are coalesced. The viewport and intro
    /// transform are accounted for before rasterization.
    #[cfg(test)]
    pub fn region(
        &self,
        design: (f32, f32),
        dest: (i32, i32),
        scale: (f32, f32),
        radius: f32,
    ) -> Vec<[i32; 4]> {
        self.region_padded(design, dest, scale, radius, 0.0)
    }

    /// Same shape in a surface with a transparent shadow margin. `pad` is
    /// the actual physical padding converted back to design coordinates.
    #[cfg(test)]
    pub fn region_padded(
        &self,
        design: (f32, f32),
        dest: (i32, i32),
        scale: (f32, f32),
        radius: f32,
        pad: f32,
    ) -> Vec<[i32; 4]> {
        self.region_padded_axes(design, dest, scale, radius, [pad, pad])
    }

    /// Convert independently rounded raster margins back to logical space.
    pub fn region_padded_axes(
        &self,
        design: (f32, f32),
        dest: (i32, i32),
        scale: (f32, f32),
        radius: f32,
        pad: [f32; 2],
    ) -> Vec<[i32; 4]> {
        let (w, h) = design;
        let (dw, dh) = dest;
        if dw <= 0 || dh <= 0 || w <= 0.0 || h <= 0.0 {
            return Vec::new();
        }
        let viewport_x = dw as f32 / (w + 2.0 * pad[0]);
        let viewport_y = dh as f32 / (h + 2.0 * pad[1]);
        let sx = scale.0 * viewport_x;
        let sy = scale.1 * viewport_y;
        let cx = dw as f32 * 0.5;
        let cy = pad[1] * viewport_y + h * 0.5 * sy;
        self.region_at(design, dest, (sx, sy), radius, [cx, cy])
    }
    /// A logical outline placed inside an independently sized surface.
    pub fn region_at(
        &self,
        design: (f32, f32),
        dest: (i32, i32),
        scale: (f32, f32),
        radius: f32,
        center: [f32; 2],
    ) -> Vec<[i32; 4]> {
        let (w, h) = design;
        if ![w, h].into_iter().all(|v| v.is_finite() && v > 0.0) {
            return Vec::new();
        }
        self.raster_region(self.panel(w, h, radius), dest, scale, center)
    }

    /// Match the exact bounds used by PanelUniform for a full-surface mask.
    #[cfg(not(feature = "launcher-only"))]
    pub(crate) fn rect_region(&self, [w, h]: [u32; 2]) -> Vec<[i32; 4]> {
        let bounds = self.rect_panel(w as f32, h as f32);
        self.raster_region(
            bounds,
            (w as i32, h as i32),
            (1.0, 1.0),
            [bounds.0, bounds.1],
        )
    }

    fn raster_region(
        &self,
        (hw, hh, r): (f32, f32, f32),
        (dw, dh): (i32, i32),
        (sx, sy): (f32, f32),
        center: [f32; 2],
    ) -> Vec<[i32; 4]> {
        if dw <= 0
            || dh <= 0
            || ![sx, sy].into_iter().all(|v| v.is_finite() && v > 0.0)
            || !center.into_iter().all(f32::is_finite)
        {
            return Vec::new();
        }
        let [cx, cy] = center;
        let mut out: Vec<[i32; 4]> = Vec::new();
        let start = (cy - hh * sy).floor().max(0.0) as i32;
        let end = (cy + hh * sy).ceil().min(dh as f32) as i32;
        for row in start..end {
            let y = ((row as f32 - cy).abs().max((row as f32 + 1.0 - cy).abs())) / sy;
            if y > hh {
                continue;
            }
            let x = self.extent(hw, hh, r, y) * sx;
            let left = (cx - x).ceil().max(0.0) as i32;
            let right = (cx + x).floor().min(dw as f32) as i32;
            if right <= left {
                continue;
            }
            if let Some(last) = out.last_mut()
                && last[0] == left
                && last[2] == right - left
                && last[1] + last[3] == row
            {
                last[3] += 1;
            } else {
                out.push([left, row, right - left, 1]);
            }
        }
        out
    }
}

/// Shared profile adapter for any symmetric continuous-corner panel.
/// Its geometry is independent of raster density and can feed a shader,
/// hit mask, or another contour operation.
pub(crate) struct HorizontalSection<'a> {
    curve: &'a Curve,
    center: f32,
    hw: f32,
    hh: f32,
    r: f32,
}
impl HorizontalSection<'_> {
    pub(crate) fn right(&self) -> f32 {
        self.center + self.hw
    }
    pub(crate) fn shoulder(&self) -> f32 {
        self.right() - self.curve.span * self.r
    }
    pub(crate) fn field(&self, x: f32) -> f32 {
        let px = (x - self.center).abs();
        if px >= self.hw {
            return -2.0 * self.hh * (px - self.hw);
        }
        let qx = px - self.hw + self.curve.span * self.r;
        if qx <= 0.0 {
            return self.hh * self.hh;
        }
        let mut qy = self.r;
        for &[nx, ny, b, _] in &self.curve.planes {
            if ny > 1e-8 {
                qy = qy.min((b * self.r - nx * qx) / ny);
            }
        }
        let y = (self.hh - self.r + qy.max(0.0)).clamp(0.0, self.hh);
        y * y
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn universal_curves_fit_and_adapt_each_axis() {
        for (w, h, r) in [
            (556.0, 48.0, 20.5),
            (556.0, 54.0, 23.5),
            (34.0, 34.0, 12.0),
            (1.8, 22.6, 0.9),
            (3.0, 100.0, 1.5),
            (5.0, 15.0, 2.5),
        ] {
            let c = Curve::for_rect(1.0, r, w, h);
            let (hw, hh, e) = c.rect_panel(w, h);
            assert!(e > 0.0 && e <= hh + 1e-5 && e * c.span <= hw + 1e-5);
            assert!(c.planes.iter().flatten().all(|v| v.is_finite()));
        }
        let wide = Curve::for_rect(1.0, 27.0, 580.0, 54.0);
        let tall = Curve::for_rect(1.0, 27.0, 54.0, 580.0);
        assert!(wide.span > 1.0 && tall.span < 1.0);
        let circle = Curve::for_rect(1.0, 27.0, 54.0, 54.0);
        assert!((circle.span - 1.0).abs() < 1e-5);
        assert!((circle.corner_extent - 27.0).abs() < 1e-4);
        let plain = Curve::for_rect(0.0, 12.0, 34.0, 34.0);
        assert!((plain.corner_extent - 12.0).abs() < 1e-4);
    }
    #[test]
    fn horizontal_section_matches_panel_support_planes() {
        for strength in [0.0, 0.56, 1.0] {
            let c = Curve::for_height(strength, 27.0, 54.0);
            let section = c.horizontal_section(580.0, 54.0);
            let (hw, hh, r) = c.panel(580.0, 54.0, 27.0);
            for j in 1..100 {
                let y = hh * j as f32 / 100.0;
                let x = c.extent(hw, hh, r, y);
                let actual = section.field(290.0 + x).sqrt();
                assert!((actual - y).abs() < 0.03, "{strength} {y} {actual}");
            }
            assert_eq!(section.field(290.0), 729.0);
            assert!(section.field(580.0) < 0.0);
        }
    }
    #[test]
    fn compact_has_horizontal_ramp_and_expanded_has_both() {
        let c = Curve::fixed(0.56, 27.0);
        assert!(c.span > 1.0);
        assert!((c.corner_extent - 27.0).abs() < 0.001);
        assert!(c.corner_extent / c.extent_per_radius > 25.0);
        assert!(c.planes[0][0] < 0.001);
        assert!(c.planes[PLANES - 1][1] > 0.001);
        let expanded = Curve::for_height(0.56, 27.0, 100.0);
        assert!((expanded.span * expanded.corner_extent - c.span * c.corner_extent).abs() < 1.0);
        assert!(
            (expanded.corner_extent / expanded.extent_per_radius
                - c.corner_extent / c.extent_per_radius)
                .abs()
                < 0.001
        );
        assert!(expanded.planes[PLANES - 1][1] < 0.001);
        let circle = Curve::fixed(0.0, 25.0);
        assert!((circle.corner_extent - 25.0).abs() < 0.001);
    }
    #[test]
    fn region_is_symmetric_and_inside_at_multiple_scales() {
        let c = Curve::fixed(0.56, 25.0);
        for (w, h) in [(580, 54), (580, 102), (580, 410), (120, 54)] {
            let (hw, hh, r) = c.panel(w as f32, h as f32, 25.0);
            let rects = c.region((w as f32, h as f32), (w, h), (1.0, 1.0), 25.0);
            assert!(!rects.is_empty());
            for [x, y, rw, rh] in rects {
                assert_eq!(2 * x + rw, w);
                assert!(x >= 0 && y >= 0 && x + rw <= w && y + rh <= h);
                for yy in [y as f32, (y + rh) as f32] {
                    let dy = (yy - h as f32 / 2.0).abs();
                    assert!(dy <= hh + 1e-4);
                    let edge = c.extent(hw, hh, r, dy);
                    assert!(((x as f32 - w as f32 / 2.0).abs()) <= edge + 1e-3);
                }
            }
        }
    }
    #[test]
    fn same_corner_shape_and_extent_at_every_height() {
        for smoothing in [0.0, 0.15, 0.56, 1.0] {
            for radius in [10.0, 25.0, 27.0, 35.0] {
                let c = Curve::fixed(smoothing, radius);
                let (hw, hh, r) = c.panel(580.0, 54.0, radius);
                for h in 54..=720 {
                    let (ew, eh, er) = c.panel(580.0, h as f32, radius);
                    assert_eq!(hw, ew);
                    assert_eq!(r, er);
                    for n in 0..=16 {
                        let y = r * n as f32 / 16.0;
                        assert!(
                            (c.extent(hw, hh, r, hh - y) - c.extent(ew, eh, er, eh - y)).abs()
                                < 0.01
                        );
                    }
                }
            }
        }
    }

    #[test]
    fn fractional_scale_does_not_morph_corner() {
        for scale in [1.0_f32, 1.1, 1.2, 1.25, 1.5, 2.0] {
            let c = Curve::fixed_at_scale(0.56, 27.0, scale);
            let (_, _, r) = c.panel(580.0, 54.0, 28.0);
            for h in 54..=720 {
                let (_, _, next) = c.panel(580.0, h as f32, 28.0);
                assert_eq!(r, next);
            }
        }
    }

    #[test]
    fn side_ramp_appears_gradually_without_radius_change() {
        let compact = Curve::for_height(0.56, 27.0, 54.0);
        let mut previous = compact.corner_extent;
        for h in 55..=100 {
            let c = Curve::for_height(0.56, 27.0, h as f32);
            assert!((c.span * c.corner_extent - compact.span * compact.corner_extent).abs() < 1.0);
            assert!(
                (c.corner_extent / c.extent_per_radius
                    - compact.corner_extent / compact.extent_per_radius)
                    .abs()
                    < 0.001
            );
            assert!(c.corner_extent <= h as f32 * 0.5);
            assert!(c.corner_extent >= previous - 1e-5);
            previous = c.corner_extent;
        }
        let a = Curve::for_height(0.0, 27.0, 54.0);
        let b = Curve::for_height(0.0, 27.0, 100.0);
        assert_eq!(a.planes, b.planes);
    }

    #[test]
    fn matched_curvature_ramps_stay_convex_and_preserve_arc() {
        for step in 0..=100 {
            let smooth = step as f32 / 100.0;
            let base = Curve::for_height(smooth, 27.0, 54.0);
            for h in 54..=110 {
                let c = Curve::for_height(smooth, 27.0, h as f32);
                assert!((c.span * c.corner_extent - base.span * base.corner_extent).abs() < 1.0);
                assert!(
                    (c.corner_extent / c.extent_per_radius
                        - base.corner_extent / base.extent_per_radius)
                        .abs()
                        < 0.001
                );
                assert!(c.corner_extent <= h as f32 * 0.5 + 0.001);
                for pair in c.planes.windows(2) {
                    let [a, b] = [pair[0], pair[1]];
                    assert!(a[0] * b[1] - a[1] * b[0] <= 1e-5);
                }
            }
        }
        let c = Curve::for_height(0.64, 27.0, 100.0);
        assert!(c.corner_extent > 33.0);
        assert!((c.span - 1.0).abs() < 1e-5);
    }

    #[test]
    fn result_clip_reaches_bottom_and_respects_corners() {
        let c = Curve::for_height(1.0, 27.0, 580.0);
        for scale in [1.0_f32, 1.2, 1.5, 2.0] {
            let bottom = ((580.0 - 1.05) * scale).floor() as i32;
            let bands = c.bottom_clip_bands(
                540.0,
                580.0,
                27.0,
                [scale, scale],
                1.05,
                [
                    (12.0 * scale).ceil() as i32,
                    (60.0 * scale).ceil() as i32,
                    (528.0 * scale).floor() as i32,
                    bottom,
                ],
            );
            assert_eq!(bands.last().unwrap()[3], bottom);
            assert!(bands.last().unwrap()[0] > bands[0][0]);
            assert!(bands.windows(2).all(|p| p[0][3] == p[1][1]));
            assert!(bands.iter().all(|b| b[0] < b[2] && b[1] < b[3]));
        }
    }

    #[test]
    fn expanded_shadow_stays_close_to_compact_style() {
        let compact = shadow_profile(540.0, 54.0, 0.23, 9.0, 4.0);
        assert_eq!(compact, [0.23, 9.0, 4.0]);
        for h in 54..=720 {
            let [opacity, sigma, offset] = shadow_profile(540.0, h as f32, 0.23, 9.0, 4.0);
            assert!((9.0..=11.5).contains(&sigma));
            assert!((4.0..=4.5).contains(&offset));
            assert!((0.18..=0.23).contains(&opacity));
        }
    }

    #[test]
    fn shadow_scales_continuously_with_current_area() {
        let base = shadow_profile(580.0, 54.0, 0.12, 14.0, 3.0);
        assert_eq!(base, [0.12, 14.0, 3.0]);
        let mut last = base;
        for h in 55..=720 {
            let next = shadow_profile(580.0, h as f32, 0.12, 14.0, 3.0);
            assert!(next[0] <= last[0] && next[1] >= last[1] && next[2] >= last[2]);
            assert!((next[1] - last[1]).abs() < 0.1);
            assert!(next[1] <= MAX_SHADOW_SIGMA && next[2] <= MAX_SHADOW_OFFSET);
            last = next;
        }
        assert!(shadow_profile(800.0, 54.0, 0.12, 14.0, 3.0)[1] > base[1]);
        assert_eq!(shadow_profile(580.0, 600.0, 0.0, 14.0, 3.0)[0], 0.0);
    }

    #[test]
    fn all_panel_heights_keep_blur_and_input_inside_glass() {
        // 54px search bar; intermediate frames; one to ten result rows;
        // extra heights for wrapped calculator answers.
        let heights = [
            54, 55, 56, 65, 75, 90, 100, 124, 177, 230, 283, 336, 389, 442, 495, 548, 601, 660, 720,
        ];
        for height in heights {
            for scale in [1.0_f32, 1.2, 1.5, 2.0] {
                for smooth in [0.0, 0.56, 1.0] {
                    let w = 580.0;
                    let h = height as f32;
                    let pad = (SHADOW_PAD as f32 * scale).round() / scale;
                    let c = Curve::for_height(smooth, 27.0, h);
                    let (hw, hh, r) = c.panel(w, h, 25.0);
                    let dest = (580 + 2 * SHADOW_PAD, height + 2 * SHADOW_PAD);
                    let rects = c.region_padded((w, h), dest, (1.0, 1.0), 25.0, pad);
                    assert!(!rects.is_empty());
                    let vx = dest.0 as f32 / (w + 2.0 * pad);
                    let vy = dest.1 as f32 / (h + 2.0 * pad);
                    for [x, y, rw, rh] in rects {
                        assert!(rw > 0 && rh > 0);
                        assert_eq!(2 * x + rw, dest.0);
                        for yy in [y as f32, (y + rh) as f32] {
                            let dy = (yy / vy - pad - h * 0.5).abs();
                            assert!(dy <= hh + 1e-3);
                            let extent = c.extent(hw, hh, r, dy.min(hh));
                            assert!((x as f32 - dest.0 as f32 * 0.5).abs() / vx <= extent + 1e-3);
                        }
                    }
                }
            }
        }
    }

    #[test]
    fn fractional_padding_and_intro_regions_stay_inside_contour() {
        for scale in [1.0_f32, 1.1, 1.2, 1.25, 1.5, 2.0] {
            for height in [
                54, 55, 56, 65, 75, 90, 100, 124, 177, 230, 336, 442, 548, 660, 720,
            ] {
                let (w, h) = (580.0_f32, height as f32);
                let bw = (w * scale).round();
                let bh = (h * scale).round();
                let p = (SHADOW_PAD as f32 * scale).round();
                let pads = [p / (bw / w), p / (bh / h)];
                let c = Curve::for_height(1.0, 27.0, h);
                let (hw, hh, r) = c.panel(w, h, 27.0);
                let dest = (580 + 2 * SHADOW_PAD, height + 2 * SHADOW_PAD);
                for (ax, ay) in [(1.0, 1.0), (0.98, 0.97), (0.95, 0.9)] {
                    let vx = dest.0 as f32 / (w + 2.0 * pads[0]);
                    let vy = dest.1 as f32 / (h + 2.0 * pads[1]);
                    let cy = pads[1] * vy + h * 0.5 * ay * vy;
                    let rects = c.region_padded_axes((w, h), dest, (ax, ay), 27.0, pads);
                    assert!(!rects.is_empty());
                    for [x, y, rw, rh] in rects {
                        assert_eq!(2 * x + rw, dest.0);
                        for yy in [y as f32, (y + rh) as f32] {
                            let dy = (yy - cy).abs() / (ay * vy);
                            assert!(dy <= hh + 0.001);
                            let edge = c.extent(hw, hh, r, dy.min(hh));
                            assert!(
                                (x as f32 - dest.0 as f32 * 0.5).abs() / (ax * vx) <= edge + 0.001
                            );
                        }
                    }
                }
            }
        }
    }

    #[test]
    fn shadow_tail_fits_surface_padding() {
        assert!(SHADOW_PAD as f32 >= 3.25 * MAX_SHADOW_SIGMA + MAX_SHADOW_OFFSET);
    }
    #[test]
    fn padded_region_excludes_shadow_margin() {
        let c = Curve::fixed(0.56, 25.0);
        let pad = SHADOW_PAD;
        let rects = c.region_padded(
            (580.0, 54.0),
            (580 + 2 * pad, 54 + 2 * pad),
            (1.0, 1.0),
            25.0,
            pad as f32,
        );
        assert!(!rects.is_empty());
        for [x, y, w, h] in rects {
            assert!(x >= pad && y >= pad && x + w <= 580 + pad && y + h <= 54 + pad);
        }
    }
    #[test]
    fn animation_transform_stays_inside_destination() {
        let c = Curve::fixed(0.56, 25.0);
        let rects = c.region((580.0, 54.0), (601, 57), (0.998, 0.986), 25.0);
        assert!(!rects.is_empty());
        for [x, y, w, h] in rects {
            assert!(x >= 0 && y >= 0 && x + w <= 601 && y + h <= 57);
        }
    }
}
