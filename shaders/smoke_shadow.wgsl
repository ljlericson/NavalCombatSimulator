// Puffs of smoke as the light sees them. First how far away the nearest smoke
// is, then how much of it there is within some distances behind that.

// Must match SMOKE_LAYERS in lighting.wgsl. The last layer has everything.
const LAYERS = vec4f(6.0, 18.0, 45.0, 1e6);
// Metres that the map sees in front of and behind its middle.
const DEPTH = 8000.0;
// Pixels along each side. Must match SHADOW_SIZE in effects_renderer.rs.
const SIZE = 1024.0;

@group(1) @binding(0)
var start_map: texture_2d<f32>;

struct VertexOutput {
    @builtin(position) clip_position: vec4f,
    @location(0) spot: vec2f,
    // Metres away from the light, seen from the middle of the map; radius; and
    // how much light it blocks.
    @location(1) @interpolate(flat) size: vec3f,
}

@vertex
fn vs_main(@builtin(vertex_index) index: u32, puff: Puff) -> VertexOutput {
    let corner = quad_corner(index);
    let radius = puff.place.w;
    let up = cross(frame.light_direction, frame.light_right);
    let offset = puff.place.xyz - frame.smoke_center;
    let center = vec2f(dot(offset, frame.light_right), dot(offset, up));
    let long = vec2f(dot(puff.stretch.xyz, frame.light_right), dot(puff.stretch.xyz, up));
    let extra = length(long);
    var right = vec2f(1.0, 0.0);
    if extra > 0.01 {
        right = long / extra;
    }
    // At least a pixel or two wide.
    let texel = frame.smoke_reach * 2.0 / SIZE;
    let wide = max(radius, texel);
    let place = center + right * corner.x * (wide + extra) + vec2f(-right.y, right.x) * corner.y * wide;
    var out: VertexOutput;
    out.clip_position = vec4f(place / frame.smoke_reach, 0.5, 1.0);
    out.spot = corner;
    let thinner = min(radius / texel, 1.0) * (1.0 - puff.kind.y * puff.kind.y);
    out.size = vec3f(-dot(offset, frame.light_direction), radius, puff.color.a * thinner);
    return out;
}

@fragment
fn fs_start(in: VertexOutput) -> @location(0) vec4f {
    let inside = 1.0 - dot(in.spot, in.spot);
    if inside <= 0.12 || in.size.z < 0.02 {
        discard;
    }
    return vec4f(clamp(in.size.x - sqrt(inside) * in.size.y * 0.8, -DEPTH, DEPTH), 0.0, 0.0, 1.0);
}

@fragment
fn fs_main(in: VertexOutput) -> @location(0) vec4f {
    let inside = 1.0 - dot(in.spot, in.spot);
    if inside <= 0.0 {
        discard;
    }
    let start = textureLoad(start_map, vec2i(in.clip_position.xy), 0).r;
    let half = max(sqrt(inside) * in.size.y, 0.1);
    let front = in.size.x - half;
    let share = saturate((start + LAYERS - front) / (2.0 * half));
    return in.size.z * inside * share * 0.7;
}
