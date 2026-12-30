// The glare around bright things: the picture is made smaller again and again,
// and all sizes are added up on the way back.

@group(1) @binding(0)
var picture: texture_2d<f32>;
@group(1) @binding(1)
var picture_sampler: sampler;

@vertex
fn vs_main(@builtin(vertex_index) index: u32) -> ScreenVertex {
    return screen_triangle(index);
}

fn look(uv: vec2f) -> vec3f {
    // Single pixels that are far too bright would flicker.
    return min(textureSampleLevel(picture, picture_sampler, uv, 0.0).rgb, vec3f(24.0));
}

@fragment
fn fs_shrink(in: ScreenVertex) -> @location(0) vec4f {
    let texel = 1.0 / vec2f(textureDimensions(picture));
    let uv = uv_of(in.ndc);
    var total = look(uv) * 0.125;
    for (var i = 0; i < 4; i++) {
        let side = vec2f(f32(i & 1), f32(i >> 1)) * 2.0 - 1.0;
        total += look(uv + side * texel) * 0.125;
        total += look(uv + side * texel * 2.0) * 0.03125;
        let straight = select(vec2f(0.0, side.x), vec2f(side.x, 0.0), i > 1);
        total += look(uv + straight * texel * 2.0) * 0.0625;
    }
    return vec4f(total, 1.0);
}

@fragment
fn fs_grow(in: ScreenVertex) -> @location(0) vec4f {
    let texel = 1.0 / vec2f(textureDimensions(picture));
    let uv = uv_of(in.ndc);
    var total = look(uv) * 4.0;
    for (var i = 0; i < 4; i++) {
        let side = vec2f(f32(i & 1), f32(i >> 1)) * 2.0 - 1.0;
        total += look(uv + side * texel);
        let straight = select(vec2f(0.0, side.x), vec2f(side.x, 0.0), i > 1);
        total += look(uv + straight * texel) * 2.0;
    }
    // Added to the next larger one.
    return vec4f(total / 16.0 * 0.85, 1.0);
}
