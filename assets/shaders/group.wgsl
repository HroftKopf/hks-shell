// Composite isolated premultiplied content exactly once.
struct Panel {
    rect: vec4<f32>, // logical x, y, width, height
    raster: vec4<f32>, // target raster scale x/y
    panel: vec4<f32>, // half extents, corner extent, span
    fill: vec4<f32>,
    outline: vec4<f32>,
    style: vec4<f32>, // outline width, opacity, unused
    clip: vec4<f32>, // inherited logical clip rectangle
    planes: array<vec4<f32>, 128>,
};
@group(0) @binding(0) var<uniform> u: Panel;

@group(0) @binding(1) var source: texture_2d<f32>;
@group(0) @binding(2) var linear_sampler:sampler;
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
    let logical = frag.xy / u.raster.xy;
    // For the scroll opening, extrude the upper half of the capsule
    // down through the entire viewport. Never evaluate its lower arc:
    // that arc used to cut the moving icon before it reached the glass.
    let center = u.rect.xy+u.rect.zw*0.5;
    let mask_pos = vec2<f32>(logical.x,select(logical.y,min(logical.y,center.y),u.style.z>1.5));
    let d = sd_continuous_panel(mask_pos-center);
    let aa = max(0.5*length(vec2<f32>(dpdx(d),dpdy(d))),0.0001);
    let mask = select(1.0,1.0-smoothstep(-aa,aa,d),u.style.z>0.5);
    let inside=all(logical>=u.clip.xy) && all(logical<u.clip.xy+u.clip.zw);
    if (!inside) {return vec4<f32>(0.0);}
    var rgba=textureLoad(source,vec2<i32>(frag.xy),0);
    if u.style.w>0.01 {
        let dimensions=vec2<f32>(textureDimensions(source));
        let weights=array<f32,5>(1.0,4.0,6.0,4.0,1.0);
        rgba=vec4<f32>(0.0);
        for(var y=0;y<5;y=y+1){
            for(var x=0;x<5;x=x+1){
                let delta=vec2<f32>(f32(x-2),f32(y-2))*u.style.w*u.raster.xy*0.5;
                let pos=frag.xy+delta;
                if all(pos>=vec2<f32>(0.0))&&all(pos<dimensions){
                    rgba+=textureSampleLevel(source,linear_sampler,pos/dimensions,0.0)*weights[x]*weights[y];
                }
            }
        }
        rgba/=256.0;
    }
    // Only groups explicitly requesting a soft viewport edge use this.
    let edge = select(1.0,smoothstep(0.0,max(u.raster.z,0.001),logical.y-u.clip.y),u.raster.z>0.01);
    return rgba * mask * edge * clamp(u.style.y,0.0,1.0);
}
