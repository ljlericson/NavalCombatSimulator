// Shared by every drawing shader. `shader_source!` in shader.rs joins this file
// and any others a shader needs into one.

// Must match `FrameUniform` in shader.rs.
struct Frame {
    // World space relative to the camera's position to clip space, and back. Use
    // `to_clip` for places in the world.
    offset_to_clip: mat4x4f,
    clip_to_offset: mat4x4f,
    camera_position: vec3f,
    // Seconds since the scene started.
    time: f32,
    // Points towards the sun, length 1.
    sun_direction: vec3f,
    cloud_coverage: f32,
    // World heights of the cloud layer.
    cloud_bottom: f32,
    cloud_top: f32,
    // The square of the world (x and z) covered by the cloud shadow map.
    shadow_center: vec2f,
    shadow_size: f32,
    // Size of the largest waves.
    wave_length: f32,
    wave_height: f32,
    // Distance at which things have mostly faded into the horizon.
    haze_distance: f32,
    // Graphics settings.
    tree_distance: f32,
    cloud_steps: f32,
    // In pixels.
    screen_size: vec2f,
}

@group(0) @binding(0)
var<uniform> frame: Frame;

// Taking away the camera's position first keeps this precise far away from the
// origin. Otherwise things would jump about there.
fn to_clip(world: vec3f) -> vec4f {
    return frame.offset_to_clip * vec4f(world - frame.camera_position, 1.0);
}

struct ScreenVertex {
    @builtin(position) position: vec4f,
    @location(0) ndc: vec2f,
}

// One triangle that covers the whole screen, infinitely far away. Depth is 1
// right in front of the camera and 0 at infinity.
fn screen_triangle(index: u32) -> ScreenVertex {
    let ndc = vec2f(f32(index & 1u) * 4.0 - 1.0, f32(index >> 1u) * 4.0 - 1.0);
    return ScreenVertex(vec4f(ndc, 0.0, 1.0), ndc);
}

// The direction in which this pixel looks.
fn view_direction(ndc: vec2f) -> vec3f {
    return normalize(camera_to_pixel(ndc, 1.0));
}

// From the camera to whatever is at this pixel and depth, in metres. The depth
// must not be 0.
fn camera_to_pixel(ndc: vec2f, depth: f32) -> vec3f {
    let offset = frame.clip_to_offset * vec4f(ndc, depth, 1.0);
    return offset.xyz / offset.w;
}

const SUN_COLOR = vec3f(1.0, 0.93, 0.80);
// Light from the upper and lower half of the surroundings.
const FILL_ABOVE = vec3f(0.38, 0.45, 0.56);
const FILL_BELOW = vec3f(0.11, 0.16, 0.19);

const SKY_ZENITH = vec3f(0.06, 0.17, 0.45);
const SKY_HORIZON = vec3f(0.50, 0.66, 0.82);
const SKY_BELOW = vec3f(0.07, 0.12, 0.18);

fn sky_color(direction: vec3f) -> vec3f {
    let up = smoothstep(0.0, 1.0, pow(max(direction.y, 0.0), 0.6));
    let down = smoothstep(0.0, 0.35, -direction.y);
    return mix(mix(SKY_HORIZON, SKY_ZENITH, up), SKY_BELOW, down);
}

// How much of what lies this far away has faded into the horizon.
fn haze_amount(distance: f32) -> f32 {
    return 1.0 - exp(-pow(distance / frame.haze_distance, 1.5));
}

fn add_haze(color: vec3f, position: vec3f) -> vec3f {
    let distance = distance(position, frame.camera_position);
    return mix(color, SKY_HORIZON, haze_amount(distance));
}
