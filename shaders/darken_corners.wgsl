// Smooths what corners.wgsl found, and multiplies the picture with it.

@group(1) @binding(0)
var openness: texture_2d<f32>;

@vertex
fn vs_main(@builtin(vertex_index) index: u32) -> ScreenVertex {
    return screen_triangle(index);
}

@fragment
fn fs_main(in: ScreenVertex) -> @location(0) vec4f {
    let depth = depth_at(in.ndc);
    if depth <= 0.0 {
        discard;
    }
    let size = vec2i(textureDimensions(openness));
    let pixel = vec2i(uv_of(in.ndc) * vec2f(size));
    let texel = 2.0 / vec2f(size) * vec2f(1.0, -1.0);
    let here = log2(depth);
    var total = 0.0;
    var weights = 0.0;
    for (var y = -2; y <= 1; y++) {
        for (var x = -2; x <= 1; x++) {
            let step = vec2i(x, y);
            let gap = log2(max(depth_at(in.ndc + vec2f(step) * texel), 1e-7)) - here;
            let weight = 1.0 / (0.002 + gap * gap);
            total += textureLoad(openness, clamp(pixel + step, vec2i(0), size - 1), 0).r * weight;
            weights += weight;
        }
    }
    return vec4f(vec3f(total / weights), 1.0);
}
