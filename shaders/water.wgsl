// The sea: an endless surface found per pixel instead of with a mesh, blended
// over the finished scene so that submerged parts show through. The waves are
// only for looks; nothing floats on them.

const TAU = 6.2831853;
const WAVE_COUNT = 14;
// Refinement steps when finding where the view ray meets the waves.
const HIT_STEPS = 3;

const WATER_DEEP = vec3f(0.012, 0.075, 0.115);
const WATER_CREST = vec3f(0.03, 0.17, 0.18);
// How quickly things disappear below the surface, per wave length.
const MURKINESS = 1.8;

struct Waves {
    height: f32,
    slope: vec2f,
    // Steepness of the waves too small to see at this distance.
    roughness: f32,
}

// Many waves of different size and direction added up. Waves smaller than
// `footprint`, the size of a pixel on the water, are left out to avoid flicker.
fn waves(start: vec2f, footprint: f32) -> Waves {
    var p = start;
    var angle = 0.6;
    var frequency = TAU / frame.wave_length;
    var amplitude = frame.wave_height * 0.25;
    var out = Waves(0.0, vec2f(0.0), 0.0);
    for (var i = 0; i < WAVE_COUNT; i++) {
        let direction = vec2f(cos(angle), sin(angle));
        // Longer waves travel faster, as on real deep water.
        let speed = 1.6 * sqrt(frequency * frame.wave_length / TAU);
        let phase = dot(direction, p) * frequency + frame.time * speed + f32(i) * 1.7;
        // Sharper crests and flatter troughs than a plain sine.
        let wave = exp(sin(phase) - 1.0);
        let steepness = wave * cos(phase) * frequency * amplitude;

        let visible = 1.0 - smoothstep(0.08, 0.35, footprint * frequency / TAU);
        out.height += (wave - 0.466) * amplitude * visible;
        out.slope += direction * steepness * visible;
        let hidden = amplitude * frequency * (1.0 - visible);
        out.roughness += hidden * hidden * 0.12;

        // Let big waves push the small ones around, so the pattern never looks regular.
        p -= direction * wave * cos(phase) * 0.25 / frequency;
        angle += 2.4;
        frequency *= 1.32;
        amplitude *= 0.76;
    }
    return out;
}

@vertex
fn vs_main(@builtin(vertex_index) index: u32) -> ScreenVertex {
    return screen_triangle(index);
}

@fragment
fn fs_main(in: ScreenVertex) -> @location(0) vec4f {
    let direction = normalize(camera_to_pixel(in.ndc, 1.0));
    let pixel_angle = length(fwidth(direction));

    let camera = frame.camera_position;
    let above = camera.y - frame.water_level;
    var distance = -above / direction.y;
    if distance <= 0.0 || abs(direction.y) < 1e-6 {
        discard;
    }
    let solid = scene_distance(in);
    // The waves can't lift the surface by more than their height.
    if distance - frame.wave_height / abs(direction.y) > solid {
        discard;
    }

    // Follow the ray to the wavy surface. Fades out at grazing angles, where
    // the waves can't be made out and the search would not settle.
    let relief = saturate(abs(direction.y) * 6.0);
    let footprint = distance * pixel_angle / max(abs(direction.y), 0.02);
    for (var i = 0; i < HIT_STEPS; i++) {
        let height = waves(camera.xz + direction.xz * distance, footprint).height * relief;
        distance = max((height - above) / direction.y, 0.0);
    }
    if distance > solid {
        discard;
    }

    let position = camera + direction * distance;
    let surface = waves(position.xz, footprint);
    let normal = normalize(vec3f(-surface.slope.x, 1.0, -surface.slope.y));
    let haze = 1.0 - exp(-pow(distance / frame.haze_distance, 1.5));

    if above < 0.0 {
        // From below: a bright window overhead, fading to murk at an angle.
        let window = smoothstep(0.45, 0.85, dot(direction, normal));
        return vec4f(mix(WATER_DEEP, sky_color(direction), window), 1.0);
    }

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
    let depth = min(solid - distance, 1e6 * frame.wave_length) / frame.wave_length;
    let clear = exp(-depth * MURKINESS) * (1.0 - reflectance);

    let color = reflection * reflectance + body * (1.0 - reflectance - clear) + sun * glitter;
    let opacity = 1.0 - clear * (1.0 - haze);
    return vec4f(mix(color, SKY_HORIZON * opacity, haze), opacity); // premultiplied
}
