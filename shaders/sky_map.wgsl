// Works out the colours of the sky, by adding up the light that the air scatters
// towards the camera along each direction. Low sun has to pass through so much
// air that only red is left; after sunset the air high above is still lit.

const GROUND = 6.36e6;
const AIR_TOP = 6.44e6;
// How much light air scatters in each metre at sea level, its small particles
// (blue most of all) and its large ones, and how much ozone swallows.
const AIR = vec3f(5.8e-6, 13.5e-6, 33.1e-6);
const DUST = 4.5e-6;
const OZONE = vec3f(0.65e-6, 1.88e-6, 0.085e-6);
// Metres in which air and dust get thinner by a factor of e.
const AIR_FADE = 8000.0;
const DUST_FADE = 1200.0;
const STEPS = 28;
const LIGHT_STEPS = 8;
// To match the brightness that everything else is painted for.
const BRIGHTNESS = 7.5;
const MOON = vec3f(0.62, 0.78, 1.0) * 0.011;
// Stars and glowing air: it is never entirely dark.
const NIGHT_SKY = vec3f(0.0016, 0.0025, 0.0050);

@vertex
fn vs_main(@builtin(vertex_index) index: u32) -> ScreenVertex {
    return screen_triangle(index);
}

fn leave_air(from_center: vec3f, direction: vec3f) -> f32 {
    let b = dot(from_center, direction);
    return -b + sqrt(max(b * b - dot(from_center, from_center) + AIR_TOP * AIR_TOP, 0.0));
}

// Air, dust and ozone at this height.
fn thickness_at(height: f32) -> vec3f {
    let ozone = max(1.0 - abs(height - 25000.0) / 15000.0, 0.0);
    return vec3f(exp(-height / AIR_FADE), exp(-height / DUST_FADE), ozone);
}

fn lost(passed: vec3f) -> vec3f {
    return AIR * passed.x + DUST * 1.1 * passed.y + OZONE * passed.z;
}

// How much sunlight reaches a point in the air.
fn sunlight_at(point: vec3f, sun: vec3f) -> vec3f {
    // The ground is in the way. Softly, because the sun is not a point.
    let closest = dot(point, sun);
    var shade = 1.0;
    if closest < 0.0 {
        let above = sqrt(max(dot(point, point) - closest * closest, 0.0)) - GROUND;
        shade = smoothstep(-9000.0, 7000.0, above);
        if shade <= 0.0 {
            return vec3f(0.0);
        }
    }
    let reach = leave_air(point, sun);
    var passed = vec3f(0.0);
    var previous = 0.0;
    for (var i = 1; i <= LIGHT_STEPS; i++) {
        let x = f32(i) / f32(LIGHT_STEPS);
        let end = reach * x * x;
        let place = point + sun * (previous + end) * 0.5;
        passed += thickness_at(max(length(place) - GROUND, 0.0)) * (end - previous);
        previous = end;
    }
    return exp(-lost(passed)) * shade;
}

fn scattered(direction: vec3f, sun: vec3f) -> vec3f {
    let eye = vec3f(0.0, GROUND + 60.0, 0.0);
    let reach = leave_air(eye, direction);
    let cosine = dot(direction, sun);
    let air_phase = 0.0597 * (1.0 + cosine * cosine);
    let g = 0.76;
    let dust_phase = 0.1194 * (1.0 - g * g) * (1.0 + cosine * cosine)
        / ((2.0 + g * g) * pow(1.0 + g * g - 2.0 * g * cosine, 1.5));
    var light = vec3f(0.0);
    var passed = vec3f(0.0);
    var previous = 0.0;
    for (var i = 1; i <= STEPS; i++) {
        // Short steps first, where the air is thick.
        let x = f32(i) / f32(STEPS);
        let end = reach * x * x;
        let step = end - previous;
        let point = eye + direction * (previous + step * 0.5);
        previous = end;
        let here = thickness_at(max(length(point) - GROUND, 0.0));
        passed += here * step * 0.5;
        let left = exp(-lost(passed));
        passed += here * step * 0.5;
        let sunlight = sunlight_at(point, sun);
        let single = AIR * here.x * air_phase + DUST * here.y * dust_phase;
        // Light that is scattered more than once comes from everywhere, and loses
        // less of its blue on the way.
        let again = (AIR * here.x + DUST * here.y) * 0.05;
        light += left * step * (single * sunlight + again * pow(sunlight, vec3f(0.6, 0.5, 0.3)));
    }
    return light;
}

@fragment
fn fs_main(in: ScreenVertex) -> @location(0) vec4f {
    let direction = sky_direction(uv_of(in.ndc));
    // Never quite level, or the air would go on for ever.
    let upwards = normalize(vec3f(direction.x, abs(direction.y) + 0.012, direction.z));
    var light = scattered(upwards, frame.sun_direction) * BRIGHTNESS;
    light += scattered(upwards, frame.moon_direction) * MOON * BRIGHTNESS * smoothstep(0.1, 0.9, frame.night);
    light += NIGHT_SKY * (0.7 + 0.5 * (1.0 - upwards.y));

    // Under a closed layer of clouds, everything is grey and darker.
    let grey = dot(light, vec3f(0.25, 0.55, 0.2));
    let dull = vec3f(0.92, 0.98, 1.07) * grey;
    let shade = mix(0.72, 0.62, upwards.y) * (1.0 - 0.42 * frame.rain);
    light = mix(light, dull * shade, frame.overcast * 0.9);

    // Below the horizon is the sea, which swallows most of it.
    let down = smoothstep(0.0, 0.35, -direction.y);
    return vec4f(light * mix(vec3f(1.0), vec3f(0.16, 0.22, 0.24), down), 1.0);
}
