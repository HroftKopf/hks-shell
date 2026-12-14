// Extra fragment entry point for the standalone lens. Included only with lab.
@fragment
fn fs_lab(@builtin(position) frag: vec4<f32>) -> @location(0) vec4<f32> {
    if (u.raster.z < 0.99) { return shade_control(frag); }
    let p = frag.xy / u.raster.xy - u.rect.xy - u.rect.zw * 0.5;
    // Exact circular capsule signed distance for the experiment.
    let half_height=u.rect.w*0.5;
    let straight=max(u.rect.z*0.5-half_height,0.0);
    let capsule_q=vec2<f32>(max(abs(p.x)-straight,0.0),p.y);
    let d = length(capsule_q)-half_height;
    let aa = max(0.5 * length(vec2<f32>(dpdx(d), dpdy(d))), 0.0001);
    let logical = frag.xy / u.raster.xy;
    let visible = all(logical >= u.clip.xy) && all(logical < u.clip.xy + u.clip.zw);
    let dims = vec2<f32>(textureDimensions(backdrop));
    let uv = frag.xy / dims;
    let original = textureSampleLevel(backdrop, backdrop_sampler, uv, 0.0);
    if (!visible) { return original; }
    let coverage = select(1.0 - smoothstep(-aa, aa, d), 1.0, u.style.z > 0.5);
    let scale = max(u.raster.w, 0.001);
    let depth = max(-d / scale, 0.0);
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
