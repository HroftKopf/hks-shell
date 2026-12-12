struct Symbol { rect: vec4<f32>, color: vec4<f32>, effect_params: vec4<f32>, }
struct Uniforms { viewport: vec4<f32>, symbols: array<Symbol,3>, }
@group(0) @binding(0) var<uniform> u: Uniforms;
@group(0) @binding(1) var masks: texture_2d_array<f32>;
@group(0) @binding(2) var linear_sampler: sampler;
struct VertexOut {
    @builtin(position) position: vec4<f32>,
    @location(0) uv: vec2<f32>,
    @location(1) @interpolate(flat) index: u32,
}
@vertex
fn vs_main(@builtin(vertex_index) vertex:u32,@builtin(instance_index) index:u32)->VertexOut {
    let corners=array<vec2<f32>,6>(vec2<f32>(0,0),vec2<f32>(1,0),vec2<f32>(0,1),vec2<f32>(0,1),vec2<f32>(1,0),vec2<f32>(1,1));
    let uv=corners[vertex];
    let rect=u.symbols[index].rect;
    let px=rect.xy+uv*rect.zw;
    let ndc=px/u.viewport.xy*vec2<f32>(2.0,-2.0)+vec2<f32>(-1.0,1.0);
    return VertexOut(vec4<f32>(ndc,0.0,1.0),uv,index);
}
@fragment
fn fs_main(input:VertexOut)->@location(0) vec4<f32>{
    let s=u.symbols[input.index];
    let level=clamp(s.effect_params.x,0.0,6.0);
    let lo=i32(floor(level));
    let hi=min(lo+1,6);
    let base=i32(input.index)*7;
    let a=textureSampleLevel(masks,linear_sampler,input.uv,base+lo,0.0).r;
    let b=textureSampleLevel(masks,linear_sampler,input.uv,base+hi,0.0).r;
    let clip=smoothstep(s.effect_params.y-s.effect_params.z*0.5,s.effect_params.y+s.effect_params.z*0.5,input.uv.x);
    let alpha=mix(a,b,fract(level))*s.color.a*clip;
    return vec4<f32>(s.color.rgb*alpha,alpha);
}
