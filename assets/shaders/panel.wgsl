// Independent positioned continuous-corner panels. Premultiplied alpha.
struct Panel {
    rect: vec4<f32>, // logical x, y, width, height
    raster: vec4<f32>, // target raster scale x/y, glass strength, geometry scale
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
    let gradient = vec2<f32>(dpdx(d), dpdy(d));
    let aa = max(0.5 * length(gradient), 0.0001);
    // Convert to logical coordinates so the rim direction is scale invariant.
    let grad_logical = gradient * u.raster.xy;
    let normal = grad_logical / max(length(grad_logical), 0.00001);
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
    var rgb = u.outline.rgb * oa + u.fill.rgb * fa * (1.0 - oa);
    var alpha = oa + fa * (1.0 - oa);
    // Glass lighting is analytic, like the launcher's material. It does not
    // sample desktop pixels; the compositor owns the actual backdrop blur.
    // Glass Lab fallback only (reserved strength 1.0). No synthetic
    // refraction: a transparent client cannot sample the desktop.
    if (u.raster.z >= 0.99 && u.style.z < 0.5) {
        let depth = max(-d / max(u.raster.w,0.001),0.0);
        let facing = clamp(dot(normal,vec2<f32>(-0.60,-0.80)),-1.0,1.0);
        let rim_pos = (depth-0.65)/0.70;
        let rim = exp(-rim_pos*rim_pos);
        let glint = coverage*rim*(0.012+0.32*pow(max(facing,0.0),2.0)+0.23*pow(max(-facing,0.0),3.0));
        let shade = coverage*exp(-depth*depth/3.5)*0.035*(1.0-abs(facing));
        rgb *= 1.0-shade;
        alpha = shade+alpha*(1.0-shade);
        rgb = vec3<f32>(glint)+rgb*(1.0-glint);
        alpha = glint+alpha*(1.0-glint);
    } else if (u.raster.z > 0.0 && u.style.z < 0.5) {
        let scale = max(u.raster.w, 0.001);
        let depth = max(-d / scale, 0.0);
        let vertical = clamp(p.y / max(u.rect.w * 0.5, 0.001), -1.0, 1.0);
        let light = max(dot(normal, vec2<f32>(-0.60, -0.80)), 0.0);
        let opposite = max(dot(normal, vec2<f32>(0.60, 0.80)), 0.0);
        let luminance = dot(u.fill.rgb, vec3<f32>(0.2126, 0.7152, 0.0722));
        let dark = 1.0 - smoothstep(0.25, 0.85, luminance);
        let rim = exp(-depth * depth / 1.5);
        let bevel = exp(-depth * depth / 13.0);
        let sheen = pow(max(1.0 - (vertical + 1.0) * 0.5, 0.0), 3.0);
        let lowlight = clamp((opposite * rim * 0.12 + bevel * 0.025) * (1.0 - dark * 0.55) * u.raster.z * coverage, 0.0, 1.0);
        rgb *= 1.0 - lowlight;
        let reflection = clamp((rim * (0.055 + light * (0.30 + dark * 0.12)) + bevel * light * 0.065 + sheen * (0.035 + dark * 0.035)) * u.raster.z * coverage, 0.0, 1.0);
        rgb = vec3<f32>(reflection) + rgb * (1.0 - reflection);
        alpha = reflection + alpha * (1.0 - reflection);
    }
    return vec4<f32>(rgb, alpha) * clamp(u.style.y, 0.0, 1.0);
}
