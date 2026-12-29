// The sea: an endless surface found per pixel instead of with a mesh, blended
// over the finished scene so that submerged parts show through. The waves
// themselves are in waves.wgsl, and what ships and explosions add to them is in
// sea_map.wgsl.

// Refinement steps when finding where the view ray meets the waves.
const HIT_STEPS = 6;
// Ships and explosions don't raise the water by more than this. Metres.
const HIGHEST_STIR = 8.0;

const WATER_DEEP = vec3f(0.012, 0.075, 0.115);
const WATER_CREST = vec3f(0.03, 0.17, 0.18);
// How quickly things disappear below the surface, per metre.
const MURKINESS = 0.09;
// The same for a camera below the surface. Real water would hide a submarine
// from the other end of it.
const MURKINESS_BELOW = 0.0085;

@vertex
fn vs_main(@builtin(vertex_index) index: u32) -> ScreenVertex {
    return screen_triangle(index);
}

fn random(cell: vec2f) -> f32 {
    var p = fract(cell * vec2f(0.1031, 0.1030));
    p += dot(p, p.yx + 33.33);
    return fract((p.x + p.y) * p.x);
}

fn smooth_noise(p: vec2f) -> f32 {
    let cell = floor(p);
    let f = fract(p);
    let t = f * f * (3.0 - 2.0 * f);
    let north = mix(random(cell), random(cell + vec2f(1.0, 0.0)), t.x);
    let south = mix(random(cell + vec2f(0.0, 1.0)), random(cell + vec2f(1.0, 1.0)), t.x);
    return mix(north, south, t.y);
}

// 0 to 1, in patches of a few metres. Even where those are too small to see.
fn foam_pattern(p: vec2f, footprint: f32) -> f32 {
    let fine = smooth_noise(p * 0.9) * 0.4 + smooth_noise(p * 2.6 + 17.0) * 0.3;
    let coarse = smooth_noise(p * 0.23 + 5.0) * 0.3;
    return mix(fine + coarse, 0.5, smoothstep(0.5, 3.0, footprint));
}

// Everything between a camera below the surface and what it looks at.
fn under_water(direction: vec3f, solid: f32, pixel_angle: f32) -> vec4f {
    let camera = frame.camera_position;
    // Less light comes from below, and less reaches the deep. Some always does,
    // or nobody could see their submarine.
    let daylight = 0.3 + 0.7 * exp(camera.y * 0.012);
    let glow = WATER_DEEP * (1.25 + 1.1 * direction.y) * daylight * 1.6;
    let to_surface = select(1e6, -camera.y / max(direction.y, 1e-4), direction.y > 1e-4);
    let path = min(to_surface, solid);
    let murk = 1.0 - exp(-path * MURKINESS_BELOW);
    if solid < to_surface {
        return vec4f(glow * murk, murk);
    }
    // A bright window overhead, fading to murk at an angle.
    let place = camera.xz + direction.xz * to_surface;
    let footprint = to_surface * pixel_angle / max(direction.y, 0.02);
    let slope = waves(place, footprint).slope;
    let normal = normalize(vec3f(-slope.x, 1.0, -slope.y));
    let window = smoothstep(0.45, 0.85, dot(direction, normal));
    let light = mix(WATER_DEEP, sky_color(direction), window);
    return vec4f(mix(light, glow, murk), 1.0);
}

@fragment
fn fs_main(in: ScreenVertex) -> @location(0) vec4f {
    let direction = view_direction(in.ndc);
    let pixel_angle = length(fwidth(direction));

    let camera = frame.camera_position;
    let above = camera.y;
    if above < 0.0 {
        return under_water(direction, scene_distance(in), pixel_angle);
    }
    var distance = -above / direction.y;
    if distance <= 0.0 || abs(direction.y) < 1e-6 {
        discard;
    }
    let solid = scene_distance(in);
    // The waves can't lift the surface by more than their height.
    if distance - (frame.wave_height + HIGHEST_STIR) / abs(direction.y) > solid {
        discard;
    }

    // Follow the ray to the wavy surface. Fades out at grazing angles, where
    // the waves can't be made out and the search would not settle.
    let relief = saturate(abs(direction.y) * 6.0);
    let footprint = distance * pixel_angle / max(abs(direction.y), 0.02);
    // The surface is somewhere between these. Without them, the search would jump
    // back and forth in front of steep waves.
    let span = (frame.wave_height + HIGHEST_STIR) / abs(direction.y);
    var nearest = max(distance - span, 0.0);
    var furthest = distance + span;
    for (var i = 0; i < HIT_STEPS; i++) {
        let place = camera.xz + direction.xz * distance;
        let height = (waves(place, footprint).height + stirred(place, footprint).r) * relief;
        let next = (height - above) / direction.y;
        if next > distance {
            nearest = distance;
        } else {
            furthest = distance;
        }
        // Half a step is enough if a whole one would leave the range.
        let is_inside = next > nearest && next < furthest;
        distance = select(clamp((distance + next) * 0.5, nearest, furthest), next, is_inside);
    }
    if distance > solid {
        discard;
    }

    let position = camera + direction * distance;
    let stir = stirred(position.xz, footprint);
    if stir.g > 0.6 {
        discard; // inside a hull
    }
    var surface = waves(position.xz, footprint);
    // Churned water is smooth: it carries the large waves, but no ripples.
    surface.slope *= 1.0 - 0.55 * saturate(stir.b);
    surface.roughness *= 1.0 - 0.7 * saturate(stir.b);
    surface.height += stir.r;
    let slope = surface.slope + stirred_slope(position.xz, footprint) * max(relief, 0.35);
    let normal = normalize(vec3f(-slope.x, 1.0, -slope.y));
    let haze = haze_amount(distance);

    let sun = SUN_COLOR * sun_visibility(position);
    let facing = max(dot(normal, -direction), 0.0);
    // Shallow angles reflect more. Hidden roughness weakens that, since we then
    // mostly see the wave faces that are tilted towards us.
    let shallow = pow(1.0 - facing, 5.0 / (1.0 + 20.0 * sqrt(surface.roughness)));
    let reflectance = 0.02 + 0.98 * shallow * (1.0 - saturate(sqrt(surface.roughness) * 2.5));

    // Reflected sky, with clouds approximated from the shadow map.
    var mirrored = reflect(direction, normal);
    mirrored.y = abs(mirrored.y) + sqrt(surface.roughness) * 0.7;
    mirrored = normalize(mirrored);
    let to_clouds = (frame.cloud_bottom - position.y) / max(mirrored.y, 0.05);
    let cloud = 1.0 - cloud_light_at(position.xz + mirrored.xz * to_clouds);
    let reflection = mix(sky_color(mirrored), vec3f(0.62, 0.67, 0.74), cloud * 0.7);

    // Sun glitter: how many tiny wave faces mirror the sun at us.
    let half_way = normalize(frame.sun_direction - direction);
    let spread = 0.0006 + surface.roughness;
    let aligned = max(dot(half_way, normal), 0.001);
    let tangent2 = (1.0 - aligned * aligned) / (aligned * aligned);
    let glitter = exp(-tangent2 / (2.0 * spread)) / (TAU * spread) * 0.02;

    // Light that enters the water and comes back out, brighter through crests.
    let crest = saturate(surface.height / frame.wave_height + 0.4);
    let light = sun * frame.sun_direction.y + fill_light(vec3f(0.0, 1.0, 0.0)) * 0.7;
    let body = mix(WATER_DEEP, WATER_CREST, crest * 0.5) * light;

    // How much of what is under water can be seen.
    let depth = min(solid - distance, 1e6);
    let clear = exp(-depth * MURKINESS) * (1.0 - reflectance);

    var color = reflection * reflectance + body * (1.0 - reflectance - clear) + sun * glitter;
    var opacity = 1.0 - clear * (1.0 - haze);

    // Less foam leaves holes instead of getting evenly thinner. The air bubbles
    // between them make the water paler.
    let amount = saturate(stir.a);
    if amount > 0.003 {
        let pattern = foam_pattern(position.xz, footprint);
        let foam = amount * smoothstep(0.75 - amount * 0.65, 1.05 - amount * 0.45, pattern + 0.12);
        let facing_sun = saturate(dot(normal, frame.sun_direction));
        let foam_light = sun * facing_sun + fill_light(normal);
        color = mix(color, vec3f(0.10, 0.30, 0.33) * foam_light, amount * 0.35);
        color = mix(color, vec3f(0.84, 0.89, 0.92) * foam_light, foam * 0.95);
        opacity = mix(opacity, 1.0, saturate(foam + amount * 0.35));
    }
    return vec4f(mix(color, SKY_HORIZON * opacity, haze), opacity); // premultiplied
}
