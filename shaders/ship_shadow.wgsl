// Ships as the sun or moon sees them. Needs common.wgsl.

struct Object {
    transform: mat4x4f,
}

@group(1) @binding(0)
var<uniform> ball: ShadowBall;
@group(3) @binding(0)
var<uniform> object: Object;

@vertex
fn vs_main(@location(0) position: vec3f) -> @builtin(position) vec4f {
    let world = object.transform * vec4f(position, 1.0);
    let offset = (world.xyz - ball.center) / ball.radius;
    let up = cross(frame.light_direction, frame.light_right);
    let away = 0.5 - dot(offset, frame.light_direction) * 0.5;
    return vec4f(dot(offset, frame.light_right), dot(offset, up), saturate(away), 1.0);
}
