// Lines painted on the sea: where ships are going, and the edges of areas. Drawn
// over the finished water, but behind everything that rises from it.

// Must match `NEAR` in camera.rs.
const NEAR = 0.5;
// Metres that a line is wide, and half its width on the screen in pixels: never
// so thin that it can't be seen, nor so thick that it hides the sea.
const WIDTH = 6.0;
const THINNEST = 2.1;
const THICKEST = 6.5;
// Pixels from one dash to the next, before they are rounded to a power of two of
// this many metres. That way they stay in place while the camera moves.
const SPACING = 26.0;
const STEP = 8.0;
// Half the length of a dash, as a share of the way to the next.
const DASH = 0.17;

// Must match `Piece` in sea_lines.rs.
struct Piece {
    // Both ends on the sea, x and z.
    @location(0) ends: vec4f,
    // Linear RGB and opacity.
    @location(1) color: vec4f,
    // Metres to the end of the whole line, at both ends of this piece.
    @location(2) left: vec2f,
    // 1 for dashes, 0 for a solid line.
    @location(3) dashed: f32,
}

struct VertexOutput {
    @builtin(position) clip_position: vec4f,
    @location(0) color: vec4f,
    @location(1) left: f32,
    // -1 to 1 across the line, and half its width in pixels.
    @location(2) across: f32,
    @location(3) half_width: f32,
    @location(4) @interpolate(flat) dashed: f32,
    @location(5) world: vec2f,
}

fn on_sea(place: vec2f) -> vec4f {
    return to_clip(vec3f(place.x, 0.0, place.y));
}

@vertex
fn vs_main(@builtin(vertex_index) index: u32, piece: Piece) -> VertexOutput {
    var corners = array<vec2f, 6>(
        vec2f(0.0, -1.0), vec2f(1.0, -1.0), vec2f(0.0, 1.0),
        vec2f(0.0, 1.0), vec2f(1.0, -1.0), vec2f(1.0, 1.0),
    );
    let corner = corners[index];

    var out: VertexOutput;
    var first = 0.0;
    var last = 1.0;
    let a = on_sea(piece.ends.xy).w;
    let b = on_sea(piece.ends.zw).w;
    if a < NEAR && b < NEAR {
        out.clip_position = vec4f(0.0, 0.0, -1.0, 1.0); // out of sight
        return out;
    }
    // Cut off what is behind the camera.
    if a < NEAR {
        first = (NEAR - a) / (b - a);
    } else if b < NEAR {
        last = (NEAR - a) / (b - a);
    }
    let start = mix(piece.ends.xy, piece.ends.zw, first);
    let end = mix(piece.ends.xy, piece.ends.zw, last);
    let share = mix(first, last, corner.x);
    let place = mix(start, end, corner.x);

    let clip = on_sea(place);
    let clip_start = on_sea(start);
    let clip_end = on_sea(end);
    let half_screen = frame.screen_size * 0.5;
    let way = (clip_end.xy / clip_end.w - clip_start.xy / clip_start.w) * half_screen;
    let along = select(vec2f(1.0, 0.0), normalize(way), length(way) > 1e-4);
    let across = vec2f(-along.y, along.x);

    // As wide as it looks from here when it lies flat on the water.
    let side = normalize(vec2f(-(end - start).y, (end - start).x) + vec2f(1e-6, 0.0)) * WIDTH * 0.5;
    let edge = on_sea(place + side);
    let flat_width = length((edge.xy / max(edge.w, NEAR) - clip.xy / clip.w) * half_screen);
    let half_width = clamp(flat_width, THINNEST, THICKEST);

    // One more pixel for the soft edge.
    let offset = across * corner.y * (half_width + 1.0) / half_screen;
    out.clip_position = vec4f(clip.xy + offset * clip.w, clip.zw);
    out.color = piece.color;
    out.left = mix(piece.left.x, piece.left.y, share);
    out.across = corner.y * (half_width + 1.0) / half_width;
    out.half_width = half_width;
    out.dashed = piece.dashed;
    out.world = place;
    return out;
}

// How much of this pixel a dash covers, if they are this many metres apart.
// `half_width` is in pixels. Returns that, and whether the dash is an odd one.
fn dash(left: f32, spacing: f32, metres: f32, across: f32, half_width: f32) -> vec2f {
    let number = round(left / spacing);
    let off = abs(left - number * spacing) / metres;
    let straight = max(spacing / metres * DASH - half_width * 0.5, 0.0);
    let distance = length(vec2f(max(off - straight, 0.0), across));
    let cover = saturate(half_width - distance + 0.5);
    return vec2f(cover, abs(number) % 2.0);
}

@fragment
fn fs_main(in: VertexOutput) -> @location(0) vec4f {
    // Metres along the line for one pixel. Before anything is discarded, or
    // there would be no neighbours to compare with.
    let metres = max(length(vec2f(dpdx(in.left), dpdy(in.left))), 1e-4);
    // Closer is a larger depth.
    let depth = textureLoad(scene_depth, vec2i(in.clip_position.xy), 0);
    if in.clip_position.z < depth {
        discard;
    }
    // The line is thicker than it would be on the water, so that its edge could
    // still cover the side of a ship right behind it.
    if depth > 0.0 && frame.camera_position.y > 0.0 {
        let at = in.clip_position.xy / frame.screen_size;
        let ndc = vec2f(at.x * 2.0 - 1.0, 1.0 - at.y * 2.0);
        if frame.camera_position.y + camera_to_pixel(ndc, depth).y > 0.0 {
            discard;
        }
    }
    let across = abs(in.across) * in.half_width;
    var cover = saturate(in.half_width - across + 0.5);
    if in.dashed > 0.5 {
        // Further away, every other dash fades until the rest are far enough apart.
        let level = max(log2(SPACING * metres / STEP), 0.0);
        let spacing = STEP * exp2(floor(level));
        let marks = dash(in.left, spacing, metres, across, in.half_width);
        let fading = 1.0 - smoothstep(0.55, 1.0, fract(level));
        cover = marks.x * select(1.0, fading, marks.y > 0.5);
    }

    let to_camera = vec3f(in.world.x, 0.0, in.world.y) - frame.camera_position;
    let distance = length(to_camera);
    // Never quite lost in the haze, because the player has to find them.
    var opacity = in.color.a * cover * (1.0 - 0.6 * haze_amount(distance));
    if frame.camera_position.y < 0.0 {
        opacity *= 0.7 * exp(-distance * 0.002);
    }
    return vec4f(in.color.rgb, 1.0) * opacity; // premultiplied
}
