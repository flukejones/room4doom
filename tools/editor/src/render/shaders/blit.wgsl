// Copies the finished map canvas into the widget's bounds with a fullscreen triangle.

@group(0) @binding(0) var canvas: texture_2d<f32>;
@group(0) @binding(1) var nearest: sampler;

struct VertexOut {
    @builtin(position) position: vec4<f32>,
    @location(0) uv: vec2<f32>,
}

@vertex
fn vs_blit(@builtin(vertex_index) index: u32) -> VertexOut {
    let uv = vec2<f32>(f32((index << 1u) & 2u), f32(index & 2u));
    return VertexOut(vec4<f32>(uv.x * 2.0 - 1.0, 1.0 - uv.y * 2.0, 0.0, 1.0), uv);
}

@fragment
fn fs_blit(vertex: VertexOut) -> @location(0) vec4<f32> {
    return textureSample(canvas, nearest, vertex.uv);
}
