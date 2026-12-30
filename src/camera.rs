//! A free-flying camera: WASD to move, Shift to go faster, hold the right mouse
//! button to look around.

use std::{f32::consts::FRAC_PI_2, time::Duration};

use glam::{
    Mat4, Vec2, Vec3,
    camera::rh::{proj::directx::perspective_infinite_reverse, view::look_at_mat4},
};
use winit::keyboard::KeyCode;

use crate::data::CameraStart;

/// Field of view across the narrower side of the window.
const FOV: f32 = 45.0 * std::f32::consts::PI / 180.0;
/// Nothing closer than this is drawn.
const NEAR: f32 = 0.5;
/// Radians per unit of mouse movement.
const LOOK_SENSITIVITY: f32 = 0.003;
/// Stop just short of straight up/down, where the view direction meets the up axis.
const MAX_PITCH: f32 = FRAC_PI_2 - 0.01;
/// How much faster the camera moves while Shift is held.
const FAST: f32 = 8.0;

pub struct Camera {
    pub position: Vec3,
    /// Metres per second.
    pub speed: f32,
    /// Radians. 0 looks north, along -Z. Positive turns right.
    yaw: f32,
    /// Radians. 0 is level, positive looks up.
    pitch: f32,
    keys: Keys,
}

#[derive(Default)]
struct Keys {
    forward: bool,
    back: bool,
    left: bool,
    right: bool,
    fast: bool,
}

impl Camera {
    pub fn new() -> Self {
        Self {
            position: Vec3::new(0.0, 60.0, 400.0),
            speed: 80.0,
            yaw: 0.0,
            pitch: 0.0,
            keys: Keys::default(),
        }
    }

    pub fn place(&mut self, start: &CameraStart) {
        self.position = Vec3::from(start.position);
        self.yaw = start.heading.to_radians();
        self.pitch = start.pitch.to_radians().clamp(-MAX_PITCH, MAX_PITCH);
    }

    /// The opposite of `place`.
    pub fn placement(&self) -> CameraStart {
        CameraStart {
            position: self.position.to_array(),
            heading: self.yaw.to_degrees().rem_euclid(360.0),
            pitch: self.pitch.to_degrees(),
        }
    }

    /// Look at a ship from its side.
    pub fn visit(&mut self, target: Vec2, distance: f32) {
        self.place(&CameraStart {
            position: [
                target.x + distance * 0.6,
                distance * 0.3,
                target.y + distance * 0.8,
            ],
            heading: -36.87,
            pitch: -14.0,
        });
    }

    /// The same for something this many metres below the surface.
    pub fn dive_to(&mut self, target: Vec2, depth: f32) {
        self.visit(target, 170.0);
        self.position.y -= depth;
    }

    /// Stay this far from something, with it in the middle of the view.
    pub fn orbit(&mut self, target: Vec3, distance: f32) {
        self.position = target - self.forward() * distance;
    }

    /// The spot on the sea in the middle of the view, or one some way ahead if
    /// the camera isn't looking down at the sea.
    pub fn sea_in_view(&self) -> Vec2 {
        const FURTHEST: f32 = 5000.0;
        let forward = self.forward();
        let level = Vec2::new(self.yaw.sin(), -self.yaw.cos());
        let distance = if self.position.y > 0.0 && forward.y < -0.01 {
            (self.position.y / -forward.y * self.pitch.cos()).min(FURTHEST)
        } else {
            1000.0
        };
        Vec2::new(self.position.x, self.position.z) + level * distance
    }

    pub fn key(&mut self, code: KeyCode, pressed: bool) {
        match code {
            KeyCode::KeyW => self.keys.forward = pressed,
            KeyCode::KeyS => self.keys.back = pressed,
            KeyCode::KeyA => self.keys.left = pressed,
            KeyCode::KeyD => self.keys.right = pressed,
            KeyCode::ShiftLeft => self.keys.fast = pressed,
            _ => {}
        }
    }

    /// Key releases are not reported while the window is unfocused.
    pub fn release_keys(&mut self) {
        self.keys = Keys::default();
    }

    /// Turn by a mouse movement (positive is right and down).
    pub fn look(&mut self, dx: f32, dy: f32) {
        self.yaw += dx * LOOK_SENSITIVITY;
        self.pitch = (self.pitch - dy * LOOK_SENSITIVITY).clamp(-MAX_PITCH, MAX_PITCH);
    }

    /// Move according to the held keys.
    pub fn update(&mut self, elapsed: Duration) {
        let axis = |positive, negative| f32::from(positive) - f32::from(negative);
        let forward = self.forward();
        let right = forward.cross(Vec3::Y).normalize();
        let direction = forward * axis(self.keys.forward, self.keys.back)
            + right * axis(self.keys.right, self.keys.left);
        let speed = self.speed * if self.keys.fast { FAST } else { 1.0 };
        // Cap the step so a long stall doesn't fling the camera away.
        let seconds = elapsed.as_secs_f32().min(0.1);
        self.position += direction.normalize_or_zero() * speed * seconds;
    }

    /// World space to clip space. Good enough to work out what is in view. What is
    /// drawn needs `offset_to_clip`.
    pub fn view_proj(&self, aspect: f32) -> Mat4 {
        self.offset_to_clip(aspect) * Mat4::from_translation(-self.position)
    }

    /// Space relative to the camera's position to clip space. World coordinates
    /// have too few digits far away from the origin: with them in the matrix,
    /// things would jump about by several pixels.
    pub fn offset_to_clip(&self, aspect: f32) -> Mat4 {
        self.projection(aspect) * look_at_mat4(Vec3::ZERO, self.forward(), Vec3::Y)
    }

    /// The opposite of `offset_to_clip`.
    pub fn clip_to_offset(&self, aspect: f32) -> Mat4 {
        self.offset_to_clip(aspect).inverse()
    }

    /// Depth is 1 up close and falls to 0 at infinity. Floating point numbers
    /// are finest near 0, which makes up for how perspective squeezes the
    /// distance: things kilometres away still sort correctly.
    fn projection(&self, aspect: f32) -> Mat4 {
        // Tall windows get a larger vertical angle so the sides aren't cut off.
        let fov_y = 2.0 * ((FOV * 0.5).tan() / aspect.min(1.0)).atan();
        // glam's "directx" projection is Y-up with 0..1 depth, which is also wgpu's convention.
        perspective_infinite_reverse(fov_y, aspect, NEAR)
    }

    pub fn forward(&self) -> Vec3 {
        let (yaw_sin, yaw_cos) = self.yaw.sin_cos();
        let (pitch_sin, pitch_cos) = self.pitch.sin_cos();
        Vec3::new(yaw_sin * pitch_cos, pitch_sin, -yaw_cos * pitch_cos)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Pixels between where a point near the camera is drawn and where it
    /// belongs, at most, while the camera glides along with it.
    fn worst_error(center: Vec2) -> f64 {
        const HEIGHT: f64 = 1080.0;
        let mut camera = Camera::new();
        let mut worst = 0.0f64;
        for step in 0..400 {
            let t = step as f32 / 144.0;
            camera.position = Vec3::new(center.x + t * 0.3, 9.0, center.y - t * 10.0);
            camera.yaw = 0.7 + t * 0.01;
            camera.pitch = 0.05;
            let forward = camera.forward();
            let point = camera.position + forward * 60.0 + Vec3::new(8.0, 6.0, 5.0);
            // As `to_clip` does it in common.wgsl.
            let offset = point - camera.position;
            let drawn = camera.offset_to_clip(1.6).project_point3(offset);
            let drawn = drawn.truncate().as_dvec2();

            // The same with twice the digits.
            let (sin, cos) = (camera.yaw as f64).sin_cos();
            let (up, along) = (camera.pitch as f64).sin_cos();
            let forward = glam::DVec3::new(sin * along, up, -cos * along);
            let right = forward.cross(glam::DVec3::Y).normalize();
            let offset = point.as_dvec3() - camera.position.as_dvec3();
            let scale = 1.0 / ((FOV as f64) * 0.5).tan() / offset.dot(forward);
            let x = offset.dot(right) * scale / 1.6;
            let y = offset.dot(right.cross(forward)) * scale;
            let error = (drawn - glam::DVec2::new(x, y)) * glam::DVec2::new(1.6, 1.0);
            worst = worst.max(error.length() * HEIGHT * 0.5);
        }
        worst
    }

    #[test]
    fn things_dont_jump_about_far_from_the_middle_of_the_world() {
        let near = worst_error(Vec2::new(100.0, 100.0));
        let far = worst_error(Vec2::new(-49_000.0, 49_000.0));
        assert!(near < 0.1 && far < 0.1, "{near} and {far} pixels");
    }

    #[test]
    fn visiting_puts_the_target_in_the_middle() {
        let mut camera = Camera::new();
        let target = Vec2::new(5000.0, -3000.0);
        camera.visit(target, 300.0);
        let on_screen = camera
            .view_proj(1.5)
            .project_point3(Vec3::new(target.x, 10.0, target.y));
        assert!(on_screen.x.abs() < 0.05 && on_screen.y.abs() < 0.2);
        assert!(camera.sea_in_view().distance(target) < 100.0);
    }

    #[test]
    fn placement_is_the_opposite_of_place() {
        let start = CameraStart {
            position: [1.0, 2.0, 3.0],
            heading: 270.0,
            pitch: -10.0,
        };
        let mut camera = Camera::new();
        camera.place(&start);
        let back = camera.placement();
        assert!((back.heading - 270.0).abs() < 0.01 && (back.pitch + 10.0).abs() < 0.01);
    }
}
