// Full-range BT.601: the inverse of GPUI's surface_fragment YCbCr matrix.

@group(0) @binding(0) var colour: texture_2d<f32>;

@vertex
fn vs_main(@builtin(vertex_index) index: u32) -> @builtin(position) vec4<f32> {
    let uv = vec2<f32>(f32((index << 1u) & 2u), f32(index & 2u));
    return vec4<f32>(uv.x * 2.0 - 1.0, 1.0 - uv.y * 2.0, 0.0, 1.0);
}

fn rgb_at(texel: vec2<i32>) -> vec3<f32> {
    let last = vec2<i32>(textureDimensions(colour)) - vec2<i32>(1);
    return textureLoad(colour, clamp(texel, vec2<i32>(0), last), 0).rgb;
}

@fragment
fn fs_luma(@builtin(position) position: vec4<f32>) -> @location(0) vec4<f32> {
    let rgb = rgb_at(vec2<i32>(position.xy));
    return vec4<f32>(dot(rgb, vec3<f32>(0.299, 0.587, 0.114)), 0.0, 0.0, 1.0);
}

@fragment
fn fs_chroma(@builtin(position) position: vec4<f32>) -> @location(0) vec4<f32> {
    let origin = vec2<i32>(position.xy) * 2;
    let rgb = (rgb_at(origin) + rgb_at(origin + vec2<i32>(1, 0)) + rgb_at(origin + vec2<i32>(0, 1))
        + rgb_at(origin + vec2<i32>(1, 1))) * 0.25;
    let cb = 0.5 + dot(rgb, vec3<f32>(-0.168736, -0.331264, 0.5));
    let cr = 0.5 + dot(rgb, vec3<f32>(0.5, -0.418688, -0.081312));
    return vec4<f32>(cb, cr, 0.0, 1.0);
}
