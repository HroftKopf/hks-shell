// Independent positioned continuous-corner panels. Premultiplied alpha.
struct Panel {
    rect: vec4<f32>, // logical x, y, width, height
    raster: vec4<f32>, // target raster scale x/y
    panel: vec4<f32>, // half extents, corner extent, span
    fill: vec4<f32>,
    outline: vec4<f32>,
    style: vec4<f32>, // outline width, opacity, group flag, shadow softness
    clip: vec4<f32>, // inherited logical clip rectangle
    planes: array<vec4<f32>, 128>,
};
@group(0) @binding(0) var<uniform> u: Panel;
@vertex
fn vs_main(@builtin(vertex_index) vi: u32) -> @builtin(position) vec4<f32> {
    // Fullscreen triangle.
    var pos = array<vec2<f32>, 3>(
        vec2<f32>(-1.0, -1.0),
        vec2<f32>( 3.0, -1.0),
        vec2<f32>(-1.0,  3.0),
    );
    return vec4<f32>(pos[vi], 0.0, 1.0);
}


fn sd_continuous_panel(p: vec2<f32>) -> f32 {
    let half = u.panel.xy;
    let r = u.panel.z;
    let span = r * u.panel.w;
    let pos = abs(p);
    let q = pos - half + vec2<f32>(span, r);
    var d = max(pos.x-half.x, pos.y-half.y);
    if (q.x > 0.0 && q.y > 0.0) {
        for (var i = 0u; i < 128u; i += 1u) {
            let plane = u.planes[i];
            d = max(d, dot(plane.xy, q) - plane.z*r);
        }
    }
    return d;
}


@fragment
fn fs_main(@builtin(position) frag: vec4<f32>) -> @location(0) vec4<f32> {
    let p = frag.xy / u.raster.xy - u.rect.xy - u.rect.zw * 0.5;
    let d = sd_continuous_panel(p);
    let aa = max(0.5 * length(vec2<f32>(dpdx(d), dpdy(d))), 0.0001);
    let logical = frag.xy / u.raster.xy;
    let visible = all(logical >= u.clip.xy) && all(logical < u.clip.xy + u.clip.zw);
    if (!visible) { return vec4<f32>(0.0); }
    // Analytic soft silhouette: continuous falloff in logical coordinates,
    // with finite support. Used only for the settings sidebar.
    if (u.style.w > 0.0) {
        let t = clamp(d / u.style.w, 0.0, 1.0);
        // Two-scale Gaussian penumbra: dense near edge, long faint tail.
        // Zero derivative at the edge and at the finite support boundary.
        let near = exp(-18.0 * t * t);
        let tail = exp(-3.0 * t * t);
        let falloff = (0.76 * near + 0.24 * tail) * (1.0 - smoothstep(0.68, 1.0, t));
        let alpha = falloff * clamp(u.fill.a * u.style.y, 0.0, 1.0);
        return vec4<f32>(u.fill.rgb * alpha, alpha);
    }
    let coverage = select(1.0 - smoothstep(-aa, aa, d), 1.0, u.style.z > 0.5);
    let inner = 1.0 - smoothstep(-aa, aa, d + max(u.style.x, 0.0));
    let ring = max(coverage - inner, 0.0);
    let fa = clamp(u.fill.a, 0.0, 1.0) * coverage;
    let oa = clamp(u.outline.a, 0.0, 1.0) * ring;
    let rgb = u.outline.rgb * oa + u.fill.rgb * fa * (1.0 - oa);
    return vec4<f32>(rgb, oa + fa * (1.0 - oa)) * clamp(u.style.y, 0.0, 1.0);
}
