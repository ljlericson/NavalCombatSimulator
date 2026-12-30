// Shared by every drawing shader. `shader_source!` in shader.rs joins this file
// and any others a shader needs into one.
//
// Everything is drawn in linear light without an upper limit. finish.wgsl turns
// that into what the screen can show, brighter by `exposure`.

// Must match `FrameUniform` in shader.rs.
struct Frame {
    // World space relative to the camera's position to clip space, and back. Use
    // `to_clip` for places in the world.
    offset_to_clip: mat4x4f,
    clip_to_offset: mat4x4f,
    camera_position: vec3f,
    // Seconds since the scene started.
    time: f32,
    // Towards the sun or the moon, whichever gives more light. Length 1.
    light_direction: vec3f,
    cloud_coverage: f32,
    light_color: vec3f,
    // How much the finished picture is brightened.
    exposure: f32,
    // Level, and at a right angle to the light.
    light_right: vec3f,
    // 0 during the day, 1 once it is as dark as it gets.
    night: f32,
    sun_direction: vec3f,
    // 0 is dry, 1 is a downpour.
    rain: f32,
    moon_direction: vec3f,
    // 1 if there is nothing but cloud above.
    overcast: f32,
    // The light up where the clouds are.
    cloud_light: vec3f,
    // Fire, lamps and lightning are this bright compared to a day.
    glow: f32,
    // Lightning: x and z, something random, and how bright.
    bolt: vec4f,
    // World heights of the cloud layer.
    cloud_bottom: f32,
    cloud_top: f32,
    // The square of the world (x and z) covered by the cloud shadow map.
    shadow_center: vec2f,
    shadow_size: f32,
    // Size of the largest waves, and where they run to as an angle from x to z.
    wave_length: f32,
    wave_height: f32,
    wave_direction: f32,
    // Metres per second at ten metres above the sea, and how far it has carried
    // things so far: at the surface and up at the clouds.
    wind: vec2f,
    surface_drift: vec2f,
    cloud_drift: vec2f,
    // Share of the sea that is covered by white caps.
    white_caps: f32,
    // Distance at which things have mostly faded into the horizon.
    haze_distance: f32,
    // The middle of the smoke shadow map.
    smoke_center: vec3f,
    // Half of its side.
    smoke_reach: f32,
    // Of the window, in pixels.
    screen_size: vec2f,
    // Graphics settings.
    tree_distance: f32,
    cloud_steps: f32,
    smoke_steps: f32,
    fine_waves: f32,
    // How many samples soften the edge of a shadow. 0 without shadows.
    shadow_samples: f32,
    sun_rays: f32,
}

// Something that shines on what is around it.
struct Lamp {
    position: vec3f,
    // Metres that its light reaches.
    reach: f32,
    // Brightness at one metre.
    color: vec3f,
    unused: f32,
}

// One layer of the ship shadow map: a ball that casts shadows.
struct ShadowBall {
    center: vec3f,
    radius: f32,
}

const MOST_LAMPS = 32;
const MOST_SHADOWS = 8;

// Must match `NearbyUniform` in shader.rs.
struct Nearby {
    lamp_count: u32,
    shadow_count: u32,
    unused_a: u32,
    unused_b: u32,
    lamps: array<Lamp, MOST_LAMPS>,
    shadows: array<ShadowBall, MOST_SHADOWS>,
}

@group(0) @binding(0)
var<uniform> frame: Frame;
@group(0) @binding(1)
var<uniform> nearby: Nearby;
// The whole sky by direction, and the light that it throws on a surface by the
// direction in which that faces. See sky_map.wgsl.
@group(0) @binding(2)
var sky_map: texture_2d<f32>;
@group(0) @binding(3)
var sky_light_map: texture_2d<f32>;
@group(0) @binding(4)
var sky_sampler: sampler;

const PI = 3.14159265;
// Metres.
const HAZE_TOP = 380.0;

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

// Texture rows run downwards, clip space runs upwards.
fn uv_of(ndc: vec2f) -> vec2f {
    return ndc * vec2f(0.5, -0.5) + 0.5;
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

// Where a direction is on `sky_map`: all the way around, and from straight down
// to straight up with more room near the horizon, where the colours change most.
fn sky_uv(direction: vec3f) -> vec2f {
    let around = atan2(direction.z, direction.x) / (2.0 * PI);
    let up = asin(clamp(direction.y, -1.0, 1.0)) / (0.5 * PI);
    return vec2f(around, 0.5 - 0.5 * sign(up) * sqrt(abs(up)));
}

fn sky_direction(uv: vec2f) -> vec3f {
    let around = uv.x * 2.0 * PI;
    let v = (0.5 - uv.y) * 2.0;
    let up = sign(v) * v * v * 0.5 * PI;
    return vec3f(cos(around) * cos(up), sin(up), sin(around) * cos(up));
}

// Without the sun itself, and without clouds.
fn sky_color(direction: vec3f) -> vec3f {
    return textureSampleLevel(sky_map, sky_sampler, sky_uv(direction), 0.0).rgb;
}

// What far away things fade into.
fn horizon_color(direction: vec3f) -> vec3f {
    return sky_color(normalize(vec3f(direction.x, max(direction.y, 0.0) + 0.03, direction.z)));
}

// Light from everywhere but the sun or moon on a surface that faces this way.
fn sky_light(normal: vec3f) -> vec3f {
    return textureSampleLevel(sky_light_map, sky_sampler, sky_uv(normal), 0.0).rgb;
}

// How much of what lies this far away has faded into the horizon.
fn haze_amount(distance: f32) -> f32 {
    return 1.0 - exp(-pow(distance / frame.haze_distance, 1.5));
}

// The same for the sky, which is behind all of the haze. That lies on the sea.
fn haze_before_sky(direction: vec3f) -> f32 {
    let above = max(HAZE_TOP - frame.camera_position.y, 0.0);
    return haze_amount(min(above / max(direction.y, 1e-3), 1e5));
}

fn add_haze(color: vec3f, position: vec3f) -> vec3f {
    let way = position - frame.camera_position;
    let distance = length(way);
    return mix(color, horizon_color(way / max(distance, 0.01)), haze_amount(distance));
}
