// The source and target are sRGB views: textureLoad decodes RGB to linear
// light, averaging happens in linear space, and the target encodes once.
@group(0) @binding(0) var source: texture_2d<f32>;

@vertex
fn vs_main(@builtin(vertex_index) i: u32) -> @builtin(position) vec4<f32> {
    let positions = array<vec2<f32>, 3>(
        vec2<f32>(-1.0, -1.0), vec2<f32>(3.0, -1.0), vec2<f32>(-1.0, 3.0)
    );
    return vec4<f32>(positions[i], 0.0, 1.0);
}

@fragment
fn fs_main(@builtin(position) p: vec4<f32>) -> @location(0) vec4<f32> {
    let q = vec2<i32>(p.xy) * 2;
    return 0.25 * (
        textureLoad(source, q, 0) +
        textureLoad(source, q + vec2<i32>(1, 0), 0) +
        textureLoad(source, q + vec2<i32>(0, 1), 0) +
        textureLoad(source, q + vec2<i32>(1, 1), 0)
    );
}
