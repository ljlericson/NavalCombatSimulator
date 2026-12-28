// The waves and foam that ships leave behind, on a ribbon along the way they
// went. Drawn into the sea map: needs sea_map_target.wgsl.

// Must match `COLUMNS` in sea_map.rs.
const COLUMNS = 12u;
// Must match `LIFE` in wake.rs.
const LIFE = 110.0;
const WIDEST = 420.0;
// Lord Kelvin found that the waves behind any ship on deep water stay within
// 19.5 degrees to each side, whatever its speed. This is the tangent of that.
const CUSP = 0.35355;

// Two points of the trail, see `Point` in wake.rs.
struct Segment {
    // Position and side.
    @location(0) a_place: vec4f,
    // Metres behind the bow, age, speed, half the beam.
    @location(1) a_trail: vec4f,
    @location(2) b_place: vec4f,
    @location(3) b_trail: vec4f,
}

struct VertexOutput {
    @builtin(position) clip_position: vec4f,
    // Metres from the middle of the trail, and to its edge.
    @location(0) across: vec2f,
    @location(1) trail: vec4f,
}

@vertex
fn vs_main(@builtin(vertex_index) index: u32, segment: Segment) -> VertexOutput {
    let corner = corner_of(index % 6u) * 0.5 + 0.5;
    let column = (f32(index / 6u) + corner.x) / f32(COLUMNS) * 2.0 - 1.0;
    let place = mix(segment.a_place, segment.b_place, corner.y);
    let trail = mix(segment.a_trail, segment.b_trail, corner.y);

    var out: VertexOutput;
    let half_width = trail.w * 1.6 + min(trail.x * 0.43, WIDEST) + 6.0 + layer.texel;
    out.across = vec2f(column * half_width, half_width);
    out.trail = trail;
    out.clip_position = on_layer(place.xy + place.zw * out.across.x);
    return out;
}

// One of the two sets of waves that a moving point leaves behind. `turn` is the
// tangent of the angle between the way the waves run and the way of the ship.
fn wave_set(behind: f32, aside: f32, turn: f32, number: f32, smoothing: f32) -> f32 {
    let steep = 1.0 + turn * turn;
    let phase = number * sqrt(steep) * (behind + aside * turn);
    // A wide hull doesn't make short waves, and the map can't show them.
    let k = number * steep;
    let made = exp(-pow(k * smoothing, 2.0));
    let shown = 1.0 - smoothstep(0.7, 1.6, k * layer.texel);
    return sin(phase) * made * shown;
}

@fragment
fn fs_main(in: VertexOutput) -> @location(0) vec4f {
    let behind = max(in.trail.x, 0.1);
    let age = in.trail.y;
    let speed = in.trail.z;
    let half_beam = in.trail.w;
    let aside = abs(in.across.x);
    let fade = 1.0 - smoothstep(LIFE * 0.5, LIFE, age);
    let edge = 1.0 - smoothstep(0.8, 1.0, aside / in.across.y);

    let number = 9.81 / max(speed * speed, 0.3);
    let ratio = max(aside / behind, 1e-3);
    let root = sqrt(max(1.0 - 8.0 * ratio * ratio, 0.0));
    let across_waves = wave_set(behind, aside, (1.0 - root) / (4.0 * ratio), number, half_beam * 0.5);
    let bow_waves = wave_set(behind, aside, (1.0 + root) / (4.0 * ratio), number, half_beam * 0.16);
    // Highest at the edge of the wedge, where both sets meet, and gone outside.
    let over = max(ratio - CUSP, 0.0) / 0.035;
    let wedge = exp(-over * over) * (0.55 + 0.75 * smoothstep(0.55, 1.0, ratio / CUSP));
    let bow = bow_wave(speed, half_beam);
    let apart = 1.0 / sqrt(1.0 + number * behind * 0.35);
    let height = bow * (across_waves * 0.45 + bow_waves * 0.75) * wedge * apart
        * exp(-age / 50.0) * edge * smoothstep(0.0, half_beam * 3.0, behind);

    // Water churned up by the propellers and the hull. It stays smooth long after
    // the foam is gone.
    let strength = saturate(speed / 13.0);
    let churned = half_beam * (0.85 + 0.014 * age) + 1.0;
    let soft = max(churned * 0.4, layer.texel);
    let inside = 1.0 - smoothstep(churned - soft, churned + layer.texel, aside);
    let trail = inside * (0.16 + 0.8 * exp(-age / 13.0)) * fade * strength;
    // Breaking crests along both arms.
    let crest = half_beam * smoothstep(0.0, half_beam * 5.0, behind) + behind * CUSP * 0.82;
    let thickness = half_beam * 0.3 + behind * 0.03 + layer.texel;
    let arm = exp(-pow((aside - crest) / thickness, 2.0)) * exp(-behind / (half_beam * 15.0));
    let breaking = arm * smoothstep(0.15, 1.4, bow + bow_waves * bow * 0.6);

    let calm = inside * fade * smoothstep(0.5, 6.0, speed) * 0.8;
    return vec4f(height, 0.0, calm, saturate(trail + breaking));
}
