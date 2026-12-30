// Rain around the camera, and lightning. Neither has a list of its parts: their
// places follow from their numbers.

// Metres along each side of the boxes around the camera in which drops fall. The
// larger one has larger drops, or they could not be seen.
const NEAR_BOX = 34.0;
const FAR_BOX = 110.0;
// Metres per second, and seconds that the eye blurs a drop.
const FALL = 9.0;
const BLUR = 0.03;
// Pieces of lightning: the main one, then its branches. Must match rain.rs.
const TRUNK = 26u;

struct VertexOutput {
    @builtin(position) clip_position: vec4f,
    @location(0) spot: vec2f,
    @location(1) color: vec4f,
}

fn random(number: u32, salt: u32) -> vec3f {
    var v = vec3u(number, salt, number ^ 0x9e3779b9u) * 1664525u + 1013904223u;
    v.x += v.y * v.z;
    v.y += v.z * v.x;
    v.z += v.x * v.y;
    v ^= v >> vec3u(16u);
    v.x += v.y * v.z;
    v.y += v.z * v.x;
    v.z += v.x * v.y;
    return vec3f(v) / 4294967295.0;
}

fn corner_of(index: u32) -> vec2f {
    var corners = array<vec2f, 6>(
        vec2f(0.0, -1.0), vec2f(1.0, -1.0), vec2f(0.0, 1.0),
        vec2f(0.0, 1.0), vec2f(1.0, -1.0), vec2f(1.0, 1.0),
    );
    return corners[index];
}

// A thin strip between two places, seen from the front.
fn strip(head: vec3f, tail: vec3f, corner: vec2f, width: f32) -> vec4f {
    let place = mix(head, tail, corner.x);
    let across = normalize(cross(tail - head, place - frame.camera_position) + vec3f(1e-6));
    return to_clip(place + across * corner.y * width);
}

@vertex
fn vs_rain(@builtin(vertex_index) index: u32, @builtin(instance_index) number: u32) -> VertexOutput {
    let is_far = number % 3u == 0u;
    let box = select(NEAR_BOX, FAR_BOX, is_far);
    let chance = random(number, 3u);
    let velocity = vec3f(frame.wind.x, -FALL * (0.85 + 0.3 * chance.x), frame.wind.y);
    // The boxes stay in place in the world, and repeat.
    let at = fract(random(number, 1u) + (velocity * frame.time - frame.camera_position) / box);
    let head = frame.camera_position + (at - 0.5) * box;
    let tail = head + velocity * BLUR * select(1.0, 1.6, is_far);

    let distance = length(head - frame.camera_position);
    let pixel = distance * 2.0 / (frame.offset_to_clip[1][1] * frame.screen_size.y);
    let width = max(select(0.004, 0.012, is_far), pixel * 0.6);
    var out: VertexOutput;
    let corner = corner_of(index);
    out.clip_position = strip(head, tail, corner, width);
    if head.y < 0.3 {
        out.clip_position = vec4f(0.0, 0.0, -1.0, 1.0);
    }
    out.spot = corner;
    let edge = 1.0 - smoothstep(0.35, 0.5, distance / box);
    let light = sky_light(vec3f(0.0, 1.0, 0.0)) * 1.1 + frame.light_color * 0.15;
    out.color = vec4f(light, 0.36 * edge * smoothstep(0.6, 3.0, distance));
    return out;
}

@fragment
fn fs_rain(in: VertexOutput) -> @location(0) vec4f {
    let depth = textureLoad(scene_depth, vec2i(in.clip_position.xy), 0);
    if in.clip_position.z < depth {
        discard;
    }
    let ends = in.spot.x * (1.0 - in.spot.x) * 4.0;
    let opacity = in.color.a * (1.0 - in.spot.y * in.spot.y) * ends;
    return vec4f(in.color.rgb, 1.0) * opacity;
}

// Where the main bolt is, from the cloud (0) down to the sea (1).
fn trunk(share: f32) -> vec3f {
    let height = frame.cloud_bottom * 1.15;
    let salt = u32(frame.bolt.z * 65536.0);
    let jump = random(u32(share * f32(TRUNK) + 0.5), salt) - 0.5;
    let wild = sin(share * PI) * 0.75 + 0.12;
    let bend = (random(7u, salt) - 0.5) * (1.0 - share) * height * 0.8;
    let place = frame.bolt.xy + jump.xz * height * 0.16 * wild + bend.xz;
    return vec3f(place.x, height * (1.0 - share), place.y);
}

@vertex
fn vs_bolt(@builtin(vertex_index) index: u32, @builtin(instance_index) number: u32) -> VertexOutput {
    let salt = u32(frame.bolt.z * 65536.0);
    var head: vec3f;
    var tail: vec3f;
    var strength = 1.0;
    if number < TRUNK {
        head = trunk(f32(number) / f32(TRUNK));
        tail = trunk(f32(number + 1u) / f32(TRUNK));
    } else {
        // Four pieces for each branch.
        let piece = (number - TRUNK) % 4u;
        let branch = (number - TRUNK) / 4u;
        let chance = random(branch + 50u, salt);
        head = trunk(floor((0.1 + 0.6 * chance.x) * f32(TRUNK)) / f32(TRUNK));
        let size = frame.cloud_bottom * 0.11;
        for (var i = 0u; i <= piece; i++) {
            tail = head + vec3f(chance.y - 0.5, -0.45, chance.z - 0.5) * size * 1.6
                + (random(number * 0u + branch * 9u + i, salt + 5u) - 0.5) * size;
            if i < piece {
                head = tail;
            }
        }
        strength = 0.4 - 0.08 * f32(piece);
    }
    let middle = (head + tail) * 0.5;
    let distance = length(middle - frame.camera_position);
    let pixel = distance * 2.0 / (frame.offset_to_clip[1][1] * frame.screen_size.y);
    var out: VertexOutput;
    let corner = corner_of(index);
    out.clip_position = strip(head, tail, corner, max(3.0, pixel * 2.2));
    out.spot = corner;
    let seen = 1.0 - haze_amount(distance * 0.6);
    out.color = vec4f(vec3f(0.8, 0.86, 1.0) * 42.0 * frame.bolt.w * frame.glow * strength * seen, 0.0);
    return out;
}

@fragment
fn fs_bolt(in: VertexOutput) -> @location(0) vec4f {
    let depth = textureLoad(scene_depth, vec2i(in.clip_position.xy), 0);
    if in.clip_position.z < depth {
        discard;
    }
    let across = 1.0 - abs(in.spot.y);
    return vec4f(in.color.rgb * across * across, 0.0);
}
