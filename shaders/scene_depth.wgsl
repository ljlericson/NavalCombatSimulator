// The finished depth buffer, for passes drawn over the scene. They may have
// fewer or more pixels than it. Needs common.wgsl.

@group(2) @binding(0)
var scene_depth: texture_depth_2d;

const NOTHING = 1e30;

// Closer is larger, and 0 is the sky.
fn depth_at(ndc: vec2f) -> f32 {
    let size = vec2f(textureDimensions(scene_depth));
    let pixel = clamp(uv_of(ndc) * size, vec2f(0.0), size - 1.0);
    return textureLoad(scene_depth, vec2i(pixel), 0);
}

// Distance from the camera to the solid surface at this pixel, or NOTHING for sky.
fn scene_distance(in: ScreenVertex) -> f32 {
    let depth = depth_at(in.ndc);
    if depth <= 0.0 {
        return NOTHING;
    }
    return length(camera_to_pixel(in.ndc, depth));
}
