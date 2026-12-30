// Lays clouds and smoke over the picture. They are often drawn with fewer
// pixels, so next to edges only those are used that belong to the same thing.

@group(1) @binding(0)
var layer: texture_2d<f32>;

@vertex
fn vs_main(@builtin(vertex_index) index: u32) -> ScreenVertex {
    return screen_triangle(index);
}

@fragment
fn fs_main(in: ScreenVertex) -> @location(0) vec4f {
    let size = vec2f(textureDimensions(layer));
    let uv = uv_of(in.ndc);
    let at = uv * size;
    let middle = floor(at);
    // Close to the camera, depth differs more than far away. Its logarithm doesn't.
    let here = log2(max(depth_at(in.ndc), 1e-7));
    var total = vec4f(0.0);
    var weights = 0.0;
    // Wide enough to hide the grain that steps along a ray leave.
    for (var i = 0; i < 9; i++) {
        let step = vec2f(f32(i % 3 - 1), f32(i / 3 - 1));
        let pixel = clamp(middle + step, vec2f(0.0), size - 1.0);
        let there = (pixel + 0.5) / size;
        let ndc = vec2f(there.x * 2.0 - 1.0, 1.0 - there.y * 2.0);
        let gap = abs(log2(max(depth_at(ndc), 1e-7)) - here);
        let away = middle + step + 0.5 - at;
        let near = max(1.0 - abs(away) / 1.5, vec2f(0.0));
        let weight = (near.x * near.y + 1e-3) / (gap * gap * 60.0 + 1e-3);
        total += textureLoad(layer, vec2i(pixel), 0) * weight;
        weights += weight;
    }
    return total / weights;
}
