// The background: a fixed vertical gradient and the sun, drawn wherever no
// model is. Clouds are blended over it later, so they can hide the sun.

// Radius in radians. About three times the real sun, which looks tiny on screen.
const SUN_RADIUS = 0.014;

@vertex
fn vs_main(@builtin(vertex_index) index: u32) -> ScreenVertex {
    return screen_triangle(index);
}

@fragment
fn fs_main(in: ScreenVertex) -> @location(0) vec4f {
    let direction = normalize(camera_to_pixel(in.ndc, 1.0));
    // For small angles, the distance between two directions is the angle.
    let angle = length(direction - frame.sun_direction);
    let edge = fwidth(angle);
    let disc = 1.0 - smoothstep(SUN_RADIUS - edge, SUN_RADIUS + edge, angle);
    let glow = 0.5 * exp(-angle * 14.0) + 0.18 * exp(-angle * 3.5);
    return vec4f(sky_color(direction) + SUN_COLOR * (disc * 3.0 + glow), 1.0);
}
