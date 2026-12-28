//! A free-flying camera: WASD to move, hold the right mouse button to look around.

use std::{f32::consts::FRAC_PI_2, time::Duration};

use glam::{
    Mat4, Vec3,
    camera::rh::{proj::directx::perspective, view::look_at_mat4},
};
use winit::keyboard::KeyCode;

/// Field of view across the narrower side of the window.
const FOV: f32 = 45.0 * std::f32::consts::PI / 180.0;
/// Radians per unit of mouse movement.
const LOOK_SENSITIVITY: f32 = 0.003;
/// Stop just short of straight up/down, where the view direction meets the up axis.
const MAX_PITCH: f32 = FRAC_PI_2 - 0.01;

/// The scene is expected to be centred on the origin.
pub struct Camera {
    position: Vec3,
    /// Radians. 0 looks along -Z, positive turns right.
    yaw: f32,
    /// Radians. 0 is level, positive looks up.
    pitch: f32,
    /// Sets the movement speed and clip planes, so any size of model works.
    scene_radius: f32,
    keys: Keys,
}

#[derive(Default)]
struct Keys {
    forward: bool,
    back: bool,
    left: bool,
    right: bool,
}

impl Camera {
    /// Start slightly above the scene, far enough back to see all of it.
    /// Low enough that the sky is in view too.
    pub fn new(scene_radius: f32) -> Self {
        let distance = scene_radius / (FOV * 0.5).sin() * 1.1;
        let position = Vec3::new(0.0, 0.12, 1.0).normalize() * distance;
        Self {
            position,
            yaw: 0.0,
            pitch: -(position.y / distance).asin(),
            scene_radius,
            keys: Keys::default(),
        }
    }

    pub fn set_scene_radius(&mut self, radius: f32) {
        self.scene_radius = radius;
    }

    pub fn key(&mut self, code: KeyCode, pressed: bool) {
        match code {
            KeyCode::KeyW => self.keys.forward = pressed,
            KeyCode::KeyS => self.keys.back = pressed,
            KeyCode::KeyA => self.keys.left = pressed,
            KeyCode::KeyD => self.keys.right = pressed,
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
        // Cap the step so a long stall doesn't fling the camera away.
        let seconds = elapsed.as_secs_f32().min(0.1);
        self.position += direction.normalize_or_zero() * self.scene_radius * seconds;
    }

    pub fn position(&self) -> Vec3 {
        self.position
    }

    /// World space to clip space.
    pub fn view_proj(&self, aspect: f32) -> Mat4 {
        self.projection(aspect) * self.view_from(self.position)
    }

    /// Clip space to world space relative to the camera's position. Leaving the
    /// position out keeps this precise far away from the origin.
    pub fn clip_to_offset(&self, aspect: f32) -> Mat4 {
        (self.projection(aspect) * self.view_from(Vec3::ZERO)).inverse()
    }

    fn view_from(&self, position: Vec3) -> Mat4 {
        look_at_mat4(position, position + self.forward(), Vec3::Y)
    }

    fn projection(&self, aspect: f32) -> Mat4 {
        // Tall windows get a larger vertical angle so the sides aren't cut off.
        let fov_y = 2.0 * ((FOV * 0.5).tan() / aspect.min(1.0)).atan();
        let near = self.scene_radius * 0.01;
        let far = self.position.length() + self.scene_radius * 2.0;
        // glam's "directx" projection is Y-up with 0..1 depth, which is also wgpu's convention.
        perspective(fov_y, aspect, near, far)
    }

    fn forward(&self) -> Vec3 {
        let (yaw_sin, yaw_cos) = self.yaw.sin_cos();
        let (pitch_sin, pitch_cos) = self.pitch.sin_cos();
        Vec3::new(yaw_sin * pitch_cos, pitch_sin, -yaw_cos * pitch_cos)
    }
}
