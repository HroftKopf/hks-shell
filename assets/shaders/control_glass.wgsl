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
@group(0) @binding(1) var backdrop: texture_2d<f32>;
@group(0) @binding(2) var backdrop_sampler: sampler;
@group(0) @binding(3) var blurred_horizontal: texture_2d<f32>;
const GAUSS_OFFSETS = array<f32,13>(0.000000000,1.495370503,3.489199211,5.483031211,7.476868376,9.470712577,11.464565674,13.458429517,15.452305943,17.446196774,19.440103815,21.434028850,23.427973643);
const GAUSS_WEIGHTS = array<f32,13>(0.044615000,0.087867331,0.082623172,0.073959815,0.063024476,0.051126031,0.039481554,0.029024558,0.020312159,0.013532110,0.008582103,0.005181321,0.002977870);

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
    let dims = vec2<f32>(textureDimensions(backdrop));
    let uv = frag.xy / dims;
    let original = textureSampleLevel(backdrop, backdrop_sampler, uv, 0.0);
    if (!visible) { return original; }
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
    // Frosted is strictly blur + tint. Only Liquid adds optical lighting.
    let liquid = u.raster.z > 0.6;
    if (liquid && u.style.z < 0.5) {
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
    // The local snapshot contains the previous painter-ordered layers.
    // Replace the covered pixels instead of blending a second copy of them.
    let scale = max(u.raster.w, 0.001);
    let depth = max(-d / scale, 0.0);
    let blur_scale = select(1.0, 0.22, liquid);
    // Smooth displacement on the inside of the rim, exactly zero in Frosted.
    // The center stays stable; the bevel bends lines without shifting the
    // entire pane. Units are design pixels, independent of output scale.
    let lens = exp(-depth * depth / 52.0) * smoothstep(0.0, 2.0, depth);
    let refraction = select(0.0, 12.0, liquid);
    let displacement = normal * (refraction * scale * lens) * u.raster.xy / dims;
    let sample_uv = uv + displacement;
    // The horizontal pass has already convolved the original image.
    // Convolve the vertical axis at the refracted position, not a grid
    // of sparse copies. Refraction is smooth and confined to the rim.
    if (coverage <= 0.0001) { return original; }
    var soft=textureSampleLevel(blurred_horizontal,backdrop_sampler,sample_uv,0.0)*GAUSS_WEIGHTS[0];
    for(var i=1u;i<13u;i+=1u){
        let delta=vec2<f32>(0.0,GAUSS_OFFSETS[i]*blur_scale/dims.y);
        soft+=(textureSampleLevel(blurred_horizontal,backdrop_sampler,sample_uv+delta,0.0)+
               textureSampleLevel(blurred_horizontal,backdrop_sampler,sample_uv-delta,0.0))*GAUSS_WEIGHTS[i];
    }
    let bent=soft;
    let behind = mix(original,bent,coverage);
    let material = vec4<f32>(rgb,alpha) * clamp(u.style.y,0.0,1.0);
    return material + behind * (1.0 - material.a);
}
