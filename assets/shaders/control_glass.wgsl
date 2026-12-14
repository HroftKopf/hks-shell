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
    let lab = u.raster.z >= 0.99;
    // Exact circular capsule signed distance for the experiment.
    let half_height=u.rect.w*0.5;
    let straight=max(u.rect.z*0.5-half_height,0.0);
    let capsule_q=vec2<f32>(max(abs(p.x)-straight,0.0),p.y);
    let d = select(sd_continuous_panel(p),length(capsule_q)-half_height,lab);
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
    // Frosted is strictly diffusion + tint. Liquid edge optics are evaluated
    // after sampling the real local backdrop, rather than painting a wide
    // white sheen across the whole control.
    let liquid = u.raster.z > 0.6;
    // The local snapshot contains the previous painter-ordered layers.
    // Replace the covered pixels instead of blending a second copy of them.
    let scale = max(u.raster.w, 0.001);
    let depth = max(-d / scale, 0.0);
    let blur_scale = select(1.0, 0.16, liquid);
    // Smooth displacement on the inside of the rim, exactly zero in Frosted.
    // The center stays stable; the bevel bends lines without shifting the
    // entire pane. Units are design pixels, independent of output scale.
    let bevel_width = clamp(u.rect.w / scale * 0.18, 3.0, 7.0);
    let lens = exp(-depth * depth / (bevel_width * bevel_width)) * smoothstep(0.0, 1.6, depth);
    let refraction = select(0.0, 9.0, liquid);
    let displacement = normal * (refraction * scale * lens) * u.raster.xy / dims;
    let sample_uv = uv + displacement;
    // Dedicated lab path: refract the original, unblurred source. A rounded
    // bevel normal produces smooth, directional displacement, strongest
    // near the rim and zero in the middle. No Gaussian samples are used.
    if (lab) {
        if (coverage <= 0.0001) { return original; }
        // Convex bevel cross-section. Its height derivative is cubic and
        // continuous into the planar interior. Trace a perpendicular ray
        // through air/glass using Snell's law, with a bounded edge slope.
        // This is a one-interface optical approximation, not Apple's shader.
        let bevel=26.0;
        let t=clamp(depth/bevel,0.0,1.0);
        let q=1.0-t;
        let slope=1.8*q*q*q;
        let incidence=atan(slope);
        let transmitted=asin(sin(incidence)/1.50);
        let bend=incidence-transmitted;
        let shift=18.0*tan(bend);
        // Use the exact analytic capsule normal, not a 2x2 derivative of
        // distance. Sample inward: convex lens magnifies the inner content.
        let radial=vec2<f32>(p.x-clamp(p.x,-straight,straight),p.y);
        let capsule_normal=radial/max(length(radial),0.0001);
        let offset=-capsule_normal*(shift*scale)*u.raster.xy/dims;
        let sample_pos=clamp(uv+offset,vec2<f32>(0.5)/dims,vec2<f32>(1.0)-vec2<f32>(0.5)/dims);
        let refracted=textureSampleLevel(backdrop,backdrop_sampler,sample_pos,0.0);
        let behind=mix(original,refracted,coverage);
        let tint=clamp(u.fill.a,0.0,1.0)*coverage;
        var rgb_lab=mix(behind.rgb,u.fill.rgb,tint);
        // Two opposing, narrow specular arcs; adapt to local luminance.
        let luma=dot(refracted.rgb,vec3<f32>(0.2126,0.7152,0.0722));
        let axis=vec2<f32>(-0.60,-0.80);
        let facing=clamp(dot(capsule_normal,axis),-1.0,1.0);
        let edge_pos=(depth-0.80)/0.95;
        let rim=exp(-edge_pos*edge_pos)*coverage;
        let light=pow(max(facing,0.0),2.0)+0.65*pow(max(-facing,0.0),3.0);
        let shine=rim*light*mix(0.24,0.42,smoothstep(0.15,0.85,luma));
        let lowlight=rim*(1.0-abs(facing))*0.08;
        rgb_lab=mix(rgb_lab,vec3<f32>(0.0),lowlight);
        rgb_lab=mix(rgb_lab,vec3<f32>(1.0),shine);
        return vec4<f32>(rgb_lab,1.0);
    }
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
    var result = material + behind * (1.0 - material.a);
    if (liquid && u.style.z < 0.5) {
        // Evaluate the luminance of the actual refracted, blurred local scene.
        // Its texels are premultiplied; unpremultiply only for this estimate.
        let scene_rgb = mix(u.fill.rgb, bent.rgb / max(bent.a, 0.0001), clamp(bent.a, 0.0, 1.0));
        let luminance = dot(scene_rgb, vec3<f32>(0.2126, 0.7152, 0.0722));
        let light_bg = smoothstep(0.20, 0.80, luminance);
        // A thin directional glint, not an all-around white border or an
        // interior gradient. The opposite edge is a soft, adaptive lowlight.
        let upper = max(dot(normal, vec2<f32>(-0.28,-0.96)), 0.0);
        let lower = max(dot(normal, vec2<f32>(0.28,0.96)), 0.0);
        let rim_pos = (depth - 0.55) / 0.60;
        let rim = exp(-rim_pos * rim_pos);
        let inner_edge = exp(-depth * depth / 5.0);
        let strength = coverage * clamp(u.style.y,0.0,1.0);
        let glint = clamp((rim * upper * mix(0.065,0.28,light_bg) + inner_edge * upper * 0.010) * strength, 0.0, 1.0);
        let shade = clamp((rim * lower * mix(0.025,0.095,light_bg) + inner_edge * lower * 0.012) * strength, 0.0, 1.0);
        // Composite the optical edge over the finished backdrop, not just
        // the tinted fill. Maintain premultiplied alpha on transparent panes.
        result = vec4<f32>(result.rgb * (1.0 - shade), shade + result.a * (1.0 - shade));
        result = vec4<f32>(vec3<f32>(glint) + result.rgb * (1.0 - glint), glint + result.a * (1.0 - glint));
    }
    return result;
}
