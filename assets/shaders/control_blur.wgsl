// First axis of separable Gaussian. Source and target never alias.
struct BlurPanel {
    rect: vec4<f32>,
    raster: vec4<f32>,
};
@group(0) @binding(0) var<uniform> u: BlurPanel;
@group(0) @binding(1) var source: texture_2d<f32>;
@group(0) @binding(2) var linear_sampler: sampler;
const GAUSS_OFFSETS = array<f32,13>(0.000000000,1.495370503,3.489199211,5.483031211,7.476868376,9.470712577,11.464565674,13.458429517,15.452305943,17.446196774,19.440103815,21.434028850,23.427973643);
const GAUSS_WEIGHTS = array<f32,13>(0.044615000,0.087867331,0.082623172,0.073959815,0.063024476,0.051126031,0.039481554,0.029024558,0.020312159,0.013532110,0.008582103,0.005181321,0.002977870);

@vertex fn vs_main(@builtin(vertex_index) i:u32)->@builtin(position) vec4<f32>{
    let p=array<vec2<f32>,3>(vec2<f32>(-1.0,-1.0),vec2<f32>(3.0,-1.0),vec2<f32>(-1.0,3.0));return vec4<f32>(p[i],0.0,1.0);
}
@fragment fn fs_main(@builtin(position) frag:vec4<f32>)->@location(0) vec4<f32>{
    let dims=vec2<f32>(textureDimensions(source));let uv=frag.xy/dims;
    if(u.raster.z>=0.99){return textureSampleLevel(source,linear_sampler,uv,0.0);}
    let blur_scale=select(1.0,0.16,u.raster.z>0.6);
    var result=textureSampleLevel(source,linear_sampler,uv,0.0)*GAUSS_WEIGHTS[0];
    for(var i=1u;i<13u;i+=1u){
        let delta=vec2<f32>(GAUSS_OFFSETS[i]*blur_scale/dims.x,0.0);
        result+=(textureSampleLevel(source,linear_sampler,uv+delta,0.0)+textureSampleLevel(source,linear_sampler,uv-delta,0.0))*GAUSS_WEIGHTS[i];
    }return result;
}
