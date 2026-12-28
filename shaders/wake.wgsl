// The foam behind ships: a ribbon that lies on the waves. Drawn over the
// finished water. Needs waves.wgsl.

// Must match `VERTICES` in wake.rs.
const COLUMNS = 12u;
// Must match `LIFE` in wake.rs.
const LIFE = 110.0;
// The waves from the bow spread at this slope, whatever the speed of the ship.
const SPREAD = 0.35;
const WIDEST = 110.0;
// Roughly the angle of a pixel, to leave out the same waves as the water does.
const PIXEL_ANGLE = 0.0008;

// Two points of the trail, see `Point` in wake.rs.
struct Segment {
    // Position and side.
    @location(0) a_place: vec4f,
    // Metres behind the bow, age, strength, half the beam.
    @location(1) a_foam: vec4f,
    @location(2) b_place: vec4f,
    @location(3) b_foam: vec4f,
}

struct VertexOutput {
    @builtin(position) clip_position: vec4f,
    @location(0) world_position: vec3f,
    // Metres from the middle of the trail.
    @location(1) across: f32,
    @location(2) foam: vec4f,
}

@vertex
fn vs_main(@builtin(vertex_index) index: u32, segment: Segment) -> VertexOutput {
    // Two triangles for each column.
    var corners = array<vec2u, 6>(
        vec2u(0u, 0u), vec2u(1u, 0u), vec2u(0u, 1u),
        vec2u(0u, 1u), vec2u(1u, 0u), vec2u(1u, 1u),
    );
    let corner = corners[index % 6u];
    let column = f32(index / 6u + corner.x) / f32(COLUMNS) * 2.0 - 1.0;
    let place = select(segment.a_place, segment.b_place, corner.y == 1u);
    let foam = select(segment.a_foam, segment.b_foam, corner.y == 1u);

    var out: VertexOutput;
    let half_width = foam.w * 1.4 + min(foam.x * SPREAD, WIDEST) + 3.0;
    out.across = column * half_width;
    out.foam = foam;
    let position = place.xy + place.zw * out.across;

    // The same height as the water is drawn at: see `relief` in water.wgsl.
    let to_camera = frame.camera_position - vec3f(position.x, 0.0, position.y);
    let distance = length(to_camera);
    let slope = abs(to_camera.y) / distance;
    let footprint = distance * PIXEL_ANGLE / max(slope, 0.02);
    let height = waves(position, footprint).height * saturate(slope * 6.0);
    out.world_position = vec3f(position.x, height, position.y);
    out.clip_position = frame.view_proj * vec4f(out.world_position, 1.0);
    return out;
}

fn random(cell: vec2f) -> f32 {
    var p = fract(cell * vec2f(0.1031, 0.1030));
    p += dot(p, p.yx + 33.33);
    return fract((p.x + p.y) * p.x);
}

fn smooth_noise(p: vec2f) -> f32 {
    let cell = floor(p);
    let f = fract(p);
    let t = f * f * (3.0 - 2.0 * f);
    let north = mix(random(cell), random(cell + vec2f(1.0, 0.0)), t.x);
    let south = mix(random(cell + vec2f(0.0, 1.0)), random(cell + vec2f(1.0, 1.0)), t.x);
    return mix(north, south, t.y);
}

// 0 to 1, in patches of a few metres. Even where those are too small to see.
fn foam_pattern(p: vec2f, footprint: f32) -> f32 {
    let fine = smooth_noise(p * 0.9) * 0.45 + smooth_noise(p * 2.1 + 17.0) * 0.25;
    let coarse = smooth_noise(p * 0.23 + 5.0) * 0.3;
    return mix(fine + coarse, 0.5, smoothstep(0.5, 3.0, footprint));
}

@fragment
fn fs_main(in: VertexOutput) -> @location(0) vec4f {
    let distance = distance(in.world_position, frame.camera_position);
    let footprint = max(length(dpdx(in.world_position.xz)), length(dpdy(in.world_position.xz)));
    // Hidden by something solid, or seen from below. Closer is a larger depth.
    let solid = textureLoad(scene_depth, vec2i(in.clip_position.xy), 0);
    if in.clip_position.z < solid || frame.camera_position.y < 0.0 {
        discard;
    }

    let behind = in.foam.x;
    let age = in.foam.y;
    let half_beam = in.foam.w;
    let from_middle = abs(in.across);
    let fade = 1.0 - smoothstep(LIFE * 0.5, LIFE, age);

    // Water churned up by the propellers and the hull.
    let churned = half_beam * (0.85 + 0.014 * age) + 2.0;
    let trail = (1.0 - smoothstep(churned * 0.55, churned, from_middle))
        * (0.25 + 0.75 * exp(-age / 22.0)) * fade;
    // The bow wave, which runs off to both sides and dies down sooner.
    let crest = half_beam * smoothstep(0.0, 45.0, behind) + behind * SPREAD * 0.8;
    let thickness = 3.0 + behind * 0.035;
    let arm = exp(-pow((from_middle - crest) / thickness, 2.0)) * exp(-behind / 330.0);

    let amount = saturate(trail + arm * 1.1) * in.foam.z;
    let pattern = foam_pattern(in.world_position.xz, footprint);
    // Less foam leaves holes instead of getting evenly thinner.
    let foam = amount * smoothstep(0.75 - amount * 0.65, 1.05 - amount * 0.45, pattern + 0.12);
    // Air bubbles make the water between the foam a little paler.
    let opacity = saturate(foam * 0.9 + amount * 0.16);

    let light = surface_light(in.world_position, vec3f(0.0, 1.0, 0.0));
    let color = mix(vec3f(0.16, 0.42, 0.45), vec3f(0.86, 0.90, 0.92), saturate(foam * 1.6)) * light;
    let hazy = mix(color, SKY_HORIZON, haze_amount(distance));
    return vec4f(hazy * opacity, opacity); // premultiplied
}
