// Selected models in plain white, without what is under water.

struct Object {
    transform: mat4x4f,
}

@group(3) @binding(0)
var<uniform> object: Object;

struct VertexOutput {
    @builtin(position) clip_position: vec4f,
    @location(0) world_position: vec3f,
}

@vertex
fn vs_main(@location(0) position: vec3f) -> VertexOutput {
    let world = object.transform * vec4f(position, 1.0);
    return VertexOutput(frame.view_proj * world, world.xyz);
}

@fragment
fn fs_main(in: VertexOutput) -> @location(0) vec4f {
    if in.world_position.y < waves(in.world_position.xz, 1.0).height {
        discard;
    }
    return vec4f(1.0);
}
