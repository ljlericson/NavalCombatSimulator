// Draws the map of how much sunlight passes through the clouds. Each pixel is a
// point on the underside of the layer, looking towards the sun.

const STEPS = 12;
// Real clouds scatter light onwards, so shadows are softer than plain absorption.
const SHADOW_EXTINCTION = EXTINCTION * 0.3;

@vertex
fn vs_main(@builtin(vertex_index) index: u32) -> ScreenVertex {
    return screen_triangle(index);
}

@fragment
fn fs_main(in: ScreenVertex) -> @location(0) vec4f {
    // Texture rows run downwards, clip space runs upwards.
    let ground = frame.shadow_center + in.ndc * vec2f(0.5, -0.5) * frame.shadow_size;
    let start = vec3f(ground.x, frame.cloud_bottom, ground.y);
    let path = frame.light_direction / max(frame.light_direction.y, 0.05) * thickness();

    var total = 0.0;
    for (var i = 0; i < STEPS; i++) {
        total += density(start + path * (f32(i) + 0.5) / f32(STEPS), false);
    }
    let optical_depth = total / f32(STEPS) * length(path) / thickness() * SHADOW_EXTINCTION;
    return vec4f(exp(-optical_depth), 0.0, 0.0, 1.0);
}
