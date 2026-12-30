// The ground. Drawn as many copies of one flat grid, bent to the heightmap.

const PATCH_SIDE = 32u; // must match terrain.rs
const HILL_STEPS = 12;

struct PatchInstance {
    // In cells of the heightmap.
    @location(0) origin: vec2f,
    @location(1) step: f32,
    // Distance at which the patch has taken the shape of the next coarser level.
    @location(2) range: f32,
}

struct VertexOutput {
    @builtin(position) clip_position: vec4f,
    @location(0) position: vec3f,
    @location(1) grid: vec2f,
}

@vertex
fn vs_main(@builtin(vertex_index) index: u32, instance: PatchInstance) -> VertexOutput {
    var corners = array(
        vec2u(0, 0), vec2u(0, 1), vec2u(1, 0),
        vec2u(1, 0), vec2u(0, 1), vec2u(1, 1),
    );
    let square = index / 6u;
    let point = vec2f(vec2u(square % PATCH_SIDE, square / PATCH_SIDE) + corners[index % 6u]);

    // Slide every other point onto its neighbour before the coarser level takes
    // over, so there is no visible jump and no gap between levels.
    let flat = land.corner + (instance.origin + point * instance.step) * land.cell;
    let away = distance(frame.camera_position, vec3f(flat.x, 0.0, flat.y));
    let merge = smoothstep(0.72, 0.98, away / instance.range);
    let merged = point - fract(point * 0.5) * 2.0 * merge;

    let grid = instance.origin + merged * instance.step;
    let xz = land.corner + grid * land.cell;
    var out: VertexOutput;
    out.position = vec3f(xz.x, land_height(grid), xz.y);
    out.clip_position = to_clip(out.position);
    out.grid = grid;
    return out;
}

// 0 where another hill is in the way of a low sun.
fn hill_light(position: vec3f, grid: vec2f) -> f32 {
    let light = frame.light_direction;
    if frame.shadow_samples < 1.0 || light.y > 0.75 {
        return 1.0;
    }
    var lit = 1.0;
    var away = land.cell * 1.5;
    for (var i = 0; i < HILL_STEPS; i++) {
        let height = position.y + light.y * away;
        let ground = land_height(grid + light.xz * away / land.cell);
        // The further away the edge is, the softer its shadow.
        lit = min(lit, (height - ground) / (away * 0.035) + 0.8);
        if lit <= 0.0 {
            return 0.0;
        }
        away *= 1.55;
    }
    return saturate(lit);
}

@fragment
fn fs_main(in: VertexOutput) -> @location(0) vec4f {
    let details = textureSample(surface, surface_sampler, surface_uv(in.grid));
    let normal = surface_normal(details.rg);
    let xz = in.position.xz;
    let height = in.position.y;

    // Uneven borders between the colours, and small variations within them.
    let coarse = soft_noise(xz / 170.0) + soft_noise(xz / 43.0) * 0.5 - 0.75;
    let close = 1.0 - smoothstep(300.0, 1800.0, distance(in.position, frame.camera_position));
    let fine = (soft_noise(xz / 5.0) + soft_noise(xz / 1.3) - 1.0) * close;

    let blend_height = height * (1.0 + coarse * 0.35);
    var color = mix(land.beach.rgb, land.lowland.rgb,
        smoothstep(land.beach.a * 0.6, land.beach.a * 1.6, blend_height));
    color = mix(color, land.highland.rgb,
        smoothstep(land.lowland.a * 0.6, land.lowland.a * 1.4, blend_height));
    color = mix(color, land.peak.rgb,
        smoothstep(land.highland.a * 0.85, land.highland.a * 1.15, blend_height));
    // Low noise keeps slopes from turning to rock all at once.
    let steep = 1.0 - smoothstep(land.rock.a - 0.06, land.rock.a + 0.05, normal.y + coarse * 0.05);
    color = mix(color, land.rock.rgb, steep);
    // Distant woods: only the colour of the crowns is left.
    color = mix(color, land.foliage.rgb * 0.85, details.b * 0.8);
    color *= 1.0 + coarse * 0.25 + fine * 0.22;
    // Wet sand along the shore and under water.
    color *= mix(0.55, 1.0, smoothstep(-0.5, 1.5, height));

    let facing = max(dot(normal, frame.light_direction), 0.0);
    var light = sky_light(normal) + lamp_light(in.position, normal, normal, 1.0).soft;
    if facing > 0.0 {
        light += frame.light_color * facing * sun_visibility(in.position, normal)
            * hill_light(in.position, in.grid);
    }
    color *= 1.0 - 0.28 * frame.rain; // wet ground is darker
    return vec4f(add_haze(color * light, in.position), 1.0);
}
