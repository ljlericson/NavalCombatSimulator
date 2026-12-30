// One puff of smoke, spray or fire. Shared by its drawing and its shadow. Needs
// common.wgsl.

// Must match `Puff` in effects_renderer.rs.
struct Puff {
    // Position, and radius in metres.
    @location(0) place: vec4f,
    // Linear RGB, and how much light it blocks right through the middle: 1 leaves
    // a third.
    @location(1) color: vec4f,
    // Half of the extra length, and the heat.
    @location(2) stretch: vec4f,
    // Something random, how much of its life is over from 0 to 1, and its age in
    // seconds.
    @location(3) kind: vec3f,
}

fn quad_corner(index: u32) -> vec2f {
    var corners = array<vec2f, 6>(
        vec2f(-1.0, -1.0), vec2f(1.0, -1.0), vec2f(-1.0, 1.0),
        vec2f(-1.0, 1.0), vec2f(1.0, -1.0), vec2f(1.0, 1.0),
    );
    return corners[index];
}
