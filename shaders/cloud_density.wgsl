// The shape of the clouds, shared by their drawing and their shadows. Needs
// common.wgsl.

@group(1) @binding(0)
var shape_noise: texture_3d<f32>;
@group(1) @binding(1)
var detail_noise: texture_3d<f32>;
@group(1) @binding(2)
var noise_sampler: sampler;

// Lengths are in multiples of the layer's thickness, so any scene scale works.
const SHAPE_TILE = 4.5;
const DETAIL_TILE = 0.5;
const WEATHER_TILE = 23.0;
const WIND = vec3f(0.02, 0.0, 0.008); // per second

// How much light a full-density cloud blocks per layer thickness.
const EXTINCTION = 28.0;

fn thickness() -> f32 {
    return frame.cloud_top - frame.cloud_bottom;
}

// 0 at the bottom of the layer, 1 at the top.
fn layer_height(position: vec3f) -> f32 {
    return (position.y - frame.cloud_bottom) / thickness();
}

// Cloud density in 0..1. Skipping the detail is cheaper and slightly thicker.
fn density(position: vec3f, detailed: bool) -> f32 {
    let height = layer_height(position);
    if height <= 0.0 || height >= 1.0 {
        return 0.0;
    }
    let p = position / thickness() + WIND * frame.time;

    let weather_uv = vec3f(p.x, 0.0, p.z) / WEATHER_TILE;
    let weather = textureSampleLevel(shape_noise, noise_sampler, weather_uv, 0.0).g;
    let coverage = saturate(frame.cloud_coverage + (weather - 0.5) * 1.6);

    // Flat bottoms and rounded tops, which reach higher where there is more cloud.
    let top = mix(0.35, 1.0, coverage);
    let profile = smoothstep(0.0, 0.12, height) * (1.0 - smoothstep(top * 0.4, top, height));

    let shape = textureSampleLevel(shape_noise, noise_sampler, p / SHAPE_TILE, 0.0).r;
    let threshold = 1.0 - coverage * profile;
    var result = saturate((shape - threshold) / max(1.0 - threshold, 0.001)) * profile;
    if detailed && result > 0.0 {
        let detail = textureSampleLevel(detail_noise, noise_sampler, p / DETAIL_TILE, 0.0).r;
        // Only thin parts are eroded; the core stays solid.
        let erosion = (1.0 - detail) * 0.75 * (1.0 - result);
        result = saturate((result - erosion) / (1.0 - erosion));
    }
    return result;
}
