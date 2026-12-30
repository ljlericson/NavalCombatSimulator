// Smoke, spray and fire: real volumes. Each puff is a ball, or a longer shape,
// filled with billows. A ray through it adds up the light that it scatters, and
// how much of what is behind it can still be seen.

@group(3) @binding(0)
var billow_noise: texture_3d<f32>;
@group(3) @binding(1)
var shred_noise: texture_3d<f32>;
@group(3) @binding(2)
var noise_sampler: sampler;

// Pixels for each step along the ray, down to this many steps.
const PIXELS_PER_STEP = 7.0;
const FEWEST_STEPS = 2.0;
// Puffs are a little wider than their radius, but thin there.
const MARGIN = 1.18;
// Metres after which the billows repeat that all puffs share: in narrow trails, and in
// large clouds. And how much of them is shared.
const SMALL_BILLOWS = 34.0;
const LARGE_BILLOWS = 120.0;
const SHARED = 0.65;
// Only with at least this many steps: weak graphics cards can't afford it.
const SHARING_FROM = 6.0;

struct VertexOutput {
    @builtin(position) clip_position: vec4f,
    @location(0) ndc: vec2f,
    @location(1) color: vec4f,
    // Position from the camera, and radius.
    @location(2) @interpolate(flat) center: vec4f,
    // Along the longer axis, and how much longer that is.
    @location(3) @interpolate(flat) axis: vec4f,
    // Random, share of its life, heat, steps.
    @location(4) @interpolate(flat) kind: vec4f,
    // From lamps and fires nearby.
    @location(5) @interpolate(flat) lamps: vec3f,
    @location(6) @interpolate(flat) age: f32,
}

@vertex
fn vs_main(@builtin(vertex_index) index: u32, puff: Puff) -> VertexOutput {
    let corner = quad_corner(index);
    let center = puff.place.xyz - frame.camera_position;
    let radius = puff.place.w * MARGIN;
    let extra = length(puff.stretch.xyz);
    let away = max(length(center), 0.01);
    let forward = center / away;

    var right = normalize(cross(forward, vec3f(0.0, 1.0, 0.0)) + vec3f(1e-5, 0.0, 0.0));
    var up = cross(right, forward);
    // Long ones lie along their direction, as far as it can be seen from here.
    let along = puff.stretch.xyz - forward * dot(puff.stretch.xyz, forward);
    let seen = length(along);
    if seen > radius * 0.05 {
        right = along / seen;
        up = cross(right, forward);
    }

    var out: VertexOutput;
    let reach = radius + extra;
    if away < reach * 1.6 {
        // The camera is almost inside, so any pixel may show it.
        out.clip_position = vec4f(corner, 0.5, 1.0);
        out.ndc = corner;
    } else {
        // Closer things look larger than their middle.
        let nearer = away / sqrt(away * away - radius * radius);
        let offset = right * corner.x * (radius + seen) + up * corner.y * radius;
        let clip = frame.offset_to_clip * vec4f(center + offset * nearer, 1.0);
        out.clip_position = clip;
        out.ndc = clip.xy / clip.w;
    }
    out.color = puff.color;
    out.center = vec4f(center, radius);
    out.axis = vec4f(puff.stretch.xyz / max(extra, 1e-4), extra / radius);
    let pixels = radius / away * abs(frame.offset_to_clip[1][1]) * frame.screen_size.y;
    let steps = clamp(pixels / PIXELS_PER_STEP, FEWEST_STEPS, frame.smoke_steps);
    out.kind = vec4f(puff.kind.xy, puff.stretch.w, steps);
    out.age = puff.kind.z;

    let position = puff.place.xyz;
    var lamps = vec3f(0.0);
    for (var i = 0u; i < nearby.lamp_count; i++) {
        let lamp = nearby.lamps[i];
        let way = lamp.position - position;
        let distance2 = dot(way, way);
        let edge = saturate(1.0 - distance2 / (lamp.reach * lamp.reach));
        // Not brighter inside a puff than at its edge.
        lamps += lamp.color * edge * edge / (distance2 + radius * radius * 0.5 + 2.0);
    }
    out.lamps = lamps;
    return out;
}

// The light of something glowing: dark red, orange, yellow and nearly white.
fn fire_color(heat: f32) -> vec3f {
    let h = max(heat, 0.0);
    return vec3f(3.2 * h * h, 1.45 * pow(h, 2.4), 0.42 * h * h * h * h);
}

fn phase(cos_angle: f32, g: f32) -> f32 {
    let g2 = g * g;
    return (1.0 - g2) / pow(1.0 + g2 - 2.0 * g * cos_angle, 1.5);
}

fn jitter(pixel: vec2f) -> f32 {
    return fract(52.9829189 * fract(dot(pixel, vec2f(0.06711056, 0.00583715))));
}

@fragment
fn fs_main(in: VertexOutput) -> @location(0) vec4f {
    let direction = view_direction(in.ndc);
    let radius = in.center.w;
    // Squeeze the puff into a ball with a radius of 1.
    let squeeze = 1.0 / (1.0 + in.axis.w);
    let axis = in.axis.xyz;
    let eye = -in.center.xyz / radius;
    let start = eye + axis * dot(eye, axis) * (squeeze - 1.0);
    let way = (direction + axis * dot(direction, axis) * (squeeze - 1.0)) / radius;
    let a = dot(way, way);
    let b = dot(start, way);
    let c = dot(start, start) - 1.0;
    let root = b * b - a * c;
    if root <= 0.0 {
        discard;
    }
    let half_length = sqrt(root) / a;
    var near = max(-b / a - half_length, 0.3);
    var far = -b / a + half_length;
    // Behind something solid, or under water.
    let solid = scene_distance(ScreenVertex(in.clip_position, in.ndc));
    far = min(far, solid);
    if frame.camera_position.y > 0.0 && direction.y < 0.0 {
        far = min(far, (frame.camera_position.y + 0.3) / -direction.y);
    }
    if far <= near {
        discard;
    }

    let steps = in.kind.w;
    let step = (far - near) / ceil(steps);
    let seed = vec3f(in.kind.x, fract(in.kind.x * 7.31), fract(in.kind.x * 17.77));
    // It boils while it is young.
    let boil = vec3f(0.0, -1.0, 0.0) * min(in.age * 0.035, 0.35) - vec3f(0.013, 0.0, 0.007) * in.age * 0.3;
    // With age, thin parts dissolve first, until only shreds are left.
    let eaten = mix(0.24, 0.55, in.kind.y);
    // Through the middle, this adds up to the amount in the colour's alpha.
    let blocked = in.color.a / (radius * 1.15);
    let cosine = dot(direction, frame.light_direction);
    // Thick smoke scatters light many times: a part of it more evenly.
    let ahead = mix(phase(cosine, 0.55), 1.0, 0.55);
    let hot = in.kind.z;
    let up = vec3f(0.0, 1.0, 0.0);
    let above = sky_light(up);
    let below = sky_light(-up);

    // The pattern moves along with the smoke.
    let drift = vec3f(frame.surface_drift.x, frame.time * 2.5, frame.surface_drift.y);
    let billows = select(SMALL_BILLOWS, LARGE_BILLOWS, radius > 11.0);
    let shares = frame.smoke_steps >= SHARING_FROM;

    var light = vec3f(0.0);
    var left = 1.0;
    let offset = jitter(in.clip_position.xy + in.kind.x * 91.0);
    let shadow_at = frame.camera_position + direction * (near + far) * 0.5;
    let clouds = through_clouds(shadow_at);
    for (var i = 0.0; i < ceil(steps); i += 1.0) {
        let t = near + (i + offset) * step;
        let q = start + way * t;
        let r2 = dot(q, q);
        if r2 >= 1.0 {
            continue;
        }
        let at = q * 0.21 + seed + boil * 0.5;
        let position = frame.camera_position + direction * t;
        let own = textureSampleLevel(billow_noise, noise_sampler, at, 0.0).r;
        // Puffs on top of each other share billows, or they would hide each other's.
        let drifting = (position - drift) / billows;
        var billow = own;
        if shares {
            let together = textureSampleLevel(billow_noise, noise_sampler, drifting, 0.0).r;
            billow = mix(own, together, SHARED);
        }
        let shreds = textureSampleLevel(shred_noise, noise_sampler, q * 0.7 + seed + boil * 2.0, 0.0).r;
        let body = 1.0 - r2;
        // Solid in the middle, only the thickest billows at the edge.
        let limit = mix(0.92, eaten, smoothstep(0.0, 0.8, body));
        let density = saturate((billow * 0.66 + shreds * 0.42 - limit) * 3.2);
        if density <= 0.004 {
            continue;
        }
        // Light has to come through the rest of this puff and all others.
        let rest = in.color.a * density * 0.5 * saturate(0.75 - dot(q, frame.light_direction) * 0.75);
        let through = max(smoke_towards_light(position), rest);
        // Billows that face the light are brighter than the creases behind them.
        let closer = select(at, drifting, shares) + frame.light_direction * 0.045;
        let next = textureSampleLevel(billow_noise, noise_sampler, closer, 0.0).r;
        let relief = clamp(1.0 + (billow - next) * 2.8, 0.25, 1.9);
        let sun = exp(-through) * 0.85 * relief + exp(-through * 0.28) * 0.3;
        let inside = 0.45 + 0.55 * exp(-in.color.a * 0.35 * (1.0 - r2));
        let ambient = mix(below, above, 0.55 + 0.45 * q.y) * inside * (0.55 + 0.75 * billow);
        var glow = vec3f(0.0);
        if hot > 0.02 {
            // The inside is hotter than the surface, and cools from the creases out.
            let heat = hot * (0.25 + 0.95 * body) * (0.55 + 0.75 * billow);
            glow = fire_color(heat) * frame.glow;
        }
        let lit = in.color.rgb * (frame.light_color * clouds * sun * ahead + ambient + in.lamps) + glow;
        let passed = exp(-density * blocked * step * 1.6);
        light += lit * left * (1.0 - passed);
        left *= passed;
        if left < 0.02 {
            break;
        }
    }
    var opacity = 1.0 - left;
    if opacity < 0.003 {
        discard;
    }
    let away = (near + far) * 0.5;
    let haze = haze_amount(away);
    // Fire gets through haze better than colours do.
    let faded = mix(light, horizon_color(direction) * opacity, haze * select(1.0, 0.5, hot > 0.3));
    // Not while flying through it.
    let entered = smoothstep(0.0, radius * 0.6, away);
    return vec4f(faded, opacity) * mix(0.35, 1.0, entered); // premultiplied
}
