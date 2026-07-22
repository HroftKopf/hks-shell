// hks-shell glass mask — GPU port of the former SHM render_glass().
// Draws the surface silhouette (rounded rect, circular corners) with a light
// tint and a directional top-left rim, output as PREMULTIPLIED alpha so the
// compositor's liquid-glass effect (blur/refraction) shows through where alpha
// is low. This is only the CLIENT mask; blur/refraction are compositor-side.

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

// Signed distance to a rounded rectangle with circular corners.
fn sd_round_rect(p: vec2<f32>, half: vec2<f32>, r: f32) -> f32 {
    let q = abs(p) - half + vec2<f32>(r, r);
    return min(max(q.x, q.y), 0.0) + length(max(q, vec2<f32>(0.0, 0.0))) - r;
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
    // Buffer is rendered at 1.2x (physical); work in logical px so the layout
    // constants stay 1:1 while AA is computed at full physical density.
    let res = u.resolution / 1.2;
    let p = frag.xy / 1.2;
    let half = res * 0.5;
    let r = clamp(u.radius, 1.0, min(half.x, half.y) - 0.5);

    let dist = sd_round_rect(p - half, half, r);

    let feather = max(u.edge_feather, 0.5);
    let coverage = 1.0 - smootherstep(-feather, feather, dist);
    if (coverage <= 0.0) {
        return vec4<f32>(0.0, 0.0, 0.0, 0.0);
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

    // Magnifier icon on the left (22px, centered at x=35, row center y=34).
    let icon_center = vec2<f32>(35.0, 34.0);
    let ip = p - icon_center;
    let ring = abs(length(ip) - 8.0) - 1.1;
    let handle = sd_segment(ip, vec2<f32>(5.7, 5.7), vec2<f32>(11.5, 11.5)) - 1.1;
    let icon_d = min(ring, handle);
    let icon_cov = (1.0 - smootherstep(-0.75, 0.75, icon_d)) * coverage;
    rgb = mix(rgb, vec3<f32>(0.9, 0.9, 0.93), icon_cov);
    a = max(a, icon_cov * 0.85);

    // Mode chip pill before the input (width = mode_sel.z, left = 60).
    {
        let chip_left = 60.0;
        let chip_w = u.mode_sel.z;
        let cc = vec2<f32>(chip_left + chip_w * 0.5, 34.0);
        let ch = vec2<f32>(chip_w * 0.5, 18.0); // 36 tall
        let cd = sd_round_rect(p - cc, ch, 12.0);
        // Fill rgba(255,255,255,0.08).
        let fill = (1.0 - smootherstep(-0.75, 0.75, cd)) * coverage;
        rgb = mix(rgb, vec3<f32>(1.0, 1.0, 1.0), fill * 0.08);
        a = max(a, fill * 0.10);
        // 1px border rgba(255,255,255,0.32).
        let border = (1.0 - smootherstep(0.0, 1.0, abs(cd + 0.5))) * coverage;
        rgb = mix(rgb, vec3<f32>(1.0, 1.0, 1.0), border * 0.32);
        a = max(a, border * 0.32);
    }

    // Mode buttons on the right: a sliding indicator circle behind the active
    // one. Geometry matches renderer MODE_* (stride 52, margin 14, cy 34).
    {
        let seg_w = 52.0;
        let count = 3.0;
        let margin = 14.0;
        let cont_left = res.x - margin - count * seg_w;
        let cy = 34.0;
        let seg_cx = cont_left + (u.mode_sel.x + 0.5) * seg_w;
        // Ellipse: horizontally stretched by mode_sel.y during the move.
        let rx = 24.0 + u.mode_sel.y;
        let ry = 24.0;
        let q = p - vec2<f32>(seg_cx, cy);
        let seg_d = (length(q / vec2<f32>(rx, ry)) - 1.0) * min(rx, ry);
        let seg_cov = (1.0 - smootherstep(-0.75, 0.75, seg_d)) * coverage;
        rgb = mix(rgb, vec3<f32>(1.0, 1.0, 1.0), seg_cov * 0.20); // rgba(255,255,255,0.20)
        a = max(a, seg_cov * 0.20);
    }

    // Text caret in the search bar; caret_alpha fades it for a smooth blink.
    if (u.caret_x > 0.5) {
        let cd = sd_round_rect(p - vec2<f32>(u.caret_x, 34.0), vec2<f32>(1.0, 14.0), 1.0);
        let ccov = (1.0 - smootherstep(-0.75, 0.75, cd)) * coverage * u.caret_alpha;
        rgb = mix(rgb, vec3<f32>(1.0, 1.0, 1.0), ccov);
        a = max(a, ccov);
    }

    // Selected-row highlight: bright in the middle, fading to transparent
    // toward its edges (a feathered band, not a glow).
    if (u.sel_height > 0.5) {
        // Slightly larger inset on the right so the plate clears the scrollbar
        // thumb (its left edge sits at res.x - 11.5) instead of touching it.
        // Rows are inset 9px; selected plate radius 16 (spec).
        let inset = 9.0;
        let hl_center = vec2<f32>(res.x * 0.5, u.sel_top + u.sel_height * 0.5);
        let hl_half = vec2<f32>(res.x * 0.5 - inset, u.sel_height * 0.5 - 3.0);
        let hl_d = sd_round_rect(p - hl_center, hl_half, 16.0);
        // Clip a partially-scrolled selection at the divider (top only).
        let clip = step(68.0, p.y);
        let hl_cov = (1.0 - smootherstep(-0.75, 0.75, hl_d)) * coverage * clip;
        rgb = mix(rgb, vec3<f32>(1.0, 1.0, 1.0), hl_cov * 0.14); // rgba(255,255,255,0.14)
        a = max(a, hl_cov * 0.20);
    }

    // Rounded tile behind each result icon (42px, radius 12; column center 46).
    // RESULTS_TOP=76, ROW_H=66. Rows scroll by scroll_offset; clipped at divider.
    if (u.row_count > 0.5 && p.y > 68.0) {
        let row = floor((p.y - 76.0 + u.scroll_offset) / 66.0);
        if (row >= 0.0 && row < u.row_count) {
            let row_top = 76.0 + row * 66.0 - u.scroll_offset;
            let tile_center = vec2<f32>(46.0, row_top + 33.0);
            let td = sd_round_rect(p - tile_center, vec2<f32>(21.0, 21.0), 12.0);
            let tcov = (1.0 - smootherstep(-1.0, 1.0, td)) * coverage;
            rgb = mix(rgb, vec3<f32>(0.90, 0.90, 0.92), tcov * 0.85);
            a = max(a, tcov * 0.85);
        }
    }

    // Hairline divider under the search row (y=68), only when results show.
    if (res.y > 80.0) {
        let dy = abs(p.y - 68.0);
        if (dy < 0.8 && p.x > 24.0 && p.x < res.x - 24.0) {
            let dcov = (1.0 - smootherstep(0.0, 0.8, dy)) * coverage;
            rgb = mix(rgb, vec3<f32>(1.0, 1.0, 1.0), dcov * 0.35);
            a = max(a, dcov * 0.35);
        }
    }

    // Scrollbar on the right edge: a faint full-height track plus a brighter
    // rounded thumb (hidden when the list fits). RESULTS_TOP = 58.
    if (u.scrollbar_height > 0.5) {
        let sb_x = res.x - 9.0;
        let track_top = 78.0;
        let track_bot = res.y - 10.0;
        let track_c = vec2<f32>(sb_x, (track_top + track_bot) * 0.5);
        let track_d = sd_round_rect(p - track_c, vec2<f32>(1.5, (track_bot - track_top) * 0.5), 1.5);
        let track_cov = (1.0 - smootherstep(-0.75, 0.75, track_d)) * coverage;
        rgb = mix(rgb, vec3<f32>(1.0, 1.0, 1.0), track_cov * 0.07);
        a = max(a, track_cov * 0.07);

        let thumb_c = vec2<f32>(sb_x, u.scrollbar_top + u.scrollbar_height * 0.5);
        let thumb_d = sd_round_rect(p - thumb_c, vec2<f32>(2.5, u.scrollbar_height * 0.5 - 1.0), 2.5);
        let thumb_cov = (1.0 - smootherstep(-0.75, 0.75, thumb_d)) * coverage;
        rgb = mix(rgb, vec3<f32>(1.0, 1.0, 1.0), thumb_cov * 0.5);
        a = max(a, thumb_cov * 0.5);
    }

    let final_alpha = a * coverage;

    // Premultiplied output.
    return vec4<f32>(rgb * final_alpha, final_alpha);
}
