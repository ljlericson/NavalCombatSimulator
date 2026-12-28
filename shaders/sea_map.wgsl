// How ships and explosions change the water: reads the maps that are drawn with
// sea_map_target.wgsl. Needs common.wgsl.

const LAYERS = 3;

struct SeaMap {
    // Centre in the world, half the size, metres per pixel. The finest first.
    layers: array<vec4f, LAYERS>,
}

@group(3) @binding(0)
var<uniform> sea_layers: SeaMap;
@group(3) @binding(1)
var sea_map: texture_2d_array<f32>;
@group(3) @binding(2)
var sea_map_sampler: sampler;

// Raised, kept out, calmed and foam: see sea_map_target.wgsl. `footprint` is the
// size of a pixel on the water.
fn stirred(place: vec2f, footprint: f32) -> vec4f {
    var found = vec4f(0.0);
    var left = 1.0;
    for (var i = 0; i < LAYERS; i++) {
        let map = sea_layers.layers[i];
        if i < LAYERS - 1 && footprint > map.w * 5.0 {
            continue; // finer than the screen, it would only flicker
        }
        let at = (place - map.xy) / map.z;
        let inside = 1.0 - smoothstep(0.85, 0.97, max(abs(at.x), abs(at.y)));
        if inside <= 0.0 {
            continue;
        }
        let uv = at * 0.5 + 0.5;
        found += textureSampleLevel(sea_map, sea_map_sampler, uv, i, 0.0) * inside * left;
        left *= 1.0 - inside;
        if left <= 0.0 {
            break;
        }
    }
    return found;
}

// How the raised water slopes, without the edges of hulls.
fn stirred_slope(place: vec2f, footprint: f32) -> vec2f {
    var step = max(sea_layers.layers[0].w, footprint * 0.6);
    let away = max(abs(place - sea_layers.layers[0].xy).x, abs(place - sea_layers.layers[0].xy).y);
    if away > sea_layers.layers[0].z * 0.9 {
        step = max(step, sea_layers.layers[1].w);
    }
    let x = vec2f(step, 0.0);
    let y = vec2f(0.0, step);
    return vec2f(
        stirred(place + x, footprint).r - stirred(place - x, footprint).r,
        stirred(place + y, footprint).r - stirred(place - y, footprint).r,
    ) / (2.0 * step);
}
