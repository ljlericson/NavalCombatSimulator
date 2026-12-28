// The rings around a place where something hit the water. Ships feel the same
// waves: `Ripple::height` in waves.rs repeats this and has to be changed with
// it. Drawn into the sea map: needs sea_map_target.wgsl.

// Must match `RippleMark` in sea_map.rs.
struct RippleMark {
    // Position, radius and depth of the crater.
    @location(0) place: vec4f,
    // Age and reach.
    @location(1) spread: vec2f,
}

const GRAVITY = 9.81;
// Must match `RIPPLE_LIFE` in waves.rs.
const LIFE = 45.0;

struct VertexOutput {
    @builtin(position) clip_position: vec4f,
    @location(0) at: vec2f,
    @location(1) @interpolate(flat) crater: vec2f,
    @location(2) @interpolate(flat) spread: vec2f,
}

@vertex
fn vs_main(@builtin(vertex_index) index: u32, ripple: RippleMark) -> VertexOutput {
    var out: VertexOutput;
    out.at = corner_of(index) * ripple.spread.y;
    out.clip_position = on_layer(ripple.place.xy + out.at);
    out.crater = ripple.place.zw;
    out.spread = ripple.spread;
    return out;
}

@fragment
fn fs_main(in: VertexOutput) -> @location(0) vec4f {
    let radius = in.crater.x;
    let depth = in.crater.y;
    let age = in.spread.x;
    let distance = length(in.at);
    let fade = exp(-age / (LIFE * 0.4));
    let swing = age * sqrt(GRAVITY / radius);
    let near = pow(distance / radius, 2.0);
    let crater = -depth * exp(-near - swing * 0.35) * cos(swing);
    let r = max(distance, radius * 0.7);
    let k = GRAVITY * age * age / (4.0 * r * r);
    let strength = depth * radius * radius / 1.41421356 * k / r;
    let hidden = pow(k * radius, 2.0) * 0.25 + pow(k * layer.texel, 2.0);
    let ring = -strength * exp(-hidden) * cos(GRAVITY * age * age / (4.0 * r));
    let edge = 1.0 - smoothstep(0.8, 1.0, distance / in.spread.y);

    // Foam where it all came down again. It drifts apart while it fades.
    let patch_radius = radius * (1.35 + 0.06 * age);
    let foam = (1.0 - smoothstep(0.35, 1.0, distance / patch_radius)) * exp(-age / 24.0)
        * smoothstep(0.0, 1.0, age + 0.4);
    // The front of the blast whips up spray while it runs outwards.
    let front = exp(-pow((distance - radius * (1.0 + 5.0 * age)) / (radius * 0.35), 2.0))
        * exp(-age * 1.6);
    return vec4f((crater + ring) * fade * edge, 0.0, foam * 0.6, saturate(foam * 1.2 + front * 0.8));
}
