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

// Per-row stagger-reveal opacity (matches renderer::reveal_alpha). Row `row`
// fades in `0.0225` s after the one above it, over `0.08` s.
fn reveal_a(row: f32) -> f32 {
    return smootherstep(0.0, 0.08, u.anim.x - row * 0.0225);
}

// Signed distance to a continuous ("squircle") rounded rectangle. The corner is
// a p-norm superellipse instead of a quarter circle: `smoothing = 0` reproduces
// the plain circular rounded rect exactly (n = 2, circular arc); higher values
// raise the exponent so the curve leaves the straight edge earlier and curvature
// ramps up smoothly toward the corner (G2-continuous, no visible arc junction),
// giving the inflated/oval look of the macOS Spotlight panel.
//
// The bounding box is unchanged, so smoothing does not alter the element's size.
// Because a superellipse corner hugs the box corner, at a fixed `r` it reads as a
// *smaller* radius than the circle; to keep the visible corner the SAME size the
// effective radius is compensated upward with the exponent (`k = 1` at n = 2, so
// smoothing = 0 is untouched), then clamped to `min(half)` so it never self-
// intersects on small elements. A first-order gradient normalisation keeps |grad|
// ~ 1 everywhere, so distance-based borders/rings stay a constant width around the
// whole perimeter (they don't thicken at the corners). On near-capsule elements
// (little flat edge left) the smoothing is attenuated back toward circular so the
// caps don't deform.
fn sd_squircle(p: vec2<f32>, half: vec2<f32>, r: f32, smoothing: f32) -> f32 {
    // Fade smoothing out as the remaining flat edge shrinks (capsule-safe).
    let flat0 = min(half.x, half.y) - r;
    let atten = smootherstep(0.0, 0.35, flat0 / max(r, 0.001));
    let n = 2.0 + 3.0 * clamp(smoothing, 0.0, 1.0) * atten;
    // Radius compensation: keep the corner's apex the same distance from the box
    // corner as the plain circle of radius r would sit. k(2) = 1 (no change).
    let k = (1.0 - 0.70710678) / (1.0 - pow(2.0, -1.0 / n));
    let rc = clamp(r * k, r, min(half.x, half.y) - 0.5);
    let q = abs(p) - half + vec2<f32>(rc, rc);
    let inner = min(max(q.x, q.y), 0.0);
    let m = max(q, vec2<f32>(0.0, 0.0));
    // Straight-edge / interior region: identical to the circular case.
    let sum = pow(m.x, n) + pow(m.y, n);
    if (sum <= 0.0) {
        return inner - rc;
    }
    let norm = pow(sum, 1.0 / n);
    // |grad(norm)| = sqrt((mx/norm)^(2(n-1)) + (my/norm)^(2(n-1))); == 1 at n = 2.
    let gx = pow(m.x / norm, n - 1.0);
    let gy = pow(m.y / norm, n - 1.0);
    let gmag = max(sqrt(gx * gx + gy * gy), 1.0e-4);
    return inner + (norm - rc) / gmag;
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
fn liquid_union(a:f32,b:f32,k:f32)->f32 {
    if k<=0.0001 {return min(a,b);}
    let h=max(k-abs(a-b),0.0)/k;
    return min(a,b)-h*h*k*0.25;
}
// Same logical geometry as renderer/mode_selector.rs.
fn raw_width(t:f32)->f32 {
    if t<=0.15 {let q=clamp((t-0.0)/0.15,0.0,1.0);return 0.0+q*(0.0+q*(26.3492063+q*-6.3492063));}
    if t<=0.3 {let q=clamp((t-0.15)/0.15,0.0,1.0);return 20.0+q*(33.6507937+q*(154.932992+q*-82.5837857));}
    if t<=0.43 {let q=clamp((t-0.3)/0.13,0.0,1.0);return 126.0+q*(82.9966979+q*(57.8457866+q*-64.8424845));}
    if t<=0.55 {let q=clamp((t-0.43)/0.12,0.0,1.0);return 202.0+q*(3.8407547+q*(-1.6815093+q*-0.1592453));}
    if t<=0.74 {let q=clamp((t-0.55)/0.19,0.0,1.0);return 204.0+q*(0.0+q*(-54.0+q*36.0));}
    if t<=1.0 {let q=clamp((t-0.74)/0.26,0.0,1.0);return 186.0+q*(0.0+q*(0.0+q*0.0));}
    return 186.0;
}
fn raw_x0(t:f32)->f32 {
    if t<=0.15 {let q=clamp((t-0.0)/0.15,0.0,1.0);return -107.0+q*(0.0+q*(-3.5625+q*0.5625));}
    if t<=0.3 {let q=clamp((t-0.15)/0.15,0.0,1.0);return -110.0+q*(-5.4375+q*(-53.6828673+q*30.1203673));}
    if t<=0.43 {let q=clamp((t-0.3)/0.13,0.0,1.0);return -139.0+q*(-19.4498484+q*(-9.1003033+q*12.5501516));}
    if t<=0.55 {let q=clamp((t-0.43)/0.12,0.0,1.0);return -155.0+q*(0.0+q*(1.4381779+q*-0.4381779));}
    if t<=0.68 {let q=clamp((t-0.55)/0.13,0.0,1.0);return -154.0+q*(1.691974+q*(8.6160521+q*-6.308026));}
    if t<=0.83 {let q=clamp((t-0.68)/0.15,0.0,1.0);return -150.0+q*(0.0+q*(-6.0+q*4.0));}
    if t<=1.0 {let q=clamp((t-0.83)/0.17,0.0,1.0);return -152.0+q*(0.0+q*(3.0+q*-2.0));}
    return -151.0;
}
fn raw_x1(t:f32)->f32 {
    if t<=0.15 {let q=clamp((t-0.0)/0.15,0.0,1.0);return -65.0+q*(0.0+q*(-3.5625+q*0.5625));}
    if t<=0.3 {let q=clamp((t-0.15)/0.15,0.0,1.0);return -68.0+q*(-5.4375+q*(-65.1084682+q*41.5459682));}
    if t<=0.43 {let q=clamp((t-0.3)/0.13,0.0,1.0);return -97.0+q*(-9.5476609+q*(1.0953218+q*2.4523391));}
    if t<=0.55 {let q=clamp((t-0.43)/0.12,0.0,1.0);return -103.0+q*(0.0+q*(13.4522293+q*-5.4522293));}
    if t<=0.66 {let q=clamp((t-0.55)/0.11,0.0,1.0);return -95.0+q*(9.6687898+q*(22.6624204+q*-18.3312102));}
    if t<=0.76 {let q=clamp((t-0.66)/0.1,0.0,1.0);return -81.0+q*(0.0+q*(-7.7275542+q*3.7275542));}
    if t<=0.89 {let q=clamp((t-0.76)/0.13,0.0,1.0);return -85.0+q*(-5.5541796+q*(-6.8916409+q*6.4458204));}
    if t<=1.0 {let q=clamp((t-0.89)/0.11,0.0,1.0);return -91.0+q*(0.0+q*(6.0+q*-4.0));}
    return -89.0;
}
fn raw_x2(t:f32)->f32 {
    if t<=0.15 {let q=clamp((t-0.0)/0.15,0.0,1.0);return -27.0+q*(0.0+q*(-3.7826087+q*0.7826087));}
    if t<=0.3 {let q=clamp((t-0.15)/0.15,0.0,1.0);return -30.0+q*(-5.2173913+q*(-47.4287189+q*32.6461102));}
    if t<=0.43 {let q=clamp((t-0.3)/0.13,0.0,1.0);return -50.0+q*(-1.851632+q*(0.7032641+q*0.148368));}
    if t<=0.55 {let q=clamp((t-0.43)/0.12,0.0,1.0);return -51.0+q*(0.0+q*(14.9066874+q*-5.9066874));}
    if t<=0.7 {let q=clamp((t-0.55)/0.15,0.0,1.0);return -42.0+q*(15.1166407+q*(41.7667185+q*-32.8833593));}
    if t<=0.81 {let q=clamp((t-0.7)/0.11,0.0,1.0);return -18.0+q*(0.0+q*(-4.6363636+q*1.6363636));}
    if t<=0.92 {let q=clamp((t-0.81)/0.11,0.0,1.0);return -21.0+q*(-4.3636364+q*(-15.2727273+q*11.6363636));}
    if t<=1.0 {let q=clamp((t-0.92)/0.08,0.0,1.0);return -29.0+q*(0.0+q*(6.0+q*-4.0));}
    return -27.0;
}
fn raw_rad1(t:f32)->f32 {
    if t<=0.38 {let q=clamp((t-0.0)/0.38,0.0,1.0);return 20.0+q*(0.0+q*(1.0042805+q*-0.0042805));}
    if t<=0.58 {let q=clamp((t-0.38)/0.2,0.0,1.0);return 21.0+q*(1.0503787+q*(14.3992427+q*-9.9496213));}
    if t<=1.0 {let q=clamp((t-0.58)/0.42,0.0,1.0);return 26.5+q*(0.0+q*(0.0+q*0.0));}
    return 26.5;
}
fn raw_rad2(t:f32)->f32 {
    if t<=0.38 {let q=clamp((t-0.0)/0.38,0.0,1.0);return 17.0+q*(0.0+q*(1.0250896+q*-0.0250896));}
    if t<=0.58 {let q=clamp((t-0.38)/0.2,0.0,1.0);return 18.0+q*(1.0394265+q*(7.921147+q*-3.9605735));}
    if t<=0.72 {let q=clamp((t-0.58)/0.14,0.0,1.0);return 23.0+q*(3.5+q*(3.5+q*-3.5));}
    if t<=1.0 {let q=clamp((t-0.72)/0.28,0.0,1.0);return 26.5+q*(0.0+q*(0.0+q*0.0));}
    return 26.5;
}

fn track_width(t:f32)->f32 {
    let h=0.045*smoothstep(0.0,0.12,t)*smoothstep(0.0,0.12,1.0-t);
    return raw_width(t-h)*0.25+raw_width(t)*0.5+raw_width(t+h)*0.25;
}
fn track_x0(t:f32)->f32 {
    let h=0.045*smoothstep(0.0,0.12,t)*smoothstep(0.0,0.12,1.0-t);
    return raw_x0(t-h)*0.25+raw_x0(t)*0.5+raw_x0(t+h)*0.25;
}
fn track_x1(t:f32)->f32 {
    let h=0.045*smoothstep(0.0,0.12,t)*smoothstep(0.0,0.12,1.0-t);
    return raw_x1(t-h)*0.25+raw_x1(t)*0.5+raw_x1(t+h)*0.25;
}
fn track_x2(t:f32)->f32 {
    let h=0.045*smoothstep(0.0,0.12,t)*smoothstep(0.0,0.12,1.0-t);
    return raw_x2(t-h)*0.25+raw_x2(t)*0.5+raw_x2(t+h)*0.25;
}
fn track_rad1(t:f32)->f32 {
    let h=0.045*smoothstep(0.0,0.12,t)*smoothstep(0.0,0.12,1.0-t);
    return raw_rad1(t-h)*0.25+raw_rad1(t)*0.5+raw_rad1(t+h)*0.25;
}
fn track_rad2(t:f32)->f32 {
    let h=0.045*smoothstep(0.0,0.12,t)*smoothstep(0.0,0.12,1.0-t);
    return raw_rad2(t-h)*0.25+raw_rad2(t)*0.5+raw_rad2(t+h)*0.25;
}

fn mode_center(w:f32,t:f32,i:u32)->f32 {
    var offset=track_x2(t);
    if i==0u {offset=track_x0(t);}
    if i==1u {offset=track_x1(t);}
    return w+offset*clamp(w/580.0,0.0,1.0);
}
fn mode_radius(unit:f32,t:f32,i:u32)->f32 {
    var r=track_rad2(t);
    if i==0u {r=26.5;}
    if i==1u {r=track_rad1(t);}
    return r*unit;
}
fn mode_neck(unit:f32,t:f32,i:u32)->f32 {
    var range=vec2<f32>(0.59,0.75);
    if i==0u {range=vec2<f32>(0.22,0.43);}
    if i==1u {range=vec2<f32>(0.46,0.62);}
    return 28.0*unit*(1.0-smoothstep(range.x,range.y,t));
}
fn launcher_distance(p:vec2<f32>)->f32 {
    let res=u.resolution;
    let half=res*0.5;
    let rr=clamp(u.radius,1.0,min(half.x,half.y)-0.5);
    var old=sd_squircle(p-half,half,rr,0.0);
    if u.panel.w>0.0 {old=sd_continuous_panel(p-half);}
    let t=clamp(u.mode_sel.y,0.0,1.0);
    if t<=0.0 || res.y>54.01 {return old;}
    let unit=clamp(res.x/580.0,0.0,1.0);
    let width=res.x-track_width(t)*unit;
    let mid=vec2<f32>(width*0.5,27.0);
    var d=sd_squircle(p-mid,mid, min(rr,min(mid.x,mid.y)-0.5),0.0);
    if u.panel.w>0.0 {
        let hw=max(mid.x-0.5,0.5);
        let radius=min(u.panel.z,hw/u.panel.w);
        d=sd_continuous_shape(p-mid,vec2<f32>(hw,27.0),radius);
    }
    for(var i=0u;i<3u;i+=1u) {
        let cx=mode_center(res.x,t,i);
        d=liquid_union(d,length(p-vec2<f32>(cx,27.0))-mode_radius(unit,t,i),mode_neck(unit,t,i));
    }
    // Keep the material inside the original search-row height, while
    // retaining independent horizontal trajectories and the exterior shadow.
    return max(mix(old,d,smoothstep(0.0,0.22,t)),abs(p.y-27.0)-27.0);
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

// Signed distance to a line segment a-b.
fn sd_segment(p: vec2<f32>, a: vec2<f32>, b: vec2<f32>) -> f32 {
    let pa = p - a;
    let ba = b - a;
    let h = clamp(dot(pa, ba) / dot(ba, ba), 0.0, 1.0);
    return length(pa - ba * h);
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
    // before per-fragment branches. Convert the gradient to a design-space
    // normal for the continuous directional shadow.
    let grad = vec2<f32>(dpdx(dist),dpdy(dist));
    let aa = max(0.5*length(grad),0.0001);
    let normal = grad*vec2<f32>(csx,csy);
    let ny = clamp(normal.y/max(length(normal),0.0001),-1.0,1.0);
    let feather = select(max(u.edge_feather,0.5),aa,u.panel.w>0.0);
    let coverage = 1.0 - smoothstep(-feather,feather,dist);
    let inner_cov = 1.0-smoothstep(-feather,feather,dist+max(u.effects.x,0.0));
    var shadow_alpha = 0.0;
    if (u.panel.w > 0.0 && u.effects.y > 0.0) {
        // Dynamic sigma is bounded by geometry::MAX_SHADOW_SIGMA; the
        // transparent margin accommodates the maximum tail and y offset.
        let sigma = clamp(u.effects.z, 1.0, 25.0);
        // One soft exterior shadow on the entire perimeter. Weight by the
        // outward normal, not vertical position: long sides stay consistent,
        // and the intensity changes gradually around each curved corner.
        let directional = 0.42
            + 0.58*smootherstep(0.0,1.0,max(ny,0.0))
            - 0.24*smootherstep(0.0,1.0,max(-ny,0.0));
        if (dist > 0.0 && dist < 3.25*sigma+abs(u.effects.w)) {
            let shadow_d = launcher_distance(p-vec2<f32>(0.0,u.effects.w));
            let z = shadow_d/sigma;
            let falloff = gaussian_shadow_edge(z);
            let tail = 1.0-smootherstep(2.75,3.25,z);
            // Strictly zero on and inside the contour, no shadow under glass.
            let outside = smootherstep(0.0,max(2.0*aa,1.0),dist);
            shadow_alpha = falloff * tail * outside * directional * clamp(u.effects.y,0.0,1.0);
        }
    }
    if (coverage <= 0.0) {
        return vec4<f32>(0.0,0.0,0.0,shadow_alpha*u.anim.w);
    }

    let inside = max(-dist, 0.0);
    let material_fade = smootherstep(0.0, max(u.material_fade_width, 1.0), inside);
    let eas = clamp(u.edge_alpha_scale, 0.0, 1.0);
    let edge_material_scale = eas + (1.0 - eas) * material_fade;

    let n = p / res;
    let top_left = (1.0 - n.x) * 0.45 + (1.0 - n.y) * 0.55;
    let edge_factor = 1.0 - smootherstep(0.0, max(u.border_width, 0.01), inside);
    let border_highlight = edge_factor * pow(max(top_left, 0.0), 2.2) * u.highlight_strength;

    var rgb = u.tint;
    rgb = rgb + (vec3<f32>(1.0, 1.0, 1.0) - rgb) * border_highlight;

    var a = clamp(u.base_alpha * edge_material_scale + border_highlight * 0.12, 0.0, 0.65);

    // Keep an unmodified material sample for the outline ring. Inner controls
    // and row plates must not brighten or thicken the perimeter.
    let edge_rgb = rgb;
    let edge_alpha = a;
    // The result viewport ends 9 logical px above the panel bottom.
    // A one-pixel transition keeps moving plates from producing a hard seam.
    let result_clip = smootherstep(59.0,60.0,p.y)
        * (1.0-smootherstep(res.y-10.0,res.y-9.0,p.y));

    // Magnifier icon on the left (centered at x=28, row center y=27.0).
    let icon_center = vec2<f32>(28.0, 26.0);
    let ip = p - icon_center;
    let ring = abs(length(ip) - 6.5) - 1.3;
    let handle = sd_segment(ip, vec2<f32>(4.6, 4.6), vec2<f32>(9.3, 9.3)) - 1.3;
    let icon_d = min(ring, handle);
    let icon_cov = (1.0 - smootherstep(-0.75, 0.75, icon_d)) * coverage;
    rgb = mix(rgb, vec3<f32>(0.9, 0.9, 0.93), icon_cov);
    a = max(a, icon_cov * 0.85);

    // The mode buttons are part of the outer liquid silhouette, not painted
    // over a rectangular plate. Tint only the selected detached button.
    let t=clamp(u.mode_sel.y,0.0,1.0);
    if t>0.0 && res.y<=54.01 && u.mode_sel.x>=1.0 {
        let unit=clamp(res.x/580.0,0.0,1.0);
        let i=u32(clamp(u.mode_sel.x-1.0,0.0,2.0));
        let cx=mode_center(res.x,t,i);
        let d=length(p-vec2<f32>(cx,27.0))-mode_radius(unit,t,i);
        let selected=(1.0-smoothstep(-0.75,0.75,d))*coverage*smoothstep(0.82,1.0,t);
        rgb=mix(rgb,vec3<f32>(1.0),selected*0.20);
        a=max(a,selected*0.20);
    }

    // Text caret in the search bar; caret_alpha fades it for a smooth blink.
    if (u.caret_x > 0.5) {
        let cd = sd_squircle(p - vec2<f32>(u.caret_x, 27.0), vec2<f32>(0.9, 11.3), 0.9, u.corners.w);
        let ccov = (1.0 - smootherstep(-0.75, 0.75, cd)) * coverage * u.caret_alpha;
        rgb = mix(rgb, vec3<f32>(1.0, 1.0, 1.0), ccov);
        a = max(a, ccov);
    }

    // Mouse-hover highlight: a subtler plate under the row the pointer is over
    // (extra.y = its top edge in logical px; <= 0 => none). Same shape as the
    // selection plate, lower opacity.
    if (u.extra.y > 0.5) {
        let inset = 12.0;
        let hv_center = vec2<f32>(res.x * 0.5, u.extra.y + 53.0 * 0.5);
        let hv_half = vec2<f32>(res.x * 0.5 - inset, 53.0 * 0.5 - 2.5);
        let hv_d = sd_squircle(p - hv_center, hv_half, 20.5, u.corners.y);
        let clip = result_clip;
        let hv_cov = (1.0 - smootherstep(-0.75, 0.75, hv_d)) * coverage * clip;
        rgb = mix(rgb, vec3<f32>(1.0, 1.0, 1.0), hv_cov * 0.22);
        a = max(a, hv_cov * 0.22);
    }

    // Selected-row highlight: bright in the middle, fading to transparent
    // toward its edges (a feathered band, not a glow).
    if (u.sel_height > 0.5) {
        // Slightly larger inset on the right so the plate clears the scrollbar
        // thumb (its left edge sits at res.x - 11.5) instead of touching it.
        // Rows inset from the panel edge; selected plate radius 20.5.
        let inset = 12.0;
        let hl_center = vec2<f32>(res.x * 0.5, u.sel_top + u.sel_height * 0.5);
        let hl_half = vec2<f32>(res.x * 0.5 - inset, u.sel_height * 0.5 - 2.5);
        let hl_d = sd_squircle(p - hl_center, hl_half, 20.5, u.corners.y);
        // Clip a partially-scrolled selection 6px below the divider (top only).
        let clip = result_clip;
        // Fade the plate in with its row during the stagger-reveal.
        let sel_row = round((u.sel_top - 61.0 + u.scroll_offset) / 53.0);
        let hl_cov = (1.0 - smootherstep(-0.75, 0.75, hl_d)) * coverage * clip * reveal_a(sel_row);
        // Suppress the normal highlight on the calculator field row (it gets its
        // own bordered plate below).
        let sel_ok = select(1.0, 0.0, u.misc.y > 0.5 && sel_row < 0.5);
        rgb = mix(rgb, vec3<f32>(1.0, 1.0, 1.0), hl_cov * 0.40 * sel_ok);
        a = max(a, hl_cov * 0.40 * sel_ok);
    }

    // Calculator field: a distinct plate for row 0 (darker fill + 2px border),
    // shown when a calc answer is present (u.misc.y > 0.5).
    if (u.misc.y > 0.5 && res.y > 64.0) {
        let inset = 12.0;
        let top = 61.0 - u.scroll_offset;
        // The card grows downward (top edge fixed) to fit a tall/wrapped answer.
        let grow = max(u.extra.x, 0.0);
        let c = vec2<f32>(res.x * 0.5, top + 28.5 + grow * 0.5);
        let half = vec2<f32>(res.x * 0.5 - inset, 27.0 + grow * 0.5);
        let d = sd_squircle(p - c, half, 23.5, u.corners.z);
        let clip = result_clip;
        // Same fill as the mode chip ("All" pill): a light translucent plate.
        let fill = (1.0 - smootherstep(-0.75, 0.75, d)) * coverage * clip;
        rgb = mix(rgb, vec3<f32>(1.0, 1.0, 1.0), fill * 0.40);
        a = max(a, fill * 0.40);
        // 2px border (ring on the plate edge).
        let border = (1.0 - smootherstep(0.5, 1.5, abs(d))) * coverage * clip;
        rgb = mix(rgb, vec3<f32>(1.0, 1.0, 1.0), border * 0.35);
        a = max(a, border * 0.35);

        // Copy button background on the right (replaces the "↵ open" hint).
        // The whole calc row already copies on click; the existing hit-test
        // handles the click, no separate region needed.
        let bc = vec2<f32>(res.x - 34.0, top + 28.5); // stays by the first line
        let bd = length(p - bc) - 13.0; // circular button
        // Brighten on hover (misc.w = copy-button hover, 0 or 1).
        let bg_str = 0.26 + step(0.5, u.misc.w) * 0.24;
        let bbg = (1.0 - smootherstep(-0.75, 0.75, bd)) * coverage * clip;
        rgb = mix(rgb, vec3<f32>(1.0, 1.0, 1.0), bbg * bg_str);
        a = max(a, bbg * (bg_str + 0.06));
        // The shared copy SVG is painted by the retained Glyphon batch.
    }

    // Rounded tile behind each result icon (34px, radius 10; column center 37).
    // RESULTS_TOP=61, ROW_H=53. Rows scroll by scroll_offset; clipped at divider.
    if (u.row_count > 0.5 && result_clip > 0.0) {
        let row = floor((p.y - 61.0 + u.scroll_offset) / 53.0);
        // No icon tile on the calculator field row.
        if (row >= 0.0 && row < u.row_count && !(u.misc.y > 0.5 && row < 0.5)) {
            let row_top = 61.0 + row * 53.0 - u.scroll_offset;
            let tile_center = vec2<f32>(37.0, row_top + 26.5);
            // Selected row's tile grows with the lift (mode_sel.w = sel_grow).
            let sel_row = round((u.sel_top - 61.0 + u.scroll_offset) / 53.0);
            let is_sel = u.sel_height > 0.5 && abs(row - sel_row) < 0.5;
            let grow = select(0.0, 2.5 * u.mode_sel.w, is_sel);
            let td = sd_squircle(p - tile_center, vec2<f32>(17.0 + grow, 17.0 + grow), 12.0 + grow * 0.5, u.corners.w);
            // Fade the tile in with its row during the stagger-reveal.
            let tcov = (1.0 - smootherstep(-1.0, 1.0, td)) * coverage * result_clip * reveal_a(row);
            rgb = mix(rgb, vec3<f32>(0.78, 0.78, 0.81), tcov * 0.85);
            a = max(a, tcov * 0.85);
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
            let dcov = (1.0 - smootherstep(0.0, 0.8, dy)) * coverage * x_fade;
            rgb = mix(rgb, vec3<f32>(1.0, 1.0, 1.0), dcov * 0.64);
            a = max(a, dcov * 0.48);
        }
    }

    // Browse-section separator: the same thin rule at u.misc.x, scrolled with
    // the rows (subtract scroll_offset) and clipped to the results area.
    if (u.misc.x > 0.5) {
        let sy = u.misc.x - u.scroll_offset;
        if (sy > 61.0 && sy < res.y - 9.0) {
            // Identical to the search-row rule: 0.8px soft half-width, same
            // 12px inset with a 2px end-fade, same brightness.
            let inset = 12.0;
            let x_fade2 = smootherstep(0.0, 2.0, p.x - inset)
                * smootherstep(0.0, 2.0, (res.x - inset) - p.x);
            let dyl = abs(p.y - sy);
            if (dyl < 1.7) {
                // Dim to match the search-row rule's *look* on the darker results
                // area (a white line reads brighter there than the same values on
                // the lit bar glass, so the multipliers are much lower).
                let dcov = (1.0 - smootherstep(0.0, 1.7, dyl)) * coverage * result_clip * x_fade2;
                rgb = mix(rgb, vec3<f32>(1.0, 1.0, 1.0), dcov * 0.28);
                a = max(a, dcov * 0.22);
            }
        }
    }

    // Scrollbar on the right edge: a faint full-height track plus a brighter
    // rounded thumb (hidden when the list fits). RESULTS_TOP = 58.
    if (u.scrollbar_height > 0.5 && res.y-16.0 > u.misc.z) {
        let sb_x = res.x - 8.0;
        let track_top = u.misc.z;
        let track_bot = res.y - 16.0;
        let track_c = vec2<f32>(sb_x, (track_top + track_bot) * 0.5);
        let track_d = sd_squircle(p - track_c, vec2<f32>(1.5, (track_bot - track_top) * 0.5), 1.5, u.corners.w);
        let track_cov = (1.0 - smootherstep(-0.75, 0.75, track_d)) * coverage;
        rgb = mix(rgb, vec3<f32>(1.0, 1.0, 1.0), track_cov * 0.07);
        a = max(a, track_cov * 0.07);

        let thumb_c = vec2<f32>(sb_x, u.scrollbar_top + u.scrollbar_height * 0.5);
        let thumb_d = sd_squircle(p - thumb_c, vec2<f32>(2.5, u.scrollbar_height * 0.5 - 1.0), 2.5, u.corners.w);
        let thumb_cov = (1.0 - smootherstep(-0.75, 0.75, thumb_d)) * coverage * result_clip;
        rgb = mix(rgb, vec3<f32>(1.0, 1.0, 1.0), thumb_cov * 0.5);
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
