// Darkens corners and creases, where less of the sky can be seen. Works from the
// depth buffer, before the sea is drawn.

// Metres around each place that are looked at, and the most pixels.
const RADIUS = 5.0;
const MOST_PIXELS = 60.0;
const SAMPLES = 14;
// Beyond this it could not be seen anyway.
const FURTHEST = 2500.0;
const STRENGTH = 0.8;

@vertex
fn vs_main(@builtin(vertex_index) index: u32) -> ScreenVertex {
    return screen_triangle(index);
}

fn place_at(ndc: vec2f) -> vec3f {
    let depth = depth_at(ndc);
    return select(camera_to_pixel(ndc, max(depth, 1e-7)), vec3f(1e6), depth <= 0.0);
}

fn jitter(pixel: vec2f) -> f32 {
    return fract(52.9829189 * fract(dot(pixel, vec2f(0.06711056, 0.00583715))));
}

// The nearer of two neighbours belongs to the same surface.
fn shorter(a: vec3f, b: vec3f) -> vec3f {
    return select(b, a, dot(a, a) < dot(b, b));
}

@fragment
fn fs_main(in: ScreenVertex) -> @location(0) vec4f {
    let depth = depth_at(in.ndc);
    if depth <= 0.0 {
        return vec4f(1.0);
    }
    let here = camera_to_pixel(in.ndc, depth);
    let away = length(here);
    if away > FURTHEST || here.y + frame.camera_position.y < -1.0 {
        return vec4f(1.0);
    }
    let texel = 2.0 / vec2f(textureDimensions(scene_depth));
    let x = vec2f(texel.x, 0.0);
    let y = vec2f(0.0, texel.y);
    let right = shorter(place_at(in.ndc + x) - here, here - place_at(in.ndc - x));
    let up = shorter(place_at(in.ndc + y) - here, here - place_at(in.ndc - y));
    let normal = normalize(cross(right, up));

    let reach = min(RADIUS / away * frame.offset_to_clip[1][1], MOST_PIXELS * texel.y);
    if reach < texel.y * 1.5 {
        return vec4f(1.0);
    }
    let aspect = frame.screen_size.y / frame.screen_size.x;
    let turn = jitter(in.position.xy) * 6.2831853;
    var hidden = 0.0;
    for (var i = 0; i < SAMPLES; i++) {
        let far = sqrt((f32(i) + 0.5) / f32(SAMPLES));
        let around = f32(i) * 2.3999632 + turn;
        let ndc = in.ndc + vec2f(cos(around) * aspect, sin(around)) * reach * far;
        let way = place_at(ndc) - here;
        let distance = length(way);
        let rise = dot(way / max(distance, 1e-3), normal);
        let near = 1.0 - smoothstep(RADIUS * 0.6, RADIUS * 1.6, distance);
        hidden += max(rise - 0.12, 0.0) * near;
    }
    let open = 1.0 - saturate(hidden / f32(SAMPLES) * 2.2) * STRENGTH;
    return vec4f(mix(open, 1.0, smoothstep(FURTHEST * 0.5, FURTHEST, away)));
}
