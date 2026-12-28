// A line around the white area of the mask.

@group(1) @binding(0)
var mask: texture_2d<f32>;

const COLOR = vec3f(1.0, 0.72, 0.18);
// In pixels.
const WIDTH = 2.5;

@vertex
fn vs_main(@builtin(vertex_index) index: u32) -> ScreenVertex {
    return screen_triangle(index);
}

@fragment
fn fs_main(in: ScreenVertex) -> @location(0) vec4f {
    let pixel = vec2i(in.position.xy);
    if textureLoad(mask, pixel, 0).r > 0.5 {
        discard;
    }
    // Reads outside the picture give 0 or the nearest pixel; both are fine.
    var nearest = 100.0;
    for (var y = -3; y <= 3; y++) {
        for (var x = -3; x <= 3; x++) {
            if textureLoad(mask, pixel + vec2i(x, y), 0).r > 0.5 {
                nearest = min(nearest, length(vec2f(f32(x), f32(y))));
            }
        }
    }
    let opacity = saturate(WIDTH + 0.5 - nearest);
    return vec4f(COLOR * opacity, opacity);
}
