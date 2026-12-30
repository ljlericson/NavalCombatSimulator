// Brings the finished picture to the window. Smooths jagged edges on the way:
// where brightness jumps, it mixes colours along the edge (FXAA by Timothy
// Lottes, much simplified).

@group(1) @binding(0)
var picture: texture_2d<f32>;
@group(1) @binding(1)
var picture_sampler: sampler;

// How large a jump has to be.
const JUMP = 0.055;
const LONGEST = 8.0;

@vertex
fn vs_main(@builtin(vertex_index) index: u32) -> ScreenVertex {
    return screen_triangle(index);
}

fn look(uv: vec2f) -> vec3f {
    return textureSampleLevel(picture, picture_sampler, uv, 0.0).rgb;
}

// About as bright as it looks to the eye.
fn brightness(color: vec3f) -> f32 {
    return sqrt(dot(color, vec3f(0.299, 0.587, 0.114)));
}

@fragment
fn fs_copy(in: ScreenVertex) -> @location(0) vec4f {
    return vec4f(look(uv_of(in.ndc)), 1.0);
}

@fragment
fn fs_main(in: ScreenVertex) -> @location(0) vec4f {
    let texel = 1.0 / vec2f(textureDimensions(picture));
    let uv = uv_of(in.ndc);
    let middle = look(uv);
    let m = brightness(middle);
    let nw = brightness(look(uv + vec2f(-0.75, -0.75) * texel));
    let ne = brightness(look(uv + vec2f(0.75, -0.75) * texel));
    let sw = brightness(look(uv + vec2f(-0.75, 0.75) * texel));
    let se = brightness(look(uv + vec2f(0.75, 0.75) * texel));
    let darkest = min(m, min(min(nw, ne), min(sw, se)));
    let brightest = max(m, max(max(nw, ne), max(sw, se)));
    if brightest - darkest < max(JUMP, brightest * 0.12) {
        return vec4f(middle, 1.0);
    }
    var along = vec2f(-((nw + ne) - (sw + se)), (nw + sw) - (ne + se));
    let small = max((nw + ne + sw + se) * 0.03125, 0.0078125);
    along = clamp(along / (min(abs(along.x), abs(along.y)) + small), vec2f(-LONGEST), vec2f(LONGEST)) * texel;
    let near = (look(uv - along / 6.0) + look(uv + along / 6.0)) * 0.5;
    let wide = near * 0.5 + (look(uv - along * 0.5) + look(uv + along * 0.5)) * 0.25;
    let w = brightness(wide);
    return vec4f(select(wide, near, w < darkest || w > brightest), 1.0);
}
