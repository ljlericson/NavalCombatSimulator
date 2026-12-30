// Smooths the sun rays while adding them to the picture.

@group(1) @binding(0)
var rays: texture_2d<f32>;
@group(1) @binding(1)
var rays_sampler: sampler;

@vertex
fn vs_main(@builtin(vertex_index) index: u32) -> ScreenVertex {
    return screen_triangle(index);
}

@fragment
fn fs_main(in: ScreenVertex) -> @location(0) vec4f {
    let texel = 1.0 / vec2f(textureDimensions(rays));
    let uv = uv_of(in.ndc);
    var total = vec3f(0.0);
    for (var y = -1; y <= 1; y++) {
        for (var x = -1; x <= 1; x++) {
            let at = uv + vec2f(f32(x), f32(y)) * texel * 1.4;
            total += textureSampleLevel(rays, rays_sampler, at, 0.0).rgb;
        }
    }
    return vec4f(total / 9.0, 0.0);
}
