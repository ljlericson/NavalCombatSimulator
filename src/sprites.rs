//! Pictures of billowing smoke, made when the game starts. Each one is a heap of
//! soft balls that is pulled about by eddies: that gives bumps with creases in
//! between, which is what makes smoke look like smoke once light falls on it.

use glam::{Vec2, Vec3};

use crate::combat::random::Random;
use crate::texture::Texture;

/// Pictures along each side of the texture. Must match effects.wgsl.
const PICTURES: usize = 4;
const PIXELS: usize = 160;
const BALLS: usize = 46;

struct Ball {
    center: Vec3,
    radius: f32,
}

/// Red and green hold which way the surface faces, blue how thick the smoke is,
/// and alpha how much light gets into the creases.
pub fn billows(device: &wgpu::Device, queue: &wgpu::Queue) -> Texture {
    let side = PICTURES * PIXELS;
    let mut pixels = vec![0u8; side * side * 4];
    let mut random = Random::new(1234);
    for picture in 0..PICTURES * PICTURES {
        let balls = heap(&mut random);
        let corner = Vec2::new((picture % PICTURES) as f32, (picture / PICTURES) as f32);
        for y in 0..PIXELS {
            for x in 0..PIXELS {
                let at = (Vec2::new(x as f32, y as f32) + 0.5) / PIXELS as f32 * 2.0 - 1.0;
                let at_pixel = corner * PIXELS as f32 + Vec2::new(x as f32, y as f32);
                let index = (at_pixel.y as usize * side + at_pixel.x as usize) * 4;
                pixels[index..index + 4].copy_from_slice(&shade(&balls, at, picture as u32 * 1000));
            }
        }
    }
    Texture::numbers(device, queue, &pixels, side as u32)
}

/// A large ball in the middle, with smaller and smaller ones around it.
fn heap(random: &mut Random) -> Vec<Ball> {
    let mut balls = vec![Ball {
        center: Vec3::ZERO,
        radius: 0.55,
    }];
    for i in 0..BALLS {
        let small = i as f32 / BALLS as f32;
        let radius = (0.34 - 0.16 * small + 0.05 * random.spread()).max(0.12);
        let way = Vec3::new(random.spread(), random.spread(), random.spread());
        let distance = random.range(0.25, 0.86 - radius);
        balls.push(Ball {
            center: way.normalize_or(Vec3::Z) * distance,
            radius,
        });
    }
    balls
}

/// Random numbers from 0 to 1 that change smoothly from place to place.
fn noise(at: Vec2, seed: u32) -> f32 {
    let corner = |x: f32, y: f32| {
        let mix = (x as i32 as u32).wrapping_mul(374_761_393)
            ^ (y as i32 as u32).wrapping_mul(668_265_263)
            ^ seed.wrapping_mul(2_147_483_647);
        let mix = (mix ^ (mix >> 13)).wrapping_mul(1_274_126_177);
        ((mix ^ (mix >> 16)) & 0xffff) as f32 / 65535.0
    };
    let cell = at.floor();
    let t = at - cell;
    let t = t * t * (3.0 - 2.0 * t);
    let row = |y: f32| corner(cell.x, y) + (corner(cell.x + 1.0, y) - corner(cell.x, y)) * t.x;
    row(cell.y) + (row(cell.y + 1.0) - row(cell.y)) * t.y
}

/// The same with finer and finer detail, around 0.
fn turbulence(at: Vec2, seed: u32) -> f32 {
    (0..4)
        .map(|octave| {
            let scale = (1 << octave) as f32;
            (noise(at * scale + 31.0, seed + octave) - 0.5) / scale
        })
        .sum()
}

fn shade(balls: &[Ball], at: Vec2, seed: u32) -> [u8; 4] {
    // Eddies pull the balls apart, so that nobody can tell that they are round.
    let eddy = Vec2::new(turbulence(at * 3.0, seed), turbulence(at * 3.0, seed + 100));
    let bent = at + eddy * 0.42;
    let mut thickness = 0.0;
    let (mut top, mut second) = (-1.0f32, -1.0f32);
    let mut facing = Vec2::ZERO;
    let mut weights = 0.0;
    for ball in balls {
        let off = bent - ball.center.truncate();
        let inside = 1.0 - off.length_squared() / (ball.radius * ball.radius);
        if inside <= 0.0 {
            continue;
        }
        // Thins out towards the edge faster than a ball would.
        thickness += inside * inside * ball.radius;
        let height = ball.center.z + inside.sqrt() * ball.radius;
        if height > top {
            (second, top) = (top, height);
        } else {
            second = second.max(height);
        }
        // Mostly the ball in front, but without a line between two of them.
        let weight = (height * 7.0).exp() * inside;
        facing += off / ball.radius * weight;
        weights += weight;
    }
    if weights > 0.0 {
        facing /= weights;
    }
    // The heap as a whole is round as well, and its surface is ragged.
    let ragged = Vec2::new(
        turbulence(at * 9.0, seed + 200),
        turbulence(at * 9.0, seed + 300),
    );
    let facing = facing * 0.6 + at * 0.35 + ragged * 0.5;
    let crease = ((top - second) * 3.0).clamp(0.0, 1.0);
    let open = 0.72 + 0.12 * crease + 0.16 * top.clamp(0.0, 1.0);
    let wisps = 1.0 + turbulence(at * 6.0, seed + 400) * 1.3;
    let dense = 1.0 - (-thickness * 2.4 * wisps.max(0.0)).exp();
    // Never reaches the edge of the picture.
    let margin = ((0.98 - at.length()) * 4.0).clamp(0.0, 1.0);
    let byte = |value: f32| (value.clamp(0.0, 1.0) * 255.0).round() as u8;
    [
        byte(facing.x * 0.5 + 0.5),
        byte(facing.y * 0.5 + 0.5),
        byte(dense * margin),
        byte(open),
    ]
}
