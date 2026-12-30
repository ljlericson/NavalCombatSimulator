// Volumetric clouds: march a ray through the cloud layer, adding up the light
// scattered towards the camera. The result is blended over the finished scene.

// Quality against speed. The steps along the view ray are a graphics setting.
const LIGHT_STEPS = 5;

// Lengths are in multiples of the layer's thickness, so any scene scale works.
const MAX_MARCH = 10.0;
const FADE_START = 8.0;
const FADE_END = 32.0;
const LIGHT_MARCH = 0.6;

const SUN_LIGHT = 14.0;
const AMBIENT_TOP = 1.75;
const AMBIENT_BOTTOM = 0.75;
// Metres that lightning lights up inside a cloud.
const BOLT_REACH = 4200.0;
const BOLT_COLOR = vec3f(0.72, 0.8, 1.0) * 5.0;

// How much cloud lies between here and the sun.
fn sun_optical_depth(position: vec3f) -> f32 {
    var total = 0.0;
    var previous = 0.0;
    for (var i = 1; i <= LIGHT_STEPS; i++) {
        // Short steps first: nearby cloud matters most.
        let x = f32(i) / f32(LIGHT_STEPS);
        let distance = LIGHT_MARCH * x * x;
        let middle = (previous + distance) * 0.5 * thickness();
        total += density(position + frame.light_direction * middle, false) * (distance - previous);
        previous = distance;
    }
    return total * EXTINCTION;
}

// Henyey-Greenstein: how much light continues at this angle.
fn phase(cos_angle: f32, g: f32) -> f32 {
    let g2 = g * g;
    return (1.0 - g2) / (12.566 * pow(1.0 + g2 - 2.0 * g * cos_angle, 1.5));
}

// Light bounces many times inside a cloud. Approximate that with a few octaves
// that each carry less light, but further and more evenly.
fn sunlight(optical_depth: f32, cos_angle: f32) -> f32 {
    var total = 0.0;
    var scale = 1.0;
    for (var i = 0; i < 3; i++) {
        let scatter = mix(phase(cos_angle, -0.2 * scale), phase(cos_angle, 0.6 * scale), 0.6);
        total += scale * scatter * exp(-optical_depth * scale);
        scale *= 0.45;
    }
    return total;
}

// Where the ray enters and leaves the layer. Empty if y <= x.
fn layer_range(direction: vec3f) -> vec2f {
    let y = frame.camera_position.y;
    if abs(direction.y) < 1e-4 {
        let inside = y > frame.cloud_bottom && y < frame.cloud_top;
        return vec2f(0.0, select(0.0, MAX_MARCH * thickness(), inside));
    }
    let a = (frame.cloud_bottom - y) / direction.y;
    let b = (frame.cloud_top - y) / direction.y;
    let start = max(min(a, b), 0.0);
    return vec2f(start, min(max(a, b), start + MAX_MARCH * thickness()));
}

// A different value for each pixel, to turn banding between steps into fine grain.
fn jitter(pixel: vec2f) -> f32 {
    return fract(52.9829189 * fract(dot(pixel, vec2f(0.06711056, 0.00583715))));
}

@vertex
fn vs_main(@builtin(vertex_index) index: u32) -> ScreenVertex {
    return screen_triangle(index);
}

@fragment
fn fs_main(in: ScreenVertex) -> @location(0) vec4f {
    let direction = view_direction(in.ndc);
    var range = layer_range(direction);

    // Stop at solid things and at the sea, whichever comes first.
    range.y = min(range.y, scene_distance(in));
    let to_water = (-frame.camera_position.y) / direction.y;
    if to_water > 0.0 {
        range.y = min(range.y, to_water);
    }
    if range.y <= range.x || range.x > FADE_END * thickness() {
        discard;
    }

    let cos_angle = dot(direction, frame.light_direction);
    let offset = jitter(in.position.xy);
    // Inside the layer, take shorter steps close to the camera.
    let evenness = saturate(range.x / thickness());

    // Rain clouds are so thick that little light reaches their underside.
    let above = sky_light(vec3f(0.0, 1.0, 0.0)) * AMBIENT_TOP / (1.0 + 0.7 * frame.overcast);
    let below = sky_light(vec3f(0.0, -0.2, 0.0)) * AMBIENT_BOTTOM + above * 0.22 * (1.0 - 0.6 * frame.rain);

    var light = vec3f(0.0);
    var transmittance = 1.0;
    // Average distance of the visible cloud, for fading into the sky.
    var distance_sum = 0.0;
    var weight_sum = 0.0;

    for (var i = 0; i < i32(frame.cloud_steps); i++) {
        let x = (f32(i) + offset) / frame.cloud_steps;
        let t = range.x + (range.y - range.x) * mix(x * x, x, evenness);
        let step = (range.y - range.x) / frame.cloud_steps * mix(2.0 * x, 1.0, evenness);

        let position = frame.camera_position + direction * t;
        let cloud = density(position, true);
        if cloud <= 0.001 {
            continue;
        }

        let sun = frame.cloud_light * SUN_LIGHT * sunlight(sun_optical_depth(position), cos_angle);
        var ambient = mix(below, above, layer_height(position));
        if frame.bolt.w > 0.0 {
            let near = length(position.xz - frame.bolt.xy) / BOLT_REACH;
            ambient += BOLT_COLOR * exp(-near * near) * frame.bolt.w * frame.glow * (0.3 + cloud);
        }
        let step_transmittance = exp(-cloud * EXTINCTION * step / thickness());
        let visible = transmittance * (1.0 - step_transmittance);

        light += (sun + ambient) * visible;
        distance_sum += t * visible;
        weight_sum += visible;
        transmittance *= step_transmittance;
        if transmittance < 0.01 {
            transmittance = 0.0;
            break;
        }
    }
    if weight_sum <= 0.0 {
        discard;
    }

    // Compress bright values smoothly, or the edges would blind the player.
    let limit = 1.7 / max(frame.exposure, 1.0);
    var color = limit * (1.0 - exp(-light / weight_sum / limit));
    let away = distance_sum / weight_sum;
    let distance = away / thickness();
    let alpha = (1.0 - transmittance) * (1.0 - smoothstep(FADE_START, FADE_END, distance));
    // Rain and mist hide them like everything else.
    let hidden = select(haze_amount(away * 0.55), haze_before_sky(direction), direction.y > 0.0);
    color = mix(color, horizon_color(direction), hidden);
    return vec4f(color * alpha, alpha); // premultiplied
}
