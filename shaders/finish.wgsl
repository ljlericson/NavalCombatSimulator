// Turns light without an upper limit into colours for the screen.

@group(1) @binding(0)
var picture: texture_2d<f32>;
@group(1) @binding(1)
var picture_sampler: sampler;
@group(2) @binding(0)
var glare: texture_2d<f32>;
@group(2) @binding(1)
var glare_sampler: sampler;

// Up to here, colours stay as they are. Everything brighter shares the rest.
const LINEAR = 0.36;
const GLARE = 0.045;

@vertex
fn vs_main(@builtin(vertex_index) index: u32) -> ScreenVertex {
    return screen_triangle(index);
}

@fragment
fn fs_main(in: ScreenVertex) -> @location(0) vec4f {
    let uv = uv_of(in.ndc);
    var color = textureLoad(picture, vec2i(in.position.xy), 0).rgb;
    color += textureSampleLevel(glare, glare_sampler, uv, 0.0).rgb * GLARE;
    color = max(color, vec3f(0.0)) * frame.exposure;

    // A little more contrast than reality has.
    color *= mix(vec3f(1.0), smoothstep(vec3f(-0.12), vec3f(0.5), color), 0.2 * (1.0 - frame.night));
    let above = max(color - LINEAR, vec3f(0.0));
    let room = 1.0 - LINEAR;
    color = min(color, vec3f(LINEAR)) + room * (1.0 - exp(-above / room));

    // Eyes hardly see colours in the dark.
    let grey = dot(color, vec3f(0.2126, 0.7152, 0.0722));
    let dim = frame.night * 0.25 * (1.0 - smoothstep(0.05, 0.35, grey));
    color = mix(color, grey * vec3f(0.82, 0.96, 1.22), dim);

    // A little noise hides the steps between similar colours.
    let noise = fract(52.9829189 * fract(dot(in.position.xy, vec2f(0.06711056, 0.00583715)))) - 0.5;
    color += noise / 255.0 * sqrt(max(color, vec3f(0.0004))) * 2.0;
    return vec4f(color, 1.0);
}
