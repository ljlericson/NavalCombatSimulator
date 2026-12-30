// The shape of the sea. Ships float on the same waves: src/waves.rs repeats
// this and has to be changed with it. Needs common.wgsl.

const TAU = 6.2831853;
const WAVE_COUNT = 16;
// How many of the longest can break.
const BREAKING = 7;
// This many waves are almost as long as the largest one, so that crests are short
// and cross each other. After that, each wave is shorter and lower than the one
// before by about this much.
const LARGE = 5;
const SHORTER = 1.34;
const LOWER = 0.745;
// Lengths of the largest wave after which the sea looks quite different.
const GROUP = 9.0;
const PATCH = 2.6;

struct Waves {
    height: f32,
    slope: vec2f,
    // Steepness of the waves too small to see at this distance.
    roughness: f32,
    // How sharply the water rises to a crest here. Usually from -2 to 2, and
    // more only on the crests that break.
    crest: f32,
}

// Four values from -1 to 1 for each place on a grid. It has no end and never
// repeats, unlike a texture.
fn chance(cell: vec2f) -> vec4f {
    let c = vec2u(vec2i(cell));
    var n = c.x * 0x9e3779b1u ^ c.y * 0x85ebca77u;
    n = (n ^ (n >> 15u)) * 0x2c1b3c6du;
    n = (n ^ (n >> 12u)) * 0x297a2d39u;
    n = n ^ (n >> 15u);
    return vec4f(vec4u(n, n >> 8u, n >> 16u, n >> 24u) & vec4u(255u)) / 127.5 - 1.0;
}

// The same, changing smoothly from one place to the next.
fn wander(p: vec2f) -> vec4f {
    let cell = floor(p);
    let f = p - cell;
    let t = f * f * (3.0 - 2.0 * f);
    let north = mix(chance(cell), chance(cell + vec2f(1.0, 0.0)), t.x);
    let south = mix(chance(cell + vec2f(0.0, 1.0)), chance(cell + vec2f(1.0, 1.0)), t.x);
    return mix(north, south, t.y);
}

// The direction in which wave `i` runs. The large ones follow the wind, small
// ones run all over the place.
fn wave_angle(i: f32) -> f32 {
    let odd = fract(i * 0.618034 + 0.35) * 2.0 - 1.0;
    // The first is a swell from a storm far away.
    let aside = select(0.0, 0.75, i < 0.5);
    return frame.wave_direction + odd * (0.75 + 0.06 * i) + aside;
}

// Many waves of different size and direction added up. They come in groups, and
// none keeps in step with itself for long, so the sea never repeats. Waves
// smaller than `footprint`, the size of a pixel on the water, are left out to
// avoid flicker.
fn waves(start: vec2f, footprint: f32) -> Waves {
    // Groups travel half as fast as the waves in them.
    let ahead = vec2f(cos(frame.wave_direction), sin(frame.wave_direction));
    let moved = start - ahead * frame.time * 0.5 * sqrt(9.81 * frame.wave_length / TAU);
    let groups = wander(moved / (frame.wave_length * GROUP));
    let patches = wander(moved / (frame.wave_length * PATCH) + 40.5);

    var p = start;
    var frequency = TAU / frame.wave_length;
    var amplitude = frame.wave_height * 0.3;
    var out = Waves(0.0, vec2f(0.0), 0.0, 0.0);
    var usual = 0.0;
    for (var i = 0; i < WAVE_COUNT; i++) {
        let n = f32(i);
        let angle = wave_angle(n);
        let direction = vec2f(cos(angle), sin(angle));
        // Uneven steps, or they would fall into step with each other.
        let uneven = 0.88 + 0.24 * fract(n * 0.754877 + 0.1);
        let k = frequency * uneven * select(1.0, 0.6, i == 0);
        // Longer waves travel faster, as on real deep water.
        let speed = sqrt(9.81 * k);
        let phase = dot(direction, p) * k - frame.time * speed + n * 1.7
            + groups[(i + 1) & 3] * 2.0 + patches[i & 3] * 2.6;
        // Sharper crests and flatter troughs than a plain sine.
        let wave = exp(sin(phase) - 1.0);
        let size = amplitude * (1.0 + 0.55 * groups[i & 3] + 0.45 * patches[(i + 2) & 3]);
        let steepness = wave * cos(phase) * k * size;

        // The largest ones vanish together, or the last one would leave stripes.
        let finest = max(k * footprint / TAU, footprint / frame.wave_length * 1.4);
        let visible = 1.0 - smoothstep(0.06, 0.27, finest);
        out.height += (wave - 0.466) * size * visible;
        out.slope += direction * steepness * visible;
        let hidden = size * k * (1.0 - visible);
        out.roughness += hidden * hidden * 0.12;
        if i < BREAKING {
            out.crest += (wave - 0.466) * size * k * visible;
            usual += amplitude * amplitude * k * k * 0.09;
        }

        // Let big waves push the small ones around.
        p -= direction * wave * cos(phase) * 0.25 / k;
        frequency *= select(SHORTER, 1.13, i < LARGE);
        amplitude *= select(LOWER, 0.93, i < LARGE);
    }
    out.crest /= sqrt(usual);
    return out;
}
