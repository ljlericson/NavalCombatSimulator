// How sun and sky light a solid surface. Needs common.wgsl.

// Fraction of sunlight that gets through the clouds, seen from straight below
// the layer along the sun's direction. Drawn by cloud_shadow.wgsl.
@group(1) @binding(0)
var cloud_shadow_map: texture_2d<f32>;
@group(1) @binding(1)
var cloud_shadow_sampler: sampler;

// Assumed beyond the edge of the map.
const AVERAGE_SHADOW = 0.6;

// `ground` is a point on the underside of the cloud layer.
fn cloud_light_at(ground: vec2f) -> f32 {
    let uv = (ground - frame.shadow_center) / frame.shadow_size + 0.5;
    let edge = max(abs(uv.x - 0.5), abs(uv.y - 0.5));
    let light = textureSampleLevel(cloud_shadow_map, cloud_shadow_sampler, uv, 0.0).r;
    return mix(light, AVERAGE_SHADOW, smoothstep(0.35, 0.5, edge));
}

// 1 in full sun, near 0 in the shadow of a thick cloud.
fn sun_visibility(position: vec3f) -> f32 {
    let up = frame.cloud_bottom - position.y;
    let ground = position.xz + frame.sun_direction.xz / max(frame.sun_direction.y, 0.05) * up;
    // Inside the layer there is less and less cloud left above.
    let height = -up / (frame.cloud_top - frame.cloud_bottom);
    return mix(cloud_light_at(ground), 1.0, saturate(height));
}

// Soft light from every direction: blue from the sky, dim from the water, plus
// sunlight scattered by the air. This keeps shaded sides from going black.
fn fill_light(normal: vec3f) -> vec3f {
    let sky = mix(FILL_BELOW, FILL_ABOVE, normal.y * 0.5 + 0.5);
    let facing_sun = dot(normal, frame.sun_direction) * 0.5 + 0.5;
    return sky + SUN_COLOR * 0.10 * facing_sun;
}

fn surface_light(position: vec3f, normal: vec3f) -> vec3f {
    let facing = max(dot(normal, frame.sun_direction), 0.0);
    return SUN_COLOR * facing * sun_visibility(position) + fill_light(normal);
}
