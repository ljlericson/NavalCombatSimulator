// Lit, textured models.

struct Object {
    transform: mat4x4f,
}

@group(2) @binding(0)
var diffuse_texture: texture_2d<f32>;
@group(2) @binding(1)
var diffuse_sampler: sampler;
@group(3) @binding(0)
var<uniform> object: Object;

struct VertexInput {
    @location(0) position: vec3f,
    @location(1) normal: vec3f,
    @location(2) uv: vec2f,
    @location(3) color: vec4f,
}

struct VertexOutput {
    @builtin(position) clip_position: vec4f,
    @location(0) normal: vec3f,
    @location(1) uv: vec2f,
    @location(2) world_position: vec3f,
    @location(3) color: vec3f,
}

@vertex
fn vs_main(in: VertexInput) -> VertexOutput {
    var out: VertexOutput;
    let world = object.transform * vec4f(in.position, 1.0);
    out.clip_position = to_clip(world.xyz);
    out.world_position = world.xyz;
    // Fine for rotation and uniform scale. Non-uniform scale needs a normal matrix.
    out.normal = (object.transform * vec4f(in.normal, 0.0)).xyz;
    out.uv = in.uv;
    out.color = in.color.rgb;
    return out;
}

@fragment
fn fs_main(in: VertexOutput) -> @location(0) vec4f {
    let colour = textureSample(diffuse_texture, diffuse_sampler, in.uv);
    let light = surface_light(in.world_position, normalize(in.normal));
    return vec4f(add_haze(colour.rgb * in.color * light, in.world_position), colour.a);
}
