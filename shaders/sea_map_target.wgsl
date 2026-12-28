// For everything that is drawn into the sea map: height maps of the water around
// the camera, seen from above. Read by sea_map.wgsl. Needs common.wgsl.
//
// What goes into each channel:
// red:   metres that the water is raised, added up
// green: 1 where a hull keeps the water out
// blue:  how much small waves are smoothed out, added up
// alpha: foam, the most of all

struct Layer {
    // The middle in the world, x and z.
    center: vec2f,
    half_size: f32,
    // Metres per pixel.
    texel: f32,
}

@group(1) @binding(0)
var<uniform> layer: Layer;

fn on_layer(place: vec2f) -> vec4f {
    let at = (place - layer.center) / layer.half_size;
    return vec4f(at.x, -at.y, 0.0, 1.0);
}

// Metres that the bow of a ship piles up in front of itself.
fn bow_wave(speed: f32, half_beam: f32) -> f32 {
    return min(0.11 * speed * speed / 9.81, half_beam * 0.27);
}

// Two triangles.
fn corner_of(index: u32) -> vec2f {
    var corners = array<vec2f, 6>(
        vec2f(-1.0, -1.0), vec2f(1.0, -1.0), vec2f(-1.0, 1.0),
        vec2f(-1.0, 1.0), vec2f(1.0, -1.0), vec2f(1.0, 1.0),
    );
    return corners[index];
}
