// hks-shell glass mask — GPU port of the former SHM render_glass().
// Draws the V3 continuous contour and a restrained inner edge, output as
// PREMULTIPLIED alpha. Background blur is requested separately through Wayland.

struct Uniforms {
    resolution: vec2<f32>,
    radius: f32,
    edge_feather: f32,
    material_fade_width: f32,
    edge_alpha_scale: f32,
    base_alpha: f32,
    border_width: f32,
    highlight_strength: f32,
    sel_top: f32,
    sel_height: f32,
    row_count: f32,
    tint: vec3<f32>,
    caret_x: f32,
    scrollbar_top: f32,
    scrollbar_height: f32,
    caret_alpha: f32,
    scroll_offset: f32, // results scrolled up by this many logical px
    mode_sel: vec4<f32>, // x = active mode index
    anim: vec4<f32>, // x = list stagger-reveal time (s; large = fully revealed)
    misc: vec4<f32>, // x = browse separator y (unscrolled logical px; <=0 none)
    // Per-element corner smoothing (0 = circular arc, higher = squircle/oval):
    // x = outer panel, y = selected row, z = calculator card, w = small bits.
    corners: vec4<f32>,
    // x = calculator card downward growth (logical px) for tall/wrapped answers.
    extra: vec4<f32>,
    panel: vec4<f32>,
    outline: vec4<f32>,
    effects: vec4<f32>,
    margin: vec4<f32>,
    planes: array<vec4<f32>, 128>,
    mode_profile: array<vec4<f32>,512>,
    mode_centers: vec4<f32>,
    shape_rects: array<vec4<f32>,8>,
    shape_planes: array<array<vec4<f32>,32>,8>,
    palette: array<vec4<f32>,5>,
    inline_hint: vec4<f32>,
    merge: vec4<f32>,
    interaction: vec4<f32>,
    query_selection: vec4<f32>,
    own_icon_tiles: array<vec4<u32>,2>,
};

@group(0) @binding(0) var<uniform> u: Uniforms;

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

fn smootherstep(a: f32, b: f32, x: f32) -> f32 {
    let t = clamp((x - a) / (b - a), 0.0, 1.0);
    return t * t * t * (t * (t * 6.0 - 15.0) + 10.0);
}

// Shared list reveal, synchronized with the 190 ms panel expansion.
// Keep the row argument for the existing analytic paint call sites.
fn reveal_a(row: f32) -> f32 {
    return smootherstep(0.0, 0.19, u.anim.x);
}

// Circular fallback for zero smoothing or circles with no flat edges.
fn sd_round_rect(p:vec2<f32>,half:vec2<f32>,r:f32)->f32{
    let rr=clamp(r,0.0,min(half.x,half.y));
    let q=abs(p)-half+vec2<f32>(rr);
    return length(max(q,vec2<f32>(0.0)))+min(max(q.x,q.y),0.0)-rr;
}
// Same curvature-ramp support geometry as the outer panel. The CPU
// resolves each control's independent flat budgets and caches the result.
fn sd_control(p:vec2<f32>,idx:u32)->f32{
    let rect=u.shape_rects[idx];
    let half=rect.xy;
    let r=rect.z;
    if rect.w<=0.0 {return sd_round_rect(p,half,r);}
    let pos=abs(p);
    let q=pos-half+vec2<f32>(r*rect.w,r);
    var d=max(pos.x-half.x,pos.y-half.y);
    if q.x>0.0 && q.y>0.0 {
        for(var j=0u;j<32u;j+=1u){
            let plane=u.shape_planes[idx][j];
            d=max(d,dot(plane.xy,q)-plane.z*r);
        }
    }
    return d;
}

// V3 convex outline: same support half-planes as geometry.rs. Straight edges
// cost only a few ALU ops; the table is evaluated only in the corner boxes.
fn sd_continuous_shape(p: vec2<f32>, half: vec2<f32>, r: f32) -> f32 {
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

fn sd_continuous_panel(p:vec2<f32>)->f32 {
    return sd_continuous_shape(p,u.panel.xy,u.panel.z);
}
// V14 compact silhouette: the CPU uploads the same squared-height profile
// used for the compositor blur/input region. Uniform samples are linearly
// interpolated; the closest local contour segment gives a stable outline.
fn profile_at(i:u32)->f32 {
    return u.mode_profile[i/4u][i%4u];
}
fn profile_height(x:f32)->f32{
    let q=clamp((x+20.0)/(u.resolution.x+40.0)*2047.0,0.0,2047.0);
    let i=u32(floor(q));
    return mix(profile_at(i),profile_at(min(i+1u,2047u)),fract(q));
}
fn compact_distance(p:vec2<f32>)->f32{
    let y=abs(p.y-27.0);
    let h=profile_height(p.x);
    let f=y*y-h;
    // The true local distance to the sampled boundary, including the
    // horizontal closure at zero crossings. Avoid the normal-length
    // singularity at pinch-off which caused bright transient necks.
    let step=(u.resolution.x+40.0)/2047.0;
    let center=i32(floor((p.x+20.0)/step));
    var best=4.0;
    for(var j=-12;j<=12;j+=1){
        let k=clamp(center+j,0,2046);
        let x0=f32(k)*step-20.0;
        let x1=x0+step;
        let a=profile_at(u32(k));
        let b=profile_at(u32(k+1));
        if a>=0.0 || b>=0.0 {
            var v0=vec2<f32>(x0,sqrt(max(a,0.0)));
            var v1=vec2<f32>(x1,sqrt(max(b,0.0)));
            if a<0.0 {v0.x=mix(x0,x1,-a/(b-a));}
            if b<0.0 {v1.x=mix(x0,x1,a/(a-b));}
            let e=v1-v0;
            let q=vec2<f32>(p.x,y)-v0;
            let t=clamp(dot(q,e)/max(dot(e,e),0.000001),0.0,1.0);
            best=min(best,length(q-t*e));
        }
    }
    return select(best,-best,f<=0.0);
}
// Integrate the symmetric squared-height silhouette across the actual
// physical pixel. Vertical coverage is analytic; twelve stratified x
// samples resolve curved edges and the tips without a new render pass.
fn column_coverage(h:f32, y:f32, dy:f32)->f32 {
    if h<=0.0 {return 0.0;}
    let extent=sqrt(h);
    let lo=max(y-dy*0.5,-extent);
    let hi=min(y+dy*0.5,extent);
    return clamp((hi-lo)/dy,0.0,1.0);
}
// Inset the same profile by a disk of the configured outline width.
// Erosion is evaluated in logical space, so the ring follows the contour
// rather than shifting only the vertical profile. Negative height means
// that the inner column is empty (e.g. at the tip of a thin neck).
fn inset_profile(x:f32,rim:f32)->f32 {
    let h=profile_height(x);
    if rim<=0.0001 || h<=0.0 {return h;}
    var inner=sqrt(h)-rim;
    for(var j=0u;j<=12u;j+=1u){
        let t=-1.0+2.0*f32(j)/12.0;
        let neighbor=profile_height(x+t*rim);
        if neighbor<=0.0 {return -1.0;}
        inner=min(inner,sqrt(neighbor)-rim*sqrt(max(1.0-t*t,0.0)));
    }
    if inner<=0.0 {return -1.0;}
    return inner*inner;
}
// x = outer coverage; y = inner coverage. Reuse the coarse local
// distance only for conservative early exits, never as the edge filter.
// Restrict those exits to the reliable radius of its local segment search.
fn compact_coverage(p:vec2<f32>,pixel:vec2<f32>,dist:f32,rim:f32)->vec2<f32>{
    let y=p.y-27.0;
    if abs(y)>27.0+pixel.y*0.5 {return vec2<f32>(0.0);}
    let guard=0.5*length(pixel)+0.45;
    let reliable=min(2.5,10.0*(u.resolution.x+40.0)/2047.0);
    if guard<reliable && dist>guard {return vec2<f32>(0.0);}
    if rim+guard<reliable && dist<-(rim+guard) {return vec2<f32>(1.0);}
    var outer=0.0;
    var inner=0.0;
    for(var j=0u;j<12u;j+=1u){
        let x=p.x+((f32(j)+0.5)/12.0-0.5)*pixel.x;
        let a=column_coverage(profile_height(x),y,pixel.y);
        outer+=a;
        if a>0.0 {
            inner+=min(a,column_coverage(inset_profile(x,rim),y,pixel.y));
        }
    }
    return clamp(vec2<f32>(outer,inner)/12.0,vec2<f32>(0.0),vec2<f32>(1.0));
}
// Shared CPU/WGSL body and lobe geometry for chooser confirmation.
fn merging_distance(p:vec2<f32>)->f32{
    let half=vec2<f32>(u.merge.x*0.5-0.5,u.resolution.y*0.5);
    let q=p-vec2<f32>(u.merge.x*0.5,half.y);
    var d=sd_continuous_shape(q,half,u.panel.z);
    if u.panel.w<=0.0{d=sd_round_rect(q,half,min(u.radius,half.y));}
    let taper=smoothstep(0.0,8.0,min(p.y,54.0-p.y));
    for(var i=0u;i<3u;i+=1u){
        let f=u.merge[i+1u];
        if f<=0.0{continue;}
        let radii=vec2<f32>(u.mode_centers.w,27.0);
        let b=(length((p-vec2<f32>(u.mode_centers[i],27.0))/radii)-1.0)*min(radii.x,radii.y);
        let k=8.0*taper;
        var joined=min(d,b);
        if k>0.0001{
            let m=max(k-abs(d-b),0.0)/k;
            joined-=m*m*k*0.25;
        }
        d=mix(d,joined,f);
    }
    return d;
}
fn launcher_distance(p:vec2<f32>)->f32 {
    if u.merge.x>0.0{return merging_distance(p);}
    let res=u.resolution;
    let half=res*0.5;
    let rr=clamp(u.radius,1.0,min(half.x,half.y)-0.5);
    if u.panel.w>0.0 {return sd_continuous_panel(p-half);}
    return sd_round_rect(p-half,half,rr);
}

// Gaussian-smoothed step: the exact convolution of a straight silhouette edge
// with a Gaussian, approximated by its signed distance for curved contours.
// Abramowitz & Stegun 7.1.26 (erf approximation); no flat opaque band.
fn gaussian_shadow_edge(z: f32) -> f32 {
    let x = abs(z) * 0.70710678118;
    let t = 1.0 / (1.0 + 0.3275911*x);
    let tail = 0.5 * (((((1.061405429*t-1.453152027)*t+1.421413741)*t-0.284496736)*t+0.254829592)*t) * exp(-x*x);
    return select(1.0-tail, tail, z >= 0.0);
}

// Compact shadows integrate the actual liquid profile rather than its
// local distance (which saturates at 4px). A separable Gaussian integrates
// y analytically; x uses a bounded symmetric quadrature. This follows
// moving droplets without stacking independent shadows at the necks.
fn compact_shadow(p:vec2<f32>,sigma:f32,offset:f32)->f32{
    let y=p.y-27.0-offset;
    if abs(y)>27.0+3.25*sigma || p.x< -3.25*sigma || p.x>u.resolution.x+3.25*sigma {return 0.0;}
    var total=0.0;
    var weight=0.0;
    for(var j=-8;j<=8;j+=1){
        let t=f32(j)*0.375;
        let k=exp(-0.5*t*t);
        let h=profile_height(p.x+t*sigma);
        if h>0.0 {
            let e=sqrt(h);
            total+=k*max(gaussian_shadow_edge((y-e)/sigma)-gaussian_shadow_edge((y+e)/sigma),0.0);
        }
        weight+=k;
    }
    return total/max(weight,0.001);
}

// Signed distance to a line segment a-b.
fn sd_segment(p: vec2<f32>, a: vec2<f32>, b: vec2<f32>) -> f32 {
    let pa = p - a;
    let ba = b - a;
    let h = clamp(dot(pa, ba) / dot(ba, ba), 0.0, 1.0);
    return length(pa - ba * h);
}

// Preserve the original analytic magnifier at rest. Only the 100 ms
// header transition samples a compact Gaussian-like 5x5 kernel.
fn magnifier_mask(ip:vec2<f32>)->f32{
    let ring=abs(length(ip)-6.5)-1.1;
    let handle=sd_segment(ip,vec2<f32>(4.6,4.6),vec2<f32>(9.3,9.3))-1.1;
    return 1.0-smootherstep(-0.75,0.75,min(ring,handle));
}
fn magnifier_blend_mask(ip:vec2<f32>,weight:f32)->f32{
    if weight<=0.0{return 0.0;}
    if weight>=0.9999{return magnifier_mask(ip);}
    if max(abs(ip.x),abs(ip.y))>18.0{return 0.0;}
    let step_size=(1.0-weight)*2.4;
    let kernel=array<f32,5>(1.0,4.0,6.0,4.0,1.0);
    var total=0.0;
    for(var y=0u;y<5u;y+=1u){
        for(var x=0u;x<5u;x+=1u){
            let offset=vec2<f32>(f32(x)-2.0,f32(y)-2.0)*step_size;
            total+=kernel[x]*kernel[y]*magnifier_mask(ip+offset);
        }
    }
    return total*(weight/256.0);
}

@fragment
fn fs_main(@builtin(position) frag: vec4<f32>) -> @location(0) vec4<f32> {
    // Buffer is rendered at extra.z× (physical); work in logical px so the layout
    // constants stay 1:1 while AA is computed at full physical density. extra.z is
    // the compositor's output scale, fed from Rust (was a hardcoded 1.2).
    let raster_scale = u.extra.zw;
    let res = u.resolution;
    // Open flourish: the surface resizes in integer px (blur follows), but here
    // we shrink the drawn content toward the centre by the per-axis sub-pixel
    // scale (anim.y = x, anim.z = y) so that, after the integer surface resize,
    // its edges land at the exact float size — smooth motion between integer
    // steps, for both the horizontal stretch and the uniform pop scale.
    // transform-origin: top centre — scale x about the horizontal centre, y
    // about the top edge (y = 0), so the panel's top stays put and it grows/
    // shrinks downward.
    let csx = max(u.anim.y, 0.001);
    let csy = max(u.anim.z, 0.001);
    let cx = res.x * 0.5;
    let local = (frag.xy-u.margin.xy)/raster_scale;
    let p = vec2<f32>(cx + (local.x-cx)/csx, local.y/csy);
    // One shared silhouette, including the emerging mode droplets.
    let dist=launcher_distance(p);
    // Isotropic AA: Euclidean gradient length, rather than fwidth's L1 norm
    // which widens the feather at diagonal edges. Derivatives must be taken
    // before per-fragment branches.
    let grad = vec2<f32>(dpdx(dist),dpdy(dist));
    let aa = max(0.5*length(grad),0.0001);
    let feather = select(max(u.edge_feather,0.5),aa,u.panel.w>0.0);
    var coverage = 1.0 - smoothstep(-feather,feather,dist);
    var inner_cov = 1.0-smoothstep(-feather,feather,dist+max(u.effects.x,0.0));
    // Blend only during the liquid chooser deformation. A plain search bar
    // and expanded list share the analytic contour, and a settled chooser
    // uses the same body/lobes as the merge. No hard edge-filter switch.
    let compact_weight=clamp(u.interaction.w,0.0,1.0);
    if compact_weight>0.0 {
        let pixel=vec2<f32>(1.0)/max(raster_scale*vec2<f32>(csx,csy),vec2<f32>(0.001));
        let cov=compact_coverage(p,pixel,compact_distance(p),max(u.effects.x,0.0));
        coverage=mix(coverage,cov.x,compact_weight);
        inner_cov=mix(inner_cov,cov.y,compact_weight);
    }
    var shadow_alpha = 0.0;
    if compact_weight<1.0 && u.panel.w > 0.0 && u.effects.y > 0.0 {
        // Dynamic sigma is bounded by geometry::MAX_SHADOW_SIGMA; the
        // transparent margin accommodates the maximum tail and y offset.
        let sigma = clamp(u.effects.z, 1.0, 25.0);
        // Uniform exterior shadow: the small Y offset alone makes the
        // bottom slightly stronger. Do not attenuate the top and sides
        // by their normal, or cut a transparent groove along the outline.
        if (coverage<1.0 && dist < 3.25*sigma+abs(u.effects.w)) {
            let shadow_d = launcher_distance(p-vec2<f32>(0.0,u.effects.w));
            let z = shadow_d/sigma;
            let falloff = gaussian_shadow_edge(z);
            let tail = 1.0-smootherstep(2.75,3.25,z);
            // Same exterior coverage convention as the compact shadow.
            shadow_alpha = falloff * tail * (1.0-coverage) * clamp(u.effects.y,0.0,1.0);
        }
    }
    if compact_weight>0.0 && u.effects.y>0.0 && coverage<1.0 {
        let compact_alpha=compact_shadow(p,clamp(u.effects.z,1.0,25.0),u.effects.w)
            *clamp(u.effects.y,0.0,1.0)*(1.0-coverage);
        shadow_alpha=mix(shadow_alpha,compact_alpha,compact_weight);
    }
    if (coverage <= 0.0) {
        return vec4<f32>(0.0,0.0,0.0,shadow_alpha*u.anim.w);
    }

    // Identical material for compact, expanded and liquid mode shapes.
    // Backdrop blur is supplied by the same compositor region protocol.
    var rgb=u.tint;
    var a=clamp(u.base_alpha,0.0,1.0);
    // Material lighting is driven by the same live Appearance slider.
    // This is analytic edge optics; the actual background is composited
    // by Wayland and is not available as a texture in this shader.
    let material_strength=clamp(u.highlight_strength,0.0,0.35);
    let logical_grad=grad*raster_scale*vec2<f32>(csx,csy);
    let normal=logical_grad/max(length(logical_grad),0.00001);
    let depth=max(-dist,0.0);
    let lit=max(dot(normal,vec2<f32>(-0.60,-0.80)),0.0);
    let unlit=max(dot(normal,vec2<f32>(0.60,0.80)),0.0);
    let rim=exp(-depth*depth/2.5);
    let bevel=exp(-depth*depth/20.0);
    let luminance=dot(u.tint,vec3<f32>(0.2126,0.7152,0.0722));
    let dark=1.0-smoothstep(0.25,0.85,luminance);
    let reflection=clamp(material_strength*(rim*(0.16+0.84*lit)+0.30*bevel*lit)*(0.60+0.40*dark),0.0,1.0);
    let shading=material_strength*unlit*(0.24*rim+0.16*bevel);
    rgb*=1.0-shading;
    let next_alpha=reflection+a*(1.0-reflection);
    rgb=(vec3<f32>(reflection)+rgb*a*(1.0-reflection))/max(next_alpha,0.00001);
    a=next_alpha;
    let edge_rgb = rgb;
    let edge_alpha = a;
    // Clip only at the search divider here. The final inner silhouette
    // coverage already masks controls at the exact rounded bottom edge.
    let list_alpha=clamp(u.interaction.z,0.0,1.0);
    let result_clip = smootherstep(59.0,60.0,p.y)*list_alpha;

    // Shared inline result, completion or action hint.
    if u.inline_hint.y>0.0 {
        let half=vec2<f32>(u.inline_hint.y*0.5,14.0);
        let center=vec2<f32>(u.inline_hint.x+half.x,27.0);
        let d=sd_round_rect(p-center,half,7.0);
        let k=(1.0-smootherstep(-0.75,0.75,d))*coverage;
        // A gray plate in the light appearance separates the completion
        // from the launcher. Keep the existing white plate in dark mode.
        let plate_rgb=mix(vec3<f32>(218.0,218.0,223.0)/255.0,vec3<f32>(236.0,236.0,239.0)/255.0,dark);
        let next_a=k+a*(1.0-k);
        rgb=(plate_rgb*k+rgb*a*(1.0-k))/max(next_a,0.00001);
        a=next_a;
    }
    if u.inline_hint.z>0.5 {
        let d=sd_round_rect(p-vec2<f32>(res.x-29.0,27.0),vec2<f32>(12.0),5.0);
        let k=(1.0-smootherstep(-0.75,0.75,d))*coverage;
        rgb=mix(rgb,vec3<f32>(1.0),k*0.38);
        a=mix(a,0.82,k);
    }

    // Magnifier icon on the left (centered at x=28, row center y=27.0).
    let icon_center = vec2<f32>(28.0, 26.0);
    let ip = p - icon_center;
    let icon_cov=magnifier_blend_mask(ip,clamp(u.interaction.y,0.0,1.0))*coverage;
    rgb = mix(rgb, u.palette[2].rgb, icon_cov);
    a = mix(a,1.0,icon_cov);

    // Query selection sits behind the Glyphon text in the existing glass pass.
    if u.query_selection.y > u.query_selection.x {
        let half = vec2<f32>((u.query_selection.y-u.query_selection.x)*0.5, 12.0);
        let center = vec2<f32>((u.query_selection.x+u.query_selection.y)*0.5, 27.0);
        let k = (1.0-smootherstep(-0.5,0.5,sd_round_rect(p-center,half,2.0)))*coverage;
        rgb = mix(rgb, mix(vec3<f32>(0.72,0.82,0.98),vec3<f32>(0.19,0.35,0.62),dark), k);
        a = mix(a,1.0,k);
    }

    // Text caret in the search bar; caret_alpha fades it for a smooth blink.
    if (u.caret_x > 0.5) {
        let cd = sd_control(p - vec2<f32>(u.caret_x, 27.0),0u);
        let ccov = (1.0 - smootherstep(-0.75, 0.75, cd)) * coverage * u.caret_alpha;
        rgb = mix(rgb, mix(vec3<f32>(0.38),vec3<f32>(0.76),dark), ccov);
        a = mix(a,1.0,ccov);
    }

    // Mouse-hover highlight: a subtler plate under the row the pointer is over
    // (extra.y = its top edge in logical px; <= 0 => none). Same shape as the
    // selection plate, lower opacity.
    if (u.extra.y > 0.5) {
        let inset = 12.0;
        let hv_center = vec2<f32>(res.x * 0.5, u.extra.y + 53.0 * 0.5);
        let hv_d = sd_control(p-hv_center,1u);
        let clip = result_clip;
        let hv_cov = (1.0 - smootherstep(-0.75, 0.75, hv_d)) * coverage * clip;
        rgb = mix(rgb, u.palette[3].rgb, hv_cov * 0.10);
        a = max(a, hv_cov * 0.22);
    }

    // Selected-row highlight: bright in the middle, fading to transparent
    // toward its edges (a feathered band, not a glow).
    if (u.sel_height > 0.5) {
        // Slightly larger inset on the right so the plate clears the scrollbar
        // thumb (its left edge sits at res.x - 11.5) instead of touching it.
        // Rows inset from the panel edge; selected plate radius 17.0.
        let inset = 12.0;
        let hl_center = vec2<f32>(res.x * 0.5, u.sel_top + u.sel_height * 0.5);
        let hl_d = sd_control(p-hl_center,2u);
        // Clip a partially-scrolled selection 6px below the divider (top only).
        let clip = result_clip;
        // Fade the plate in with its row during the stagger-reveal.
        let selected_y=u.sel_top+u.scroll_offset;
        let selected_gap=select(0.0,u.margin.w,selected_y>=u.misc.x && u.margin.w>0.0);
        let sel_row = round((selected_y - 61.0 - selected_gap) / 53.0);
        let hl_cov = (1.0 - smootherstep(-0.75, 0.75, hl_d)) * coverage * clip * reveal_a(sel_row);
        // Suppress the normal highlight on the calculator field row (it gets its
        // own bordered plate below).
        let sel_ok = select(1.0, 0.0, u.misc.y > 0.5 && sel_row < 0.5);
        let selected_alpha=hl_cov*sel_ok;
        rgb = mix(rgb, u.palette[3].rgb * 0.90, selected_alpha);
        a = mix(a,0.96,selected_alpha);
    }

    // Calculator field: a distinct plate for row 0 (darker fill + 2px border),
    // shown when a calc answer is present (u.misc.y > 0.5).
    if (u.misc.y > 0.5 && res.y > 64.0) {
        let inset = 12.0;
        let top = 61.0 - u.scroll_offset;
        // The card grows downward (top edge fixed) to fit a tall/wrapped answer.
        let grow = max(u.extra.x, 0.0);
        let c = vec2<f32>(res.x * 0.5, top + 28.5 + grow * 0.5);
        let d = sd_control(p-c,3u);
        let clip = result_clip;
        // Darker translucent material, with a quiet blue-gray rim.
        let fill = (1.0 - smootherstep(-0.75, 0.75, d)) * coverage * clip;
        let shade=fill*0.18;
        rgb=mix(rgb,u.palette[1].rgb,shade);
        a=mix(a,0.72,fill);
        let border=(1.0-smootherstep(0.0,1.35,abs(d+0.55)))*coverage*clip;
        rgb=mix(rgb,u.palette[1].rgb,border*0.48);
        a=mix(a,0.83,border*0.65);

        // Copy button background on the right (replaces the "↵ open" hint).
        // The whole calc row already copies on click; the existing hit-test
        // handles the click, no separate region needed.
        let bc = vec2<f32>(res.x - 34.0, top + 28.5); // stays by the first line
        let bd = length(p - bc) - 13.0; // circular button
        // Brighten on hover (misc.w = copy-button hover, 0 or 1).
        let bg_str = 0.20 + step(0.5, u.misc.w) * 0.17;
        let bbg = (1.0 - smootherstep(-0.75, 0.75, bd)) * coverage * clip;
        rgb = mix(rgb, u.palette[1].rgb, bbg * bg_str);
        a = mix(a,0.83,bbg*0.65);
        // The shared copy SVG is painted by the retained Glyphon batch.
    }

    // Rounded standard tile behind external result icons (34px, column center 37).
    // RESULTS_TOP=61, ROW_H=53. Rows scroll by scroll_offset; clipped at divider.
    if (u.row_count > 0.5 && result_clip > 0.0) {
        let content_y=p.y+u.scroll_offset;
        let gap=u.margin.w;
        let after=gap>0.0 && content_y>=u.misc.x+gap*0.5;
        let in_gap=gap>0.0 && abs(content_y-u.misc.x)<gap*0.5;
        let shift=select(0.0,gap,after);
        let row = floor((content_y - 61.0 - shift) / 53.0);
        // Built-in applications use a full-size foreground glyph and a dark
        // backing, but share the same analytic tile contour as desktop apps.
        // The row mask follows the same unscrolled row index as the glyph.
        var own_tile = false;
        if (row >= 0.0 && row < 256.0) {
            let idx = u32(row);
            own_tile = (u.own_icon_tiles[idx / 128u][(idx / 32u) % 4u] & (1u << (idx % 32u))) != 0u;
        }
        // No backing in the section gap or on the calculator.
        if (!in_gap && row >= 0.0 && row < u.row_count && !(u.misc.y > 0.5 && row < 0.5)) {
            let row_top = 61.0 + row * 53.0 + shift - u.scroll_offset;
            let tile_center = vec2<f32>(37.0, row_top + 26.5);
            // Identical icon tile size for normal and selected rows.
            let tile_idx=4u;
            let td=sd_control(p-tile_center,tile_idx);
            let tile_cov=1.0-smootherstep(-0.75,0.75,td);
            let fade=coverage*result_clip*reveal_a(row);
            // Small exterior shadow, offset down 0.7 logical px. The
            // shadow uses the same rounded geometry as the icon tile.
            let shadow_d=sd_control(p-tile_center-vec2<f32>(0.0,0.7),tile_idx);
            let shadow=(1.0-smootherstep(-0.35,1.2,shadow_d))
                *(1.0-tile_cov)*fade*u.palette[4].a;
            // Composite the black shadow and white tile over the current
            // translucent material in premultiplied space, then return to
            // the straight-color convention used by subsequent controls.
            let sa=shadow+a*(1.0-shadow);
            let srgb=rgb*a*(1.0-shadow);
            let ta=tile_cov*fade;
            a=ta+sa*(1.0-ta);
            // Match the Settings artwork's original dark gradient without
            // baking a different corner radius into the SVG.
            let tile_t=clamp((p.y-tile_center.y+17.0)/34.0,0.0,1.0);
            let dark_tile=mix(vec3<f32>(32.0,34.0,37.0),vec3<f32>(6.0,7.0,8.0),tile_t)/255.0;
            let tile_rgb=select(u.palette[4].rgb,dark_tile,own_tile);
            rgb=(tile_rgb*ta+srgb*(1.0-ta))/max(a,0.00001);
        }
    }

    // Divider under the search row (y=54): inset 12px from each side (matching
    // the selection plate), with a soft 2px fade at the ends so it reads as a
    // short separator, not a solid edge-to-edge rule. Brightness matches the glow.
    if (res.y > 64.0 && u.misc.y < 0.5) {
        let dy = abs(p.y - 54.0);
        let inset = 12.0;
        let x_fade = smootherstep(0.0, 2.0, p.x - inset)
            * smootherstep(0.0, 2.0, (res.x - inset) - p.x);
        if (dy < 0.8) {
            let dcov = (1.0 - smootherstep(0.0, 0.8, dy)) * coverage * x_fade * list_alpha;
            rgb = mix(rgb, u.palette[1].rgb, dcov * 0.64);
            a = max(a, dcov * 0.48);
        }
    }

    // Browse-section separator: the same thin rule at u.misc.x, scrolled with
    // the rows (subtract scroll_offset) and clipped to the results area.
    if (u.misc.x > 0.5) {
        let sy = u.misc.x - u.scroll_offset;
        if (sy > 61.0 && sy < res.y - 9.0) {
            let inset=12.0;
            let x_fade2=smootherstep(0.0,2.0,p.x-inset)
                *smootherstep(0.0,2.0,res.x-inset-p.x);
            // Pixel coverage of a stroke with exactly the outer outline width.
            let half_width=max(u.effects.x,0.0)*0.5;
            let pixel=1.0/max(raster_scale.y*csy,0.001);
            let dyl=abs(p.y-sy);
            let overlap=max(0.0,min(dyl+pixel*0.5,half_width)-max(dyl-pixel*0.5,-half_width));
            let dcov=clamp(overlap/pixel,0.0,1.0)*coverage*result_clip*x_fade2;
            let line_alpha=dcov*clamp(u.outline.a,0.0,1.0);
            let next_a=line_alpha+a*(1.0-line_alpha);
            rgb=(u.outline.rgb*line_alpha+rgb*a*(1.0-line_alpha))/max(next_a,0.00001);
            a=next_a;
        }
    }

    // Scrollbar on the right edge: a faint full-height track plus a brighter
    // rounded thumb (hidden when the list fits). RESULTS_TOP = 58.
    if (u.scrollbar_height > 0.5 && u.margin.z > u.misc.z) {
        let sb_x = res.x - 8.0;
        let track_top = u.misc.z;
        let track_bot = u.margin.z;
        let track_c = vec2<f32>(sb_x, (track_top + track_bot) * 0.5);
        let track_d = sd_control(p-track_c,6u);
        let track_cov = (1.0 - smootherstep(-0.75, 0.75, track_d)) * coverage * list_alpha;
        rgb = mix(rgb, u.palette[1].rgb, track_cov * 0.07);
        a = max(a, track_cov * 0.07);

        let thumb_c = vec2<f32>(sb_x, u.scrollbar_top + u.scrollbar_height * 0.5);
        let thumb_d = sd_control(p-thumb_c,7u);
        let thumb_cov = (1.0 - smootherstep(-0.75, 0.75, thumb_d)) * coverage * result_clip;
        let thumb_strength=mix(0.5,0.65,clamp(u.interaction.x,0.0,1.0));
        rgb = mix(rgb, u.palette[1].rgb, thumb_cov * thumb_strength);
        a = max(a, thumb_cov * 0.5);
    }

    // Partition the silhouette into two disjoint coverage weights. Blend the
    // outline over plain glass first, then weight by the ring coverage. The
    // content sample is restricted to the inner region. This avoids applying
    // edge coverage twice and makes the ring independent of the result list.
    let outline_coverage = max(coverage-inner_cov,0.0);
    let outline_alpha = clamp(u.outline.a,0.0,1.0);
    let ring_alpha = outline_alpha+edge_alpha*(1.0-outline_alpha);
    let ring_rgb = u.outline.rgb*outline_alpha+edge_rgb*edge_alpha*(1.0-outline_alpha);
    let panel_alpha = a*inner_cov+ring_alpha*outline_coverage;
    let panel_rgb = rgb*a*inner_cov+ring_rgb*outline_coverage;
    let final_alpha = panel_alpha+shadow_alpha*(1.0-panel_alpha);
    return vec4<f32>(panel_rgb,final_alpha)*u.anim.w;
}
