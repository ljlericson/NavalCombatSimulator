// Fills the 3D noise textures the clouds are made of. Runs once at startup.
// All noise here wraps around, so the textures tile seamlessly.

@group(0) @binding(0)
var output: texture_storage_3d<rgba8unorm, write>;

// PCG3D: three well mixed random values in 0..1 per integer cell.
fn hash(cell: vec3i) -> vec3f {
    var v = vec3u(cell) * 1664525u + 1013904223u;
    v.x += v.y * v.z;
    v.y += v.z * v.x;
    v.z += v.x * v.y;
    v ^= v >> vec3u(16u);
    v.x += v.y * v.z;
    v.y += v.z * v.x;
    v.z += v.x * v.y;
    return vec3f(v) / 4294967295.0;
}

fn wrap(cell: vec3i, period: i32) -> vec3i {
    return (cell + period) % period;
}

// Round blobs: 1 at the random points, falling to 0 between them.
fn worley(uv: vec3f, period: i32) -> f32 {
    let p = uv * f32(period);
    let cell = vec3i(floor(p));
    var nearest = 1.0;
    for (var x = -1; x <= 1; x++) {
        for (var y = -1; y <= 1; y++) {
            for (var z = -1; z <= 1; z++) {
                let neighbour = cell + vec3i(x, y, z);
                let point = vec3f(neighbour) + hash(wrap(neighbour, period));
                let offset = point - p;
                nearest = min(nearest, dot(offset, offset));
            }
        }
    }
    return 1.0 - sqrt(nearest);
}

fn worley_fbm(uv: vec3f, period: i32) -> f32 {
    return worley(uv, period) * 0.625
        + worley(uv, period * 2) * 0.25
        + worley(uv, period * 4) * 0.125;
}

// Smooth gradient noise, roughly -1..1.
fn perlin(uv: vec3f, period: i32) -> f32 {
    let p = uv * f32(period);
    let cell = vec3i(floor(p));
    let f = fract(p);
    let blend = f * f * f * (f * (f * 6.0 - 15.0) + 10.0);
    var total = 0.0;
    for (var i = 0; i < 8; i++) {
        let corner = vec3i(i & 1, (i >> 1) & 1, i >> 2);
        let gradient = normalize(hash(wrap(cell + corner, period)) * 2.0 - 1.0001);
        let weights = select(1.0 - blend, blend, corner == vec3i(1));
        total += dot(gradient, f - vec3f(corner)) * weights.x * weights.y * weights.z;
    }
    return total;
}

// 0..1, centred on 0.5.
fn perlin_fbm(uv: vec3f, first_period: i32) -> f32 {
    var total = 0.0;
    var amplitude = 0.5;
    var period = first_period;
    for (var octave = 0; octave < 5; octave++) {
        total += perlin(uv, period) * amplitude;
        amplitude *= 0.5;
        period *= 2;
    }
    return saturate(total + 0.5);
}

fn texel_uv(id: vec3u) -> vec3f {
    return (vec3f(id) + 0.5) / vec3f(textureDimensions(output));
}

// r: billowy cloud shapes. g: soft noise, used to vary the coverage.
@compute @workgroup_size(4, 4, 4)
fn shape(@builtin(global_invocation_id) id: vec3u) {
    let uv = texel_uv(id);
    let soft = perlin_fbm(uv, 4);
    let billows = worley_fbm(uv, 4);
    // Perlin connects the blobs, Worley makes them puffy.
    let perlin_worley = mix(billows, 1.0, soft);
    let fine = worley_fbm(uv, 8);
    let combined = perlin_worley - (1.0 - fine) * 0.35;
    // Stretch the range that actually occurs over 0..1.
    textureStore(output, id, vec4f(smoothstep(0.2, 0.85, combined), soft, 0.0, 1.0));
}

// r: small blobs that eat into the cloud edges.
@compute @workgroup_size(4, 4, 4)
fn detail(@builtin(global_invocation_id) id: vec3u) {
    textureStore(output, id, vec4f(worley_fbm(texel_uv(id), 3), 0.0, 0.0, 1.0));
}
