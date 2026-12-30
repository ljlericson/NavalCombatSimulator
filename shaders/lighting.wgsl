// How sun, sky and lamps light a solid surface. Needs common.wgsl.

// Fraction of sunlight that gets through the clouds, seen from straight below
// the layer along the light's direction. Drawn by cloud_shadow.wgsl.
@group(1) @binding(0)
var cloud_shadow_map: texture_2d<f32>;
@group(1) @binding(1)
var cloud_shadow_sampler: sampler;
// How far away from the light the ships are, one layer for each of
// `nearby.shadows`. Drawn by ship_shadow.wgsl.
@group(1) @binding(2)
var ship_shadow_map: texture_depth_2d_array;
@group(1) @binding(3)
var ship_shadow_sampler: sampler_comparison;
// Where smoke begins, seen from the light, and how much of it there is behind
// that. Drawn by smoke_shadow.wgsl.
@group(1) @binding(4)
var smoke_start_map: texture_2d<f32>;
@group(1) @binding(5)
var smoke_depth_map: texture_2d<f32>;

// Assumed beyond the edge of the map.
const AVERAGE_SHADOW = 0.6;
// Metres behind the first smoke at which the layers of the map end. The last one
// has all of it. Must match smoke_shadow.wgsl.
const SMOKE_LAYERS = vec4f(6.0, 18.0, 45.0, 110.0);
const NO_SMOKE = 30000.0;

// `ground` is a point on the underside of the cloud layer.
fn cloud_light_at(ground: vec2f) -> f32 {
    let uv = (ground - frame.shadow_center) / frame.shadow_size + 0.5;
    let edge = max(abs(uv.x - 0.5), abs(uv.y - 0.5));
    let light = textureSampleLevel(cloud_shadow_map, cloud_shadow_sampler, uv, 0.0).r;
    return mix(light, AVERAGE_SHADOW, smoothstep(0.35, 0.5, edge));
}

// 1 in full sun, near 0 in the shadow of a thick cloud.
fn through_clouds(position: vec3f) -> f32 {
    let up = frame.cloud_bottom - position.y;
    let ground = position.xz + frame.light_direction.xz / max(frame.light_direction.y, 0.05) * up;
    // Inside the layer there is less and less cloud left above.
    let height = -up / (frame.cloud_top - frame.cloud_bottom);
    return mix(cloud_light_at(ground), 1.0, saturate(height));
}

// To the side of the light, upwards, and towards it.
fn light_space(offset: vec3f) -> vec3f {
    let up = cross(frame.light_direction, frame.light_right);
    return vec3f(dot(offset, frame.light_right), dot(offset, up), dot(offset, frame.light_direction));
}

// How much smoke lies between here and the light: 1 leaves a third of it.
fn smoke_towards_light(position: vec3f) -> f32 {
    let at = light_space(position - frame.smoke_center);
    let place = at.xy / frame.smoke_reach;
    let edge = 1.0 - smoothstep(0.85, 0.98, max(abs(place.x), abs(place.y)));
    if edge <= 0.0 {
        return 0.0;
    }
    let uv = uv_of(place);
    let start = textureSampleLevel(smoke_start_map, cloud_shadow_sampler, uv, 0.0).r;
    if start > NO_SMOKE {
        return 0.0;
    }
    let behind = -at.z - start;
    if behind <= 0.0 {
        return 0.0;
    }
    let amounts = textureSampleLevel(smoke_depth_map, cloud_shadow_sampler, uv, 0.0);
    var found = amounts.x * saturate(behind / SMOKE_LAYERS.x);
    found += (amounts.y - amounts.x) * saturate((behind - SMOKE_LAYERS.x) / (SMOKE_LAYERS.y - SMOKE_LAYERS.x));
    found += (amounts.z - amounts.y) * saturate((behind - SMOKE_LAYERS.y) / (SMOKE_LAYERS.z - SMOKE_LAYERS.y));
    found += (amounts.w - amounts.z) * saturate((behind - SMOKE_LAYERS.z) / (SMOKE_LAYERS.w - SMOKE_LAYERS.z));
    return found * edge;
}

// 0 where a ship is in the way of the light. `normal` is that of the surface.
fn past_ships(position: vec3f, normal: vec3f) -> f32 {
    let samples = i32(frame.shadow_samples);
    if samples == 0 {
        return 1.0;
    }
    let texel = 2.0 / f32(textureDimensions(ship_shadow_map).x);
    var light = 1.0;
    for (var i = 0u; i < nearby.shadow_count; i++) {
        let ball = nearby.shadows[i];
        // A little outside of the surface, or it would shade itself.
        let start = position + (normal * 1.6 + frame.light_direction) * texel * ball.radius;
        let at = light_space(start - ball.center) / ball.radius;
        if dot(at.xy, at.xy) > 1.0 || at.z > 1.0 {
            continue;
        }
        let depth = clamp(0.5 - at.z * 0.5, 0.0, 1.0);
        var lit = 0.0;
        for (var s = 0; s < samples; s++) {
            // Spread evenly over a disc.
            let away = sqrt((f32(s) + 0.5) / f32(samples)) * 1.7 * texel;
            let around = f32(s) * 2.3999632;
            let place = at.xy + vec2f(cos(around), sin(around)) * away;
            lit += textureSampleCompareLevel(
                ship_shadow_map, ship_shadow_sampler, uv_of(place), i, depth);
        }
        light = min(light, lit / f32(samples));
    }
    return light;
}

// Everything that can be in the way of sun or moon.
fn sun_visibility(position: vec3f, normal: vec3f) -> f32 {
    return through_clouds(position) * past_ships(position, normal)
        * exp(-smoke_towards_light(position) * 0.8);
}

struct LampLight {
    // Falls on the surface, and is mirrored by it.
    soft: vec3f,
    mirrored: vec3f,
}

// Fires, explosions and lamps. `view` points to the camera.
fn lamp_light(position: vec3f, normal: vec3f, view: vec3f, roughness: f32) -> LampLight {
    var out = LampLight(vec3f(0.0), vec3f(0.0));
    for (var i = 0u; i < nearby.lamp_count; i++) {
        let lamp = nearby.lamps[i];
        let way = lamp.position - position;
        let distance2 = dot(way, way);
        if distance2 > lamp.reach * lamp.reach {
            continue;
        }
        let distance = sqrt(distance2);
        let direction = way / distance;
        // To nothing at the end of its reach.
        let edge = 1.0 - distance2 / (lamp.reach * lamp.reach);
        let light = lamp.color * edge * edge / (distance2 + 2.0);
        // Wraps around a little, as fires are not points.
        out.soft += light * saturate(dot(normal, direction) * 0.8 + 0.2);
        out.mirrored += light * mirrored(normal, view, direction, roughness);
    }
    return out;
}

// How much light from `light` a rough surface mirrors to `view`, for a surface
// that mirrors 4 % of what comes from straight ahead (GGX).
fn mirrored(normal: vec3f, view: vec3f, light: vec3f, roughness: f32) -> f32 {
    let facing_light = dot(normal, light);
    if facing_light <= 0.0 {
        return 0.0;
    }
    let half_way = normalize(view + light);
    let facing = max(dot(normal, view), 0.05);
    let aligned = max(dot(normal, half_way), 0.0);
    let a = roughness * roughness;
    let a2 = a * a;
    let d = aligned * aligned * (a2 - 1.0) + 1.0;
    let spread = a2 / (PI * d * d);
    let k = (roughness + 1.0) * (roughness + 1.0) / 8.0;
    let hidden = (facing / (facing * (1.0 - k) + k)) * (facing_light / (facing_light * (1.0 - k) + k));
    let fresnel = 0.04 + 0.96 * pow(1.0 - max(dot(half_way, view), 0.0), 5.0);
    return min(PI * spread * hidden * fresnel / (4.0 * facing), 60.0);
}

fn surface_light(position: vec3f, normal: vec3f) -> vec3f {
    let facing = max(dot(normal, frame.light_direction), 0.0);
    var light = sky_light(normal);
    if facing > 0.0 {
        light += frame.light_color * facing * sun_visibility(position, normal);
    }
    return light + lamp_light(position, normal, normal, 1.0).soft;
}
