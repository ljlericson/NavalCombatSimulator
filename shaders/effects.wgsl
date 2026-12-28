// Smoke, fire and splashes: round spots that face the camera. Drawn over the
// finished water.

// Must match `Instance` in effects.rs.
struct Particle {
    // Position and size in metres.
    @location(0) place: vec4f,
    // Linear RGB and opacity.
    @location(1) color: vec4f,
    // 1 shines by itself, 0 is lit by the sun.
    @location(2) glow: f32,
}

struct VertexOutput {
    @builtin(position) clip_position: vec4f,
    // -1 to 1.
    @location(0) spot: vec2f,
    @location(1) color: vec4f,
    @location(2) glow: f32,
}

// So that missiles can still be made out from far away.
const SMALLEST = 0.0016;

@vertex
fn vs_main(@builtin(vertex_index) index: u32, particle: Particle) -> VertexOutput {
    var corners = array<vec2f, 6>(
        vec2f(-1.0, -1.0), vec2f(1.0, -1.0), vec2f(-1.0, 1.0),
        vec2f(-1.0, 1.0), vec2f(1.0, -1.0), vec2f(1.0, 1.0),
    );
    let spot = corners[index];
    let center = particle.place.xyz;
    let way = center - frame.camera_position;
    let distance = max(length(way), 0.01);
    let forward = way / distance;
    let right = normalize(cross(forward, vec3f(0.0, 1.0, 0.0)) + vec3f(1e-5, 0.0, 0.0));
    let up = cross(right, forward);
    var radius = particle.place.w * 0.5;
    if particle.glow > 0.5 {
        radius = max(radius, distance * SMALLEST);
    }

    var out: VertexOutput;
    let position = center + (right * spot.x + up * spot.y) * radius;
    out.clip_position = frame.view_proj * vec4f(position, 1.0);
    out.spot = spot;
    var color = particle.color.rgb;
    if particle.glow < 0.5 {
        let light = SUN_COLOR * 0.55 + fill_light(vec3f(0.0, 1.0, 0.0));
        color *= light;
    }
    out.color = vec4f(mix(color, SKY_HORIZON, haze_amount(distance)), particle.color.a);
    out.glow = particle.glow;
    return out;
}

@fragment
fn fs_main(in: VertexOutput) -> @location(0) vec4f {
    // Closer is a larger depth.
    if in.clip_position.z < textureLoad(scene_depth, vec2i(in.clip_position.xy), 0) {
        discard;
    }
    let edge = 1.0 - smoothstep(0.3, 1.0, length(in.spot));
    let opacity = edge * in.color.a;
    // Fire adds its light to what is behind it; smoke covers it.
    return vec4f(in.color.rgb * opacity, opacity * (1.0 - in.glow * 0.7));
}
