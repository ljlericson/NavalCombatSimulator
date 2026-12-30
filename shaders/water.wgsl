// The sea: an endless surface found per pixel instead of with a mesh, blended
// over the finished scene so that submerged parts show through. The waves
// themselves are in waves.wgsl, and what ships and explosions add to them is in
// sea_map.wgsl.

// Refinement steps when finding where the view ray meets the waves.
const HIT_STEPS = 6;
// Ships and explosions don't raise the water by more than this. Metres.
const HIGHEST_STIR = 8.0;
// Metres. No ship is longer than this.
const LONGEST_HULL = 400.0;

const WATER_DEEP = vec3f(0.012, 0.075, 0.115);
const WATER_CREST = vec3f(0.03, 0.17, 0.18);
const FOAM = vec3f(0.84, 0.89, 0.92);
// How quickly things disappear below the surface, per metre.
const MURKINESS = 0.09;
// The same for a camera below the surface. Real water would hide a submarine
// from the other end of it.
const MURKINESS_BELOW = 0.005;
// Metres across the squalls that ruffle the sea.
const SQUALL = 850.0;
// Metres per second from which wind draws foam out into streaks.
const STREAKS_FROM = 9.5;

@vertex
fn vs_main(@builtin(vertex_index) index: u32) -> ScreenVertex {
    return screen_triangle(index);
}

fn smooth_noise(p: vec2f) -> f32 {
    return wander(p).x * 0.5 + 0.5;
}

// 0 to 1, in patches of a few metres. Even where those are too small to see.
fn foam_pattern(p: vec2f, footprint: f32) -> f32 {
    let fine = smooth_noise(p * 0.9) * 0.4 + smooth_noise(p * 2.6 + 17.0) * 0.2;
    let coarse = smooth_noise(p * 0.27 + 5.0) * 0.4;
    return mix(fine, 0.3, smoothstep(0.3, 1.5, footprint))
        + mix(coarse, 0.2, smoothstep(1.2, 5.0, footprint));
}

// How strong the wind is here compared to the rest of the sea. Gusts darken it
// in patches that move along with them.
fn squalls(place: vec2f) -> f32 {
    let wind = normalize(frame.wind + vec2f(1e-4, 0.0));
    let at = place - frame.surface_drift;
    // Longer along the wind than across.
    let turned = vec2f(dot(at, wind) * 0.55, dot(at, vec2f(-wind.y, wind.x)));
    let large = wander(turned / (SQUALL * 3.1)).y;
    let middle = wander(turned / SQUALL + 9.7).z;
    let small = wander(turned / (SQUALL * 0.21) + 31.3).x;
    return clamp(1.0 + large * 0.32 + middle * 0.33 + small * 0.2, 0.15, 2.0);
}

// Ripples of a hand's width up to a metre, which only show close by.
fn ripples(place: vec2f, footprint: f32, strength: f32) -> Waves {
    var out = Waves(0.0, vec2f(0.0), 0.0, 0.0);
    var length = 0.9;
    let shift = wander(place * 0.21) + wander(place * 0.047 + 3.1);
    for (var i = 0; i < i32(frame.fine_waves); i++) {
        let k = TAU / length;
        // Any closer to the size of a pixel, and they flicker.
        let visible = 1.0 - smoothstep(0.05, 0.22, footprint / length);
        if visible <= 0.0 {
            break;
        }
        // The same everywhere: far from the middle of the world, the smallest turn
        // would press them together.
        let angle = wave_angle(f32(i) * 1.7 + 5.0);
        let direction = vec2f(cos(angle), sin(angle));
        let phase = dot(direction, place) * k - frame.time * sqrt(9.81 * k) + shift[(i + 1) & 3] * 5.0 + shift[i & 3] * 3.0;
        out.slope += direction * cos(phase) * 0.055 * strength * visible;
        length *= 0.71;
    }
    if frame.rain > 0.0 && footprint < 0.12 {
        out.slope += raindrops(place) * (1.0 - smoothstep(0.04, 0.12, footprint));
    }
    return out;
}

// Rings where drops fall.
fn raindrops(place: vec2f) -> vec2f {
    var slope = vec2f(0.0);
    for (var layer = 0; layer < 3; layer++) {
        let at = place * (2.3 + f32(layer) * 0.7) + f32(layer) * 17.0;
        let cell = floor(at);
        let when = frame.time * 1.6 + chance(cell + 5.0).x * 3.0;
        // Another place each time.
        let drop = chance(cell + floor(when) * 13.0);
        if drop.z * 0.5 + 0.5 > frame.rain {
            continue;
        }
        let way = at - cell - 0.5 - drop.xy * 0.3;
        let distance = length(way);
        let age = fract(when);
        let ring = (distance - age * 0.5) * 32.0;
        slope += way / max(distance, 0.01) * sin(ring) * exp(-ring * ring * 0.09) * (1.0 - age) * 0.5;
    }
    return slope;
}

// Foam on crests that the wind breaks, and what is left of older ones.
fn white_caps(place: vec2f, surface: Waves, footprint: f32, squall: f32) -> f32 {
    let gust = mix(0.75, 1.25, saturate(squall * 0.5));
    // What the eye takes for foam is several times what is breaking right now.
    let share = frame.white_caps * 4.5 * gust * gust * gust;
    if share < 1e-4 {
        return 0.0;
    }
    // Crests are steeper than this on `share` of the sea.
    let limit = 0.23 - 0.456 * log(share);
    let at = place - frame.surface_drift * 0.03;
    // Crests break along their length, so noise is stretched that way.
    let ahead = vec2f(cos(frame.wave_direction), sin(frame.wave_direction));
    let turned_at = vec2f(dot(at, ahead), dot(at, vec2f(-ahead.y, ahead.x)) * 0.35);
    let ragged = wander(turned_at * 0.42).x * 0.65 + wander(at * 0.085 + 7.0).y * 0.6;
    // Waves break in some places and not in others, or the foam would stand in
    // rows like the crests do.
    let groups = wander(at * 0.021 + 3.3).z * 0.6 + wander(at * 0.0075 + 9.1).x * 0.5;
    let warped = turned_at * 1.6 + wander(at * 0.7).yz * 1.3;
    let fine = wander(warped + 3.0).z * 0.5 * (1.0 - smoothstep(0.2, 1.0, footprint));
    // Waves run ahead of their foam, so most of it lies on their backs.
    let behind = saturate(dot(surface.slope, ahead) * 2.2);
    let steep = surface.crest * 0.8 + ragged + groups + fine;
    let breaking = smoothstep(limit - 0.2, limit + 1.9, steep) * 0.85;
    let lace = smoothstep(limit - 1.6, limit + 0.9, steep + behind * 1.1) * 0.42;
    var foam = max(breaking, lace * smoothstep(0.002, 0.04, share));
    // Too far away to tell the crests apart.
    let far = smoothstep(0.06, 0.25, footprint / frame.wave_length);
    let blotches = saturate(1.0 + wander(at / 65.0).z * 0.8 + wander(at / 23.0).w * 0.5);
    foam = mix(foam, saturate(share * 1.1 * blotches), far);

    let speed = length(frame.wind) * gust;
    if speed > STREAKS_FROM {
        let wind = normalize(frame.wind);
        // Lines along the wind that bend, split and end.
        let turned = vec2f(dot(at, wind) * 0.05, dot(at, vec2f(-wind.y, wind.x)) * 0.42);
        let bent = turned + wander(at * 0.045).xy * vec2f(0.3, 1.5) + wander(at * 0.17).zw * 0.35;
        let streaks = wander(bent).x * 0.5 + wander(bent * vec2f(1.4, 1.9) + 11.0).y * 0.4
            + groups * 0.4;
        let strength = smoothstep(STREAKS_FROM, 20.0, speed);
        let close = 1.0 - smoothstep(0.7, 5.0, footprint);
        foam = max(foam, smoothstep(0.15, 1.0, streaks) * strength * 0.5 * close);
    }
    return foam;
}

// Everything between a camera below the surface and what it looks at.
fn under_water(direction: vec3f, solid: f32, pixel_angle: f32) -> vec4f {
    let camera = frame.camera_position;
    let up = vec3f(0.0, 1.0, 0.0);
    // Less light comes from below, and less reaches the deep. Some always does,
    // or nobody could see their submarine.
    let daylight = (0.3 + 0.7 * exp(camera.y * 0.012))
        * (sky_light(up) * 0.9 + frame.light_color * frame.light_direction.y * 0.7);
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
    let light = mix(WATER_DEEP * daylight, sky_color(direction), window);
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
    let highest = frame.wave_height * 1.3 + HIGHEST_STIR;
    if distance - highest / abs(direction.y) > solid {
        discard;
    }

    // Follow the ray to the wavy surface. Fades out at grazing angles, where
    // the waves can't be made out and the search would not settle.
    let relief = saturate(abs(direction.y) * 6.0);
    let footprint = distance * pixel_angle / max(abs(direction.y), 0.02);
    // The surface is somewhere between these. Without them, the search would jump
    // back and forth in front of steep waves.
    let span = highest / abs(direction.y);
    var nearest = max(distance - span, 0.0);
    var furthest = distance + span;
    // From high up, the waves hardly move what is seen of the sea.
    let steps = select(HIT_STEPS, 2, footprint > frame.wave_length * 0.1);
    for (var i = 0; i < steps; i++) {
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
    let place = position.xz;
    let stir = stirred(place, footprint);
    // Inside a hull. The shape cut out is simpler than the ship, so there has to be
    // something of it behind the surface, or there would be holes in the sea.
    if stir.g > 0.6 && solid - distance < LONGEST_HULL {
        discard;
    }
    let squall = squalls(place);
    let wind = length(frame.wind);
    var surface = waves(place, footprint);
    let caps = white_caps(place, surface, footprint, squall);
    // Wind ruffles the water between the waves too.
    surface.roughness = surface.roughness * mix(0.55, 1.0, squall) + 0.0006 + 0.0011 * wind * squall;
    surface.slope += ripples(place, footprint, saturate(0.25 + wind * 0.07) * squall).slope;
    surface.roughness += frame.rain * 0.006;
    // Churned water is smooth: it carries the large waves, but no ripples.
    surface.slope *= 1.0 - 0.55 * saturate(stir.b);
    surface.roughness *= 1.0 - 0.7 * saturate(stir.b);
    surface.height += stir.r;
    let slope = surface.slope + stirred_slope(place, footprint) * max(relief, 0.35);
    let normal = normalize(vec3f(-slope.x, 1.0, -slope.y));
    let haze = haze_amount(distance);
    let up = vec3f(0.0, 1.0, 0.0);

    let sun = frame.light_color * sun_visibility(position, up);
    let sky = sky_light(up);
    let facing = max(dot(normal, -direction), 0.0);
    // Shallow angles reflect more. Hidden roughness weakens that, since we then
    // mostly see the wave faces that are tilted towards us.
    // (Eric Bruneton's fit for the sea.)
    let uneven = sqrt(surface.roughness);
    let shallow = pow(1.0 - facing, 5.0 * exp(-2.69 * uneven)) / (1.0 + 22.7 * pow(uneven, 1.5));
    let reflectance = 0.02 + 0.98 * shallow;

    // Reflected sky, with clouds approximated from the shadow map.
    var mirror = reflect(direction, normal);
    mirror.y = abs(mirror.y) + sqrt(surface.roughness) * 0.7;
    mirror = normalize(mirror);
    let to_clouds = (frame.cloud_bottom - position.y) / max(mirror.y, 0.05);
    // Rough water blurs them.
    let seen = place + mirror.xz * to_clouds;
    let blur = to_clouds * (0.2 + sqrt(surface.roughness) * 2.2);
    var cloud = 0.0;
    for (var i = 0; i < 4; i++) {
        let side = vec2f(f32(i & 1), f32(i >> 1)) - 0.5;
        cloud += 0.25 - 0.25 * cloud_light_at(seen + vec2f(side.x + side.y * 0.4, side.y - side.x * 0.4) * blur);
    }
    // Close by, the next pixel may mirror quite another cloud.
    let jump = length(fwidth(seen));
    cloud = mix(cloud, 0.5 * frame.cloud_coverage, smoothstep(60.0, 400.0, jump));
    let cloud_color = sky * 1.05 + frame.cloud_light * 0.2 * (1.0 - frame.overcast * 0.8);
    let reflection = mix(sky_color(mirror), cloud_color, cloud * 0.6);

    // Glitter: how many tiny wave faces mirror the sun at us.
    let half_way = normalize(frame.light_direction - direction);
    let spread = 0.0006 + surface.roughness;
    let aligned = max(dot(half_way, normal), 0.001);
    let tangent2 = (1.0 - aligned * aligned) / (aligned * aligned);
    // Even a rough sea mirrors a low sun well.
    let grazing = 0.02 + 0.98 * pow(1.0 - max(dot(half_way, -direction), 0.0), 5.0);
    let glitter = exp(-tangent2 / (2.0 * spread)) / (TAU * spread) * mix(0.02, grazing, 0.6);

    // Light that enters the water and comes back out, brighter through crests.
    let crest = saturate(surface.height / frame.wave_height + 0.4);
    let lamps = lamp_light(position, normal, -direction, sqrt(sqrt(2.0 * spread)));
    let light = sun * frame.light_direction.y + sky * 0.7 + lamps.soft * 0.5;
    // Low sun shines right through the tops of the waves.
    let through = pow(saturate(dot(direction, frame.light_direction)), 4.0) * crest * crest * 0.35;
    let body = mix(WATER_DEEP, WATER_CREST, crest * 0.5) * light + WATER_CREST * sun * through;

    // How much of what is under water can be seen.
    let depth = min(solid - distance, 1e6);
    let clear = exp(-depth * MURKINESS) * (1.0 - reflectance);

    var color = reflection * reflectance + body * (1.0 - reflectance - clear) + sun * glitter
        + lamps.mirrored;
    var opacity = 1.0 - clear * (1.0 - haze);

    // Less foam leaves holes instead of getting evenly thinner. The air bubbles
    // between them make the water paler.
    let amount = saturate(max(stir.a, caps));
    if amount > 0.003 {
        let pattern = foam_pattern(place, footprint);
        let far = smoothstep(1.2, 5.0, footprint);
        let holes = smoothstep(0.75 - amount * 0.65, 1.05 - amount * 0.45, pattern + 0.12);
        let foam = amount * mix(holes, 0.75, far);
        let facing_sun = saturate(dot(normal, frame.light_direction));
        // It is lit from all sides, also through the water.
        let foam_light = sun * mix(facing_sun, 1.0, 0.2) + sky_light(normal) * 1.35 + lamps.soft;
        color = mix(color, vec3f(0.10, 0.30, 0.33) * foam_light, amount * 0.35);
        color = mix(color, FOAM * foam_light, foam * 0.95);
        opacity = mix(opacity, 1.0, saturate(foam + amount * 0.35));
    }
    return vec4f(mix(color, horizon_color(direction) * opacity, haze), opacity); // premultiplied
}
