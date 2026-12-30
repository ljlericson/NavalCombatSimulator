// Everything small that flies or shines: pictures that face the camera. Drawn
// over the finished smoke.

// Must match `Shape` in effects.rs.
const GLOW = 1.0;
const BODY = 2.0;
const LAMP = 3.0;
// So that missiles can still be made out from far away.
const SMALLEST = 0.0011;
// Lamps are seen from far away at night. Pixels, half the width.
const LAMP_PIXELS = 1.35;

// Must match `Sprite` in effects_renderer.rs.
struct Sprite {
    // Position and size in metres.
    @location(0) place: vec4f,
    // Linear RGB and opacity.
    @location(1) color: vec4f,
    // Half of the extra length, and the heat.
    @location(2) stretch: vec4f,
    @location(3) shape: f32,
}

struct VertexOutput {
    @builtin(position) clip_position: vec4f,
    // -1 to 1.
    @location(0) spot: vec2f,
    @location(1) color: vec4f,
    // Shape and heat.
    @location(2) @interpolate(flat) kind: vec2f,
    @location(3) world_position: vec3f,
    @location(4) @interpolate(flat) up: vec3f,
}

@vertex
fn vs_main(@builtin(vertex_index) index: u32, sprite: Sprite) -> VertexOutput {
    var corners = array<vec2f, 6>(
        vec2f(-1.0, -1.0), vec2f(1.0, -1.0), vec2f(-1.0, 1.0),
        vec2f(-1.0, 1.0), vec2f(1.0, -1.0), vec2f(1.0, 1.0),
    );
    let spot = corners[index];
    let center = sprite.place.xyz;
    let way = center - frame.camera_position;
    let distance = max(length(way), 0.01);
    let forward = way / distance;
    let heat = sprite.stretch.w;

    let along = sprite.stretch.xyz - forward * dot(sprite.stretch.xyz, forward);
    let extra = length(along);
    var right = normalize(cross(forward, vec3f(0.0, 1.0, 0.0)) + vec3f(1e-5, 0.0, 0.0));
    var up = cross(right, forward);
    if extra > sprite.place.w * 0.05 {
        right = along / extra;
        up = cross(right, forward);
    }
    var radius = sprite.place.w * 0.5;
    var color = sprite.color;
    if sprite.shape == LAMP {
        let pixel = distance * 2.0 / (frame.offset_to_clip[1][1] * frame.screen_size.y);
        radius = max(radius, pixel * LAMP_PIXELS);
    } else {
        radius = max(radius, distance * SMALLEST * select(1.0, 0.5, heat < 0.3));
    }

    var out: VertexOutput;
    let position = center + right * spot.x * (radius + extra) + up * spot.y * radius;
    out.clip_position = to_clip(position);
    out.spot = spot;
    out.color = color;
    out.kind = vec2f(sprite.shape, heat);
    out.world_position = position;
    out.up = up;
    return out;
}

fn fire_color(heat: f32) -> vec3f {
    let h = max(heat, 0.0);
    return vec3f(3.2 * h * h, 1.45 * pow(h, 2.4), 0.42 * h * h * h * h);
}

@fragment
fn fs_main(in: VertexOutput) -> @location(0) vec4f {
    // Closer is a larger depth.
    let depth = textureLoad(scene_depth, vec2i(in.clip_position.xy), 0);
    let shape = in.kind.x;
    // A lamp sits right on the ship, so it may be a little inside. In here, `w` is
    // one divided by the distance.
    let closer = select(1.0, 1.0 + 1.5 * in.clip_position.w, shape == LAMP);
    if in.clip_position.z * closer < depth || in.world_position.y < -0.5 {
        discard;
    }
    let way = in.world_position - frame.camera_position;
    let distance = length(way);
    let haze = haze_amount(distance);
    let heat = in.kind.y;
    let from_middle = length(in.spot);

    if shape == LAMP {
        let edge = saturate(1.0 - from_middle);
        return vec4f(in.color.rgb * edge * edge * in.color.a * (1.0 - haze), 0.0);
    }
    if shape == GLOW {
        let edge = saturate(1.0 - from_middle);
        let core = edge * edge * (0.6 + 1.6 * edge);
        // Light from far away gets through haze better than colours do.
        let light = fire_color(heat) * frame.glow * core * in.color.a * (1.0 - haze * 0.7);
        return vec4f(light, saturate(core * in.color.a) * 0.35);
    }
    let solid = 1.0 - smoothstep(0.7, 1.0, max(abs(in.spot.y), from_middle));
    let light = frame.light_color * 0.5 * (0.6 + 0.4 * in.spot.y) + sky_light(in.up);
    let color = mix(in.color.rgb * light, horizon_color(way / distance), haze);
    return vec4f(color * solid, solid) * in.color.a;
}
