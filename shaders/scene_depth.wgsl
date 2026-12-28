// The finished depth buffer, for passes drawn over the scene. Needs common.wgsl.

@group(2) @binding(0)
var scene_depth: texture_depth_2d;

const NOTHING = 1e30;

// Distance from the camera to the solid surface at this pixel, or NOTHING for sky.
fn scene_distance(in: ScreenVertex) -> f32 {
    let depth = textureLoad(scene_depth, vec2i(in.position.xy), 0);
    if depth <= 0.0 {
        return NOTHING;
    }
    return length(camera_to_pixel(in.ndc, depth));
}
