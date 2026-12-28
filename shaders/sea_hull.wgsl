// What a hull does to the water around it: a wave piles up at the bow and peels
// off to both sides, the water drops along the middle, and closes behind the
// stern. Drawn into the sea map: needs sea_map_target.wgsl.

// Must match `HullMark` in sea_map.rs.
struct HullMark {
    // Position, and which way it points.
    @location(0) place: vec4f,
    // Length, half the beam, speed, draught.
    @location(1) shape: vec4f,
    // 0 once it has sunk, and how much deeper the bow is than usual.
    @location(2) state: vec2f,
}

struct VertexOutput {
    @builtin(position) clip_position: vec4f,
    // Metres from the middle, to starboard and towards the bow.
    @location(0) at: vec2f,
    @location(1) @interpolate(flat) shape: vec4f,
    @location(2) @interpolate(flat) state: vec2f,
}

@vertex
fn vs_main(@builtin(vertex_index) index: u32, hull: HullMark) -> VertexOutput {
    let half = vec2f(hull.shape.y * 2.0 + hull.shape.x * 0.3, hull.shape.x * 0.75) + layer.texel * 2.0;
    var out: VertexOutput;
    out.at = corner_of(index) * half;
    let forward = hull.place.zw;
    let starboard = vec2f(-forward.y, forward.x);
    out.clip_position = on_layer(hull.place.xy + starboard * out.at.x + forward * out.at.y);
    out.shape = hull.shape;
    out.state = hull.state;
    return out;
}

// Half the width of the hull, from -1 at the stern to 1 at the bow.
fn outline(along: f32, half_beam: f32) -> f32 {
    let bow = saturate((along - 0.25) / 0.75);
    let stern = saturate((-along - 0.6) / 0.4);
    return half_beam * (1.0 - pow(bow, 2.2)) * (1.0 - 0.22 * stern * stern);
}

fn bump(value: f32) -> f32 {
    return exp(-value * value);
}

@fragment
fn fs_main(in: VertexOutput) -> @location(0) vec4f {
    let length = in.shape.x;
    let half_beam = in.shape.y;
    let speed = in.shape.z;
    let afloat = in.state.x;
    let along = in.at.y / (length * 0.5);
    let aside = abs(in.at.x);
    let behind = (1.0 - along) * length * 0.5; // the bow
    // Metres outside the hull. Less than 0 on the inside.
    let beyond = max(abs(in.at.y) - length * 0.5, 0.0);
    let gap = max(aside - outline(clamp(along, -1.0, 1.0), half_beam), select(-1e3, beyond, beyond > 0.0));

    // A bow that plunges into a wave throws up more.
    let plunge = clamp(in.state.y / max(half_beam * 0.4, 0.5), -0.6, 1.5);
    let bow = bow_wave(speed, half_beam) * (1.0 + plunge * 0.7);
    let width = half_beam * 0.32 + max(behind, 0.0) * 0.05 + layer.texel * 0.5;
    let peel = max(behind, 0.0) * 0.2;
    let crest = bump((gap - peel) / width) * exp(-max(behind, 0.0) / (length * 0.24))
        * smoothstep(-half_beam * 0.6, half_beam * 0.4, behind);
    let trough = bump((behind - length * 0.5) / (length * 0.24)) * exp(-max(gap, 0.0) / (half_beam * 1.1));
    let closing = bump((behind - length * 1.06) / (length * 0.07)) * bump(aside / (half_beam * 1.1));
    let height = bow * (crest * 1.15 - trough * 0.42 + closing * 0.55) * afloat;

    // Nothing of the sea may show inside the ship.
    let edge = max(layer.texel * 0.7, 0.25);
    let cut = (1.0 - smoothstep(-edge * 2.0, -edge * 0.4, gap)) * afloat;

    // White water on the crest, and a thin line along the hull.
    let fast = saturate(speed / 10.0);
    let broken = crest * smoothstep(0.1, 1.0, bow) * 1.3;
    let line = exp(-max(gap, 0.0) / (0.5 + half_beam * 0.07 + layer.texel * 0.5)) * fast * 0.75
        * step(beyond, 0.5);
    let foam = saturate(max(broken, line) + closing * fast * 0.6) * afloat;
    return vec4f(height, cut, 0.0, foam);
}
