// One piece of terrain, shared by the ground and what grows on it. Needs
// common.wgsl.

// Must match `LandUniform` in land.rs.
struct Land {
    // World x and z of the north-west corner.
    corner: vec2f,
    // Metres between points of the heightmap, and how many gaps there are.
    cell: f32,
    cells: f32,
    // Colours, each with the altitude up to which it applies.
    beach: vec4f,
    lowland: vec4f,
    highland: vec4f,
    peak: vec4f,
    // The last value is the y of a normal: flatter ground than that isn't rock.
    rock: vec4f,
    foliage: vec4f,
    foliage_spacing: f32,
    foliage_height: f32,
    foliage_roundness: f32,
}

@group(2) @binding(0)
var<uniform> land: Land;
@group(2) @binding(1)
var heights: texture_2d<f32>;
// The normal's x and z in red and green, foliage density in blue.
@group(2) @binding(2)
var surface: texture_2d<f32>;
@group(2) @binding(3)
var surface_sampler: sampler;

// `grid` counts cells from the north-west corner.
fn land_height(grid: vec2f) -> f32 {
    let p = clamp(grid, vec2f(0.0), vec2f(land.cells));
    let corner = min(floor(p), vec2f(land.cells - 1.0));
    let f = p - corner;
    let c = vec2i(corner);
    let north = mix(textureLoad(heights, c, 0).r, textureLoad(heights, c + vec2i(1, 0), 0).r, f.x);
    let south = mix(
        textureLoad(heights, c + vec2i(0, 1), 0).r,
        textureLoad(heights, c + vec2i(1, 1), 0).r,
        f.x
    );
    return mix(north, south, f.y);
}

fn surface_uv(grid: vec2f) -> vec2f {
    return (grid + 0.5) / (land.cells + 1.0);
}

fn surface_normal(encoded: vec2f) -> vec3f {
    let xz = encoded * 2.0 - 1.0;
    return normalize(vec3f(xz.x, sqrt(max(1.0 - dot(xz, xz), 0.01)), xz.y));
}

// Four random values from 0 to 1 per integer position.
fn random(cell: vec2i) -> vec4f {
    var v = vec4u(vec2u(cell), vec2u(cell.yx) ^ vec2u(0x9e3779b9u, 0x7f4a7c15u));
    v = v * 1664525u + 1013904223u;
    v += v.yzxy * v.wxyz;
    v ^= v >> vec4u(16u);
    v += v.yzxy * v.wxyz;
    return vec4f(v) / 4294967295.0;
}

// Smooth random values from 0 to 1, about one unit in size.
fn soft_noise(p: vec2f) -> f32 {
    let cell = floor(p);
    let f = p - cell;
    let blend = f * f * (3.0 - 2.0 * f);
    let c = vec2i(cell);
    let north = mix(random(c).x, random(c + vec2i(1, 0)).x, blend.x);
    let south = mix(random(c + vec2i(0, 1)).x, random(c + vec2i(1, 1)).x, blend.x);
    return mix(north, south, blend.y);
}
