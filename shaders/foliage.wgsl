// Trees and bushes. There is no list of them: every plant belongs to a square of
// a fixed grid, and its place, size and existence follow from that square's
// position. So they use no memory, and are always found in the same spot again.

const BLOCK_SIDE = 32u; // must match land.rs
const BLOCKS_PER_SIDE = 16u; // must match land.rs
const PLANT_SIDES = 5u; // must match land.rs
const PLANT_RINGS = 4u; // must match land.rs
const TAU = 6.2831853;

struct VertexOutput {
    @builtin(position) clip_position: vec4f,
    @location(0) position: vec3f,
    @location(1) normal: vec3f,
    @location(2) color: vec3f,
}

// Radius and height of the crown's rings, for a height of 1.
fn crown(ring: u32) -> vec2f {
    var pointed = array(vec2f(0.05, 0.05), vec2f(0.24, 0.15), vec2f(0.15, 0.50), vec2f(0.07, 0.80), vec2f(0.0, 1.0));
    var round = array(vec2f(0.10, 0.05), vec2f(0.38, 0.28), vec2f(0.42, 0.58), vec2f(0.28, 0.86), vec2f(0.0, 1.0));
    return mix(pointed[ring], round[ring], land.foliage_roundness);
}

fn hidden() -> VertexOutput {
    // Every corner in the same place, so there is nothing to fill in.
    return VertexOutput(vec4f(0.0, 0.0, 0.0, 1.0), vec3f(0.0), vec3f(0.0, 1.0, 0.0), vec3f(0.0));
}

@vertex
fn vs_main(
    @builtin(vertex_index) index: u32,
    @builtin(instance_index) instance: u32,
) -> VertexOutput {
    let spacing = land.foliage_spacing;
    let block = instance / (BLOCK_SIDE * BLOCK_SIDE);
    let within = instance % (BLOCK_SIDE * BLOCK_SIDE);
    let half_side = i32(BLOCK_SIDE * BLOCKS_PER_SIDE / 2u);
    let nearest = vec2i(floor((frame.camera_position.xz - land.corner) / spacing));
    let square = nearest
        + vec2i(vec2u(block % BLOCKS_PER_SIDE, block / BLOCKS_PER_SIDE) * BLOCK_SIDE)
        + vec2i(vec2u(within % BLOCK_SIDE, within / BLOCK_SIDE)) - half_side;

    let chance = random(square);
    let place = (vec2f(square) + chance.xy) * spacing;
    let grid = place / land.cell;
    if any(grid < vec2f(0.0)) || any(grid > vec2f(land.cells)) {
        return hidden();
    }
    let density = textureSampleLevel(surface, surface_sampler, surface_uv(grid), 0.0).b;
    if density <= chance.z {
        return hidden();
    }
    let xz = land.corner + place;
    let foot = vec3f(xz.x, land_height(grid), xz.y);

    // Shrink towards the edge of the drawn area instead of popping up.
    let reach = max(min(f32(half_side) * spacing, frame.tree_distance), 1.0);
    let near = 1.0 - smoothstep(0.7, 0.97, distance(frame.camera_position, foot) / reach);
    let size = land.foliage_height * mix(0.6, 1.3, chance.w) * near;
    let middle = frame.view_proj * vec4f(foot + vec3f(0.0, size * 0.5, 0.0), 1.0);
    let margin = middle.w + size * 3.0;
    if size <= 0.0 || middle.w < -size || abs(middle.x) > margin || abs(middle.y) > margin {
        return hidden();
    }

    var corners = array(
        vec2u(0, 0), vec2u(0, 1), vec2u(1, 0),
        vec2u(1, 0), vec2u(0, 1), vec2u(1, 1),
    );
    let face = index / 6u;
    let corner = corners[index % 6u];
    let side = face % PLANT_SIDES + corner.x;
    let ring = face / PLANT_SIDES + corner.y;

    let angle = -(f32(side) / f32(PLANT_SIDES) + chance.x) * TAU;
    let around = vec3f(cos(angle), 0.0, sin(angle));
    let shape = crown(ring);
    let wobble = 0.8 + 0.4 * fract(chance.y * 7.0 + f32(side % PLANT_SIDES) * 0.37);
    let offset = (around * shape.x * wobble + vec3f(0.0, shape.y, 0.0)) * size;

    var out: VertexOutput;
    out.position = foot + offset;
    out.clip_position = frame.view_proj * vec4f(out.position, 1.0);
    out.normal = normalize(around + vec3f(0.0, mix(-0.3, 1.8, shape.y), 0.0));
    // Darker inside the wood, and no two plants quite alike.
    let shade = mix(0.55, 1.15, shape.y) * mix(0.75, 1.25, fract(chance.w * 13.0));
    out.color = land.foliage.rgb * shade * mix(vec3f(1.0), vec3f(1.2, 1.05, 0.8), chance.y * 0.6);
    return out;
}

@fragment
fn fs_main(in: VertexOutput) -> @location(0) vec4f {
    let light = surface_light(in.position, normalize(in.normal));
    return vec4f(add_haze(in.color * light, in.position), 1.0);
}
