// Sun rays: light that the air scatters towards the camera, wherever no cloud
// is in the way of the sun.

const STEPS = 22;
// Metres beyond which nothing is added, and how much light 1 metre of air
// scatters.
const REACH = 16000.0;
const SCATTER = 2.6e-5;
// Metres in which the dust gets thinner by a factor of e.
const FADE = 1500.0;

@vertex
fn vs_main(@builtin(vertex_index) index: u32) -> ScreenVertex {
    return screen_triangle(index);
}

fn jitter(pixel: vec2f) -> f32 {
    return fract(52.9829189 * fract(dot(pixel, vec2f(0.06711056, 0.00583715))));
}

@fragment
fn fs_main(in: ScreenVertex) -> @location(0) vec4f {
    let direction = view_direction(in.ndc);
    let camera = frame.camera_position;
    if camera.y < 0.0 {
        return vec4f(0.0);
    }
    var end = min(scene_distance(in), REACH);
    if direction.y < 0.0 {
        end = min(end, -camera.y / direction.y);
    } else if camera.y < frame.cloud_top {
        end = min(end, (frame.cloud_top - camera.y) / max(direction.y, 1e-4));
    }
    let cosine = dot(direction, frame.light_direction);
    let g = 0.72;
    let towards = (1.0 - g * g) / pow(1.0 + g * g - 2.0 * g * cosine, 1.5);
    let start = jitter(in.position.xy);
    var light = 0.0;
    var previous = 0.0;
    for (var i = 0; i < STEPS; i++) {
        // Even steps at first, longer ones further away.
        let x = (f32(i) + start) / f32(STEPS);
        let t = end * x * mix(1.0, x, 0.6);
        let position = camera + direction * t;
        let open = through_clouds(position) * exp(-smoke_towards_light(position));
        light += open * exp(-max(position.y, 0.0) / FADE - t / frame.haze_distance) * (t - previous);
        previous = t;
    }
    // Wet air scatters more.
    let amount = light * SCATTER * towards * (1.0 + frame.rain * 2.0) * (25000.0 / frame.haze_distance);
    return vec4f(frame.light_color * amount * frame.sun_rays, 0.0);
}
