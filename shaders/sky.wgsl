// The background: air, sun, moon and stars, drawn wherever no model is. Clouds
// are laid over it later, so they can hide the sun.

// Radius in radians. About twice as large as the real ones, which look tiny on
// a screen.
const SUN_RADIUS = 0.0095;
const MOON_RADIUS = 0.0105;
const SUN_BRIGHTNESS = 26.0;
const MOONSHINE = vec3f(0.85, 0.92, 1.0) * 0.42;
// Stars across the sky, and how many of the places have one.
const STARS = 260.0;
const HAS_STAR = 0.03;

@vertex
fn vs_main(@builtin(vertex_index) index: u32) -> ScreenVertex {
    return screen_triangle(index);
}

fn random(cell: vec3f) -> vec3f {
    var p = fract(cell * vec3f(0.1031, 0.1030, 0.0973));
    p += dot(p, p.yxz + 33.33);
    return fract((p.xxy + p.yxx) * p.zyx);
}

fn stars(direction: vec3f, pixel: f32) -> vec3f {
    let place = direction * STARS;
    let cell = floor(place);
    let chance = random(cell);
    if chance.x > HAS_STAR {
        return vec3f(0.0);
    }
    let star = normalize(cell + 0.3 + 0.4 * random(cell + 71.0));
    // A pixel or so, however large the picture is.
    let away = length(direction - star) / max(pixel, 0.0005);
    let size = chance.y * chance.y;
    let twinkle = 0.75 + 0.25 * sin(frame.time * (3.0 + 5.0 * chance.z) + chance.y * 40.0);
    let tint = mix(vec3f(1.0, 0.82, 0.66), vec3f(0.72, 0.84, 1.0), chance.z);
    return tint * exp(-away * away * 2.2) * (0.015 + 0.35 * size * size * size) * twinkle;
}

@fragment
fn fs_main(in: ScreenVertex) -> @location(0) vec4f {
    let direction = view_direction(in.ndc);
    let pixel = length(fwidth(direction));
    var color = sky_color(direction);
    let above = smoothstep(-0.002, 0.004, direction.y);

    // For small angles, the distance between two directions is the angle.
    let angle = length(direction - frame.sun_direction);
    let disc = 1.0 - smoothstep(SUN_RADIUS - pixel, SUN_RADIUS + pixel, angle);
    let glow = 0.22 * exp(-angle * 16.0) + 0.05 * exp(-angle * 4.0);
    color += frame.light_color * (disc * SUN_BRIGHTNESS + glow) * above
        * step(0.5, dot(frame.light_direction, frame.sun_direction));

    if frame.night > 0.02 {
        let to_moon = length(direction - frame.moon_direction);
        let moon = 1.0 - smoothstep(MOON_RADIUS - pixel, MOON_RADIUS + pixel, to_moon);
        // Its dark plains.
        let spot = (direction - frame.moon_direction) / MOON_RADIUS;
        let plains = 0.72 + 0.28 * sin(spot.x * 3.1 + 1.0) * sin(spot.y * 4.3 + spot.z * 2.0);
        let halo = 0.05 * exp(-to_moon * 22.0) + 0.018 * exp(-to_moon * 5.0);
        color += MOONSHINE * (moon * plains + halo) * frame.night;
        // Low stars are lost in the haze.
        let seen = smoothstep(0.35, 1.0, frame.night) * smoothstep(0.01, 0.3, direction.y);
        color += stars(direction, pixel) * seen * (1.0 - moon) * (1.0 - frame.overcast);
    }
    let hidden = haze_before_sky(max(direction, vec3f(-1.0, 0.0, -1.0)));
    return vec4f(mix(color, horizon_color(direction), hidden), 1.0);
}
