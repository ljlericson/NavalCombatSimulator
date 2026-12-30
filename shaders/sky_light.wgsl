// Adds up the light of the whole sky for each direction in which a surface may
// face. Every surface uses this instead of asking the sky itself.

const SAMPLES = 128;
// How much sunlight a sky half full of clouds throws down.
const CLOUDS = 0.085;
// A closed sky is as bright as its clouds, not as what the sky map has there.
const OVERCAST = 0.9;
const BOLT_LIGHT = vec3f(0.75, 0.82, 1.0) * 0.32;

@vertex
fn vs_main(@builtin(vertex_index) index: u32) -> ScreenVertex {
    return screen_triangle(index);
}

@fragment
fn fs_main(in: ScreenVertex) -> @location(0) vec4f {
    let normal = sky_direction(uv_of(in.ndc));
    var light = vec3f(0.0);
    var weight = 0.0;
    for (var i = 0; i < SAMPLES; i++) {
        // Spread evenly over a sphere.
        let y = 1.0 - (f32(i) + 0.5) / f32(SAMPLES) * 2.0;
        let around = f32(i) * 2.3999632;
        let level = sqrt(1.0 - y * y);
        let direction = vec3f(cos(around) * level, y, sin(around) * level);
        let facing = max(dot(direction, normal), 0.0);
        light += sky_color(direction) * facing;
        weight += facing;
    }
    let flash = BOLT_LIGHT * frame.bolt.w * frame.glow * (0.6 + 0.4 * normal.y);
    // Sunlit clouds are brighter and whiter than the sky between them.
    let some = 4.0 * frame.cloud_coverage * (1.0 - frame.cloud_coverage) * (1.0 - frame.overcast);
    let clouds = frame.cloud_light * CLOUDS * some * (0.6 + 0.4 * normal.y);
    let sky = light / weight * (1.0 + OVERCAST * frame.overcast);
    return vec4f(sky + clouds + flash, 1.0);
}
