// Smoke, fire, spray and everything small that flies: pictures that face the
// camera. Drawn over the finished water.

// 4 by 4 pictures of smoke, see sprites.rs.
@group(3) @binding(0)
var billows: texture_2d<f32>;
@group(3) @binding(1)
var billow_sampler: sampler;

// Must match `Shape` in effects.rs.
const PUFF = 0.0;
const GLOW = 1.0;
const BODY = 2.0;
// Must match `PICTURES` in sprites.rs.
const PICTURES = 4.0;
// Must match `NEAR` in camera.rs.
const NEAR = 0.5;
// So that missiles can still be made out from far away.
const SMALLEST = 0.0011;

// Must match `Instance` in effects.rs.
struct Particle {
    // Position and size in metres.
    @location(0) place: vec4f,
    // Linear RGB and opacity.
    @location(1) color: vec4f,
    // Half of the extra length, and the heat.
    @location(2) stretch: vec4f,
    // Shape, seed and age.
    @location(3) kind: vec3f,
}

struct VertexOutput {
    @builtin(position) clip_position: vec4f,
    // -1 to 1.
    @location(0) spot: vec2f,
    @location(1) color: vec4f,
    @location(2) @interpolate(flat) kind: vec3f,
    @location(3) world_position: vec3f,
    // The directions of the picture in the world, for the light.
    @location(4) @interpolate(flat) right: vec3f,
    @location(5) @interpolate(flat) up: vec3f,
    // Radius in metres, and heat.
    @location(6) @interpolate(flat) size: vec2f,
    // Metres from the camera, measured straight ahead.
    @location(7) ahead: f32,
}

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
    let heat = particle.stretch.w;

    // Long ones lie along their direction, as far as it can be seen from here.
    // Others are turned at random.
    let along = particle.stretch.xyz - forward * dot(particle.stretch.xyz, forward);
    let extra = length(along);
    var right = normalize(cross(forward, vec3f(0.0, 1.0, 0.0)) + vec3f(1e-5, 0.0, 0.0));
    var up = cross(right, forward);
    if extra > particle.place.w * 0.05 {
        right = along / extra;
        up = cross(right, forward);
    } else {
        let angle = particle.kind.y * 40.0;
        let turned = right * cos(angle) + up * sin(angle);
        up = up * cos(angle) - right * sin(angle);
        right = turned;
    }
    var radius = particle.place.w * 0.5;
    if particle.kind.x != PUFF {
        radius = max(radius, distance * SMALLEST * select(1.0, 0.5, heat < 0.3));
    }

    var out: VertexOutput;
    let position = center + right * spot.x * (radius + extra) + up * spot.y * radius;
    out.clip_position = frame.view_proj * vec4f(position, 1.0);
    out.spot = spot;
    out.color = particle.color;
    out.kind = particle.kind;
    out.world_position = position;
    out.right = right;
    out.up = up;
    out.size = vec2f(radius, heat);
    out.ahead = out.clip_position.w;
    return out;
}

// The light of something glowing: dark red, orange, yellow and nearly white.
fn fire_color(heat: f32) -> vec3f {
    let h = max(heat, 0.0);
    return vec3f(3.2 * h * h, 1.45 * pow(h, 2.4), 0.42 * h * h * h * h);
}

@fragment
fn fs_main(in: VertexOutput) -> @location(0) vec4f {
    // Closer is a larger depth.
    let depth = textureLoad(scene_depth, vec2i(in.clip_position.xy), 0);
    if in.clip_position.z < depth {
        discard;
    }
    let distance = distance(in.world_position, frame.camera_position);
    let haze = haze_amount(distance);
    let heat = in.size.y;
    let from_middle = length(in.spot);

    if in.kind.x == GLOW {
        let edge = saturate(1.0 - from_middle);
        let core = edge * edge * (0.6 + 1.6 * edge);
        // Light from far away gets through haze better than colours do.
        let light = fire_color(heat) * core * in.color.a * (1.0 - haze * 0.7);
        return vec4f(light, saturate(core * in.color.a) * 0.35);
    }
    if in.kind.x == BODY {
        let solid = 1.0 - smoothstep(0.7, 1.0, max(abs(in.spot.y), from_middle));
        let light = SUN_COLOR * 0.5 * (0.6 + 0.4 * in.spot.y) + fill_light(in.up);
        let color = mix(in.color.rgb * light, SKY_HORIZON, haze);
        return vec4f(color * solid, solid) * in.color.a;
    }

    // One of the pictures, seen from either side.
    let seed = in.kind.y * PICTURES * PICTURES;
    let cell = vec2f(floor(seed) % PICTURES, floor(seed / PICTURES));
    let uv = (cell + in.spot * 0.49 + 0.5) / PICTURES;
    let billow = textureSampleLevel(billows, billow_sampler, uv, 0.0);

    // With age, thin parts dissolve first, until only shreds are left.
    let age = in.kind.z;
    let eaten = 0.03 + 0.6 * age;
    var opacity = smoothstep(eaten, eaten + 0.6, billow.b) * in.color.a;
    opacity *= 1.0 - age * age;

    // No hard edges where it touches something solid or the sea.
    let radius = in.size.x;
    let room = NEAR / max(depth, 1e-9) - in.ahead;
    opacity *= saturate(room / (radius * 0.4 + 0.2));
    opacity *= saturate((in.world_position.y + 0.4) / (radius * 0.35 + 0.1));
    // Nor while flying through it.
    opacity *= saturate((in.ahead - 1.0) / (radius * 0.5 + 1.0));
    if opacity < 0.004 {
        discard;
    }

    let flat_normal = billow.rg * 2.0 - 1.0;
    let toward = sqrt(saturate(1.0 - dot(flat_normal, flat_normal)));
    let view = (frame.camera_position - in.world_position) / distance;
    let normal = normalize(in.right * flat_normal.x + in.up * flat_normal.y + view * toward);
    // Light seeps around the edge, and shines through where the smoke is thin.
    let facing = saturate(dot(normal, frame.sun_direction) * 0.65 + 0.35);
    let through = pow(saturate(dot(-view, frame.sun_direction)), 6.0) * (1.0 - billow.b * 0.7);
    let sun = SUN_COLOR * sun_visibility(in.world_position);
    let light = sun * (facing * 0.95 * billow.a + through * 0.8) + fill_light(normal) * billow.a;
    let lit = mix(in.color.rgb * light, SKY_HORIZON, haze);

    // The inside is hotter than the surface, and cools from the creases out.
    let glow = heat * (0.35 + 0.95 * billow.b * billow.a);
    let fire = fire_color(glow) * (1.0 - haze * 0.7);
    let hidden = 1.0 - 0.5 * saturate(glow);
    return vec4f((lit * hidden + fire) * opacity, opacity);
}
