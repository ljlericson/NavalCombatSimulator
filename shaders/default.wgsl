// Lit, textured models: mostly painted metal, which mirrors a little.

struct Object {
    transform: mat4x4f,
}

@group(2) @binding(0)
var diffuse_texture: texture_2d<f32>;
@group(2) @binding(1)
var diffuse_sampler: sampler;
@group(3) @binding(0)
var<uniform> object: Object;

// Of paint, and once rain runs down it.
const DRY = 0.52;
const WET = 0.2;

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
fn fs_main(in: VertexOutput, @builtin(front_facing) is_front: bool) -> @location(0) vec4f {
    let texel = textureSample(diffuse_texture, diffuse_sampler, in.uv);
    var color = texel.rgb * in.color;
    // Thin plates are seen from behind too, and some parts are built inside out.
    let normal = normalize(select(-in.normal, in.normal, is_front));
    let position = in.world_position;
    let view = normalize(frame.camera_position - position);

    // Rain runs off steep sides, and the sea keeps the waterline wet.
    let splashed = 1.0 - smoothstep(0.6, 2.2, position.y);
    let wet = max(frame.rain * (0.45 + 0.55 * saturate(normal.y)), splashed * 0.8);
    color *= 1.0 - 0.3 * wet;
    let roughness = mix(DRY, WET, wet);

    let facing = dot(normal, frame.light_direction);
    // The sea throws some of the light back up.
    var light = sky_light(normal) * 1.2;
    var shine = vec3f(0.0);
    if facing > 0.0 {
        let sun = frame.light_color * sun_visibility(position, normal);
        light += sun * facing;
        shine = sun * mirrored(normal, view, frame.light_direction, roughness);
    }
    let lamps = lamp_light(position, normal, view, roughness);
    light += lamps.soft;
    shine += lamps.mirrored;

    // The sky mirrored in the paint, more of it at shallow angles.
    let grazing = pow(1.0 - saturate(dot(normal, view)), 5.0);
    let reflectance = 0.04 + (1.0 - roughness) * 0.75 * grazing;
    let ahead = reflect(-view, normal);
    let sky = mix(sky_color(ahead), sky_light(ahead), saturate(roughness * 1.6));
    let finished = color * light * (1.0 - reflectance) + sky * reflectance + shine;
    return vec4f(add_haze(finished, position), texel.a);
}
