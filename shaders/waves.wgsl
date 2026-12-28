// The shape of the sea. Ships float on the same waves: src/waves.rs repeats
// this and has to be changed with it. Needs common.wgsl.

const TAU = 6.2831853;
const WAVE_COUNT = 14;

struct Waves {
    height: f32,
    slope: vec2f,
    // Steepness of the waves too small to see at this distance.
    roughness: f32,
}

// Many waves of different size and direction added up. Waves smaller than
// `footprint`, the size of a pixel on the water, are left out to avoid flicker.
fn waves(start: vec2f, footprint: f32) -> Waves {
    var p = start;
    var angle = 0.6;
    var frequency = TAU / frame.wave_length;
    var amplitude = frame.wave_height * 0.45;
    var out = Waves(0.0, vec2f(0.0), 0.0);
    for (var i = 0; i < WAVE_COUNT; i++) {
        let direction = vec2f(cos(angle), sin(angle));
        // Longer waves travel faster, as on real deep water.
        let speed = sqrt(9.81 * frequency);
        let phase = dot(direction, p) * frequency + frame.time * speed + f32(i) * 1.7;
        // Sharper crests and flatter troughs than a plain sine.
        let wave = exp(sin(phase) - 1.0);
        let steepness = wave * cos(phase) * frequency * amplitude;

        let visible = 1.0 - smoothstep(0.08, 0.35, footprint * frequency / TAU);
        out.height += (wave - 0.466) * amplitude * visible;
        out.slope += direction * steepness * visible;
        let hidden = amplitude * frequency * (1.0 - visible);
        out.roughness += hidden * hidden * 0.12;

        // Let big waves push the small ones around, so the pattern never looks regular.
        p -= direction * wave * cos(phase) * 0.25 / frequency;
        angle += 2.4;
        frequency *= 1.32;
        amplitude *= 0.76;
    }
    return out;
}
