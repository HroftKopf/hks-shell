struct Transition { pose: vec4<f32>, geometry: vec4<f32> }
@group(0) @binding(0) var scene: texture_2d<f32>;
@group(0) @binding(1) var linear_sampler: sampler;
@group(0) @binding(2) var<uniform> u: Transition;
@vertex fn vs_main(@builtin(vertex_index) i: u32) -> @builtin(position) vec4<f32> {
    let p = array<vec2<f32>,3>(vec2<f32>(-1.0,-1.0),vec2<f32>(3.0,-1.0),vec2<f32>(-1.0,3.0));
    return vec4<f32>(p[i],0.0,1.0);
}
fn sample_scene(p: vec2<f32>) -> vec4<f32> {
    let uv = p / u.geometry.zw;
    if any(uv < vec2<f32>(0.0)) || any(uv > vec2<f32>(1.0)) { return vec4<f32>(0.0); }
    return textureSampleLevel(scene,linear_sampler,uv,0.0);
}
@fragment fn fs_main(@builtin(position) pos: vec4<f32>) -> @location(0) vec4<f32> {
    let p = u.geometry.xy + (pos.xy-u.geometry.xy)/u.pose.xy;
    if u.pose.w <= 0.01 { return sample_scene(p)*u.pose.z; }
    let weights = array<f32,5>(1.0,4.0,6.0,4.0,1.0);
    var color = vec4<f32>(0.0);
    for(var y=0; y<5; y=y+1) {
        for(var x=0; x<5; x=x+1) {
            let delta = vec2<f32>(f32(x-2),f32(y-2))*u.pose.w*0.5;
            color += sample_scene(p+delta)*weights[x]*weights[y];
        }
    }
    return color*(u.pose.z/256.0);
}
