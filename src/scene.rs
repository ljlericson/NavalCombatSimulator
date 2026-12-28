//! What is in the world and how it changes over time. Knows nothing about
//! windows or how things are drawn.

use std::{collections::BTreeMap, rc::Rc, time::Duration};

use glam::{Mat4, Quat, Vec3};

use crate::camera::Camera;
use crate::environment::Environment;
use crate::events::{EventQueue, GameEvent};
use crate::model::Model;

/// Radians per second, for objects placed by `Scene::from_models`.
const SPIN_SPEED: f32 = 0.0;

/// Identifies an object for as long as the scene exists. Never reused.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct ObjectId(u64);

#[cfg(test)]
impl ObjectId {
    pub fn from_raw(id: u64) -> Self {
        Self(id)
    }
}

/// One thing in the world. Many objects can share a model.
pub struct Object {
    pub model: Rc<Model>,
    /// Where the centre of the model sits.
    pub position: Vec3,
    pub rotation: Quat,
    pub scale: f32,
    /// Radians per second around the vertical axis.
    pub spin_speed: f32,
}

impl Object {
    pub fn new(model: Rc<Model>) -> Self {
        Self {
            model,
            position: Vec3::ZERO,
            rotation: Quat::IDENTITY,
            scale: 1.0,
            spin_speed: 0.0,
        }
    }

    /// Model space to world space. Rotates and scales around the model's centre.
    pub fn transform(&self) -> Mat4 {
        Mat4::from_scale_rotation_translation(Vec3::splat(self.scale), self.rotation, self.position)
            * Mat4::from_translation(-self.model.center)
    }
}

pub struct Scene {
    pub camera: Camera,
    pub environment: Environment,
    objects: BTreeMap<ObjectId, Object>,
    next_id: u64,
    events: EventQueue,
}

impl Scene {
    /// Line the models up side by side, with the camera looking at all of them.
    pub fn from_models(models: Vec<Rc<Model>>) -> Self {
        let mut scene = Self {
            camera: Camera::new(1.0),
            environment: Environment::new(1.0, 1.0, 0.0),
            objects: BTreeMap::new(),
            next_id: 0,
            events: EventQueue::default(),
        };

        // Ship models have their waterline at height 0. Objects are placed by
        // their centre, which moves that line down.
        let (model_radius, water_level) = models
            .iter()
            .max_by(|a, b| a.radius.total_cmp(&b.radius))
            .map_or((1.0, 0.0), |m| {
                (m.radius, (-m.center.y).clamp(-m.radius, m.radius))
            });

        let width: f32 = models.iter().map(|m| m.radius * 2.0).sum();
        let mut left = -width * 0.5;
        for model in models {
            let radius = model.radius;
            scene.spawn(Object {
                position: Vec3::X * (left + radius),
                spin_speed: SPIN_SPEED,
                ..Object::new(model)
            });
            left += radius * 2.0;
        }

        scene.camera = Camera::new(scene.radius());
        scene.environment = Environment::new(scene.radius(), model_radius, water_level);
        scene
    }

    pub fn spawn(&mut self, object: Object) -> ObjectId {
        let id = ObjectId(self.next_id);
        self.next_id += 1;
        self.objects.insert(id, object);
        self.events.push(GameEvent::ObjectSpawned(id));
        id
    }

    /// Returns the removed object, or `None` if it was already gone.
    #[allow(dead_code, reason = "nothing in the app removes objects yet")]
    pub fn despawn(&mut self, id: ObjectId) -> Option<Object> {
        let object = self.objects.remove(&id)?;
        self.events.push(GameEvent::ObjectDespawned(id));
        Some(object)
    }

    #[allow(dead_code, reason = "nothing in the app edits single objects yet")]
    pub fn object_mut(&mut self, id: ObjectId) -> Option<&mut Object> {
        self.objects.get_mut(&id)
    }

    pub fn objects(&self) -> impl ExactSizeIterator<Item = &Object> {
        self.objects.values()
    }

    pub fn update(&mut self, elapsed: Duration) {
        self.camera.update(elapsed);
        self.environment.update(elapsed);
        for object in self.objects.values_mut() {
            let turn = Quat::from_rotation_y(object.spin_speed * elapsed.as_secs_f32());
            object.rotation = (turn * object.rotation).normalize();
        }
    }

    pub fn take_events(&mut self) -> Vec<GameEvent> {
        self.events.take()
    }

    pub fn on_event(&mut self, event: GameEvent) {
        match event {
            // Keep the camera's speed and clip planes suited to the scene's size.
            GameEvent::ObjectSpawned(_) | GameEvent::ObjectDespawned(_) => {
                self.camera.set_scene_radius(self.radius());
            }
        }
    }

    /// Radius of a sphere around the origin that contains every object.
    fn radius(&self) -> f32 {
        self.objects
            .values()
            .map(|o| o.position.length() + o.model.radius * o.scale)
            .fold(0.001, f32::max)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn scene(radii: &[f32]) -> Scene {
        Scene::from_models(radii.iter().map(|&r| Rc::new(Model::empty(r))).collect())
    }

    #[test]
    fn models_are_lined_up_without_overlapping() {
        let scene = scene(&[1.0, 3.0, 2.0]);
        let x: Vec<f32> = scene.objects().map(|o| o.position.x).collect();
        assert_eq!(x, [-5.0, -1.0, 4.0]);
        assert_eq!(scene.radius(), 6.0);
    }

    #[test]
    fn a_single_model_sits_at_the_origin() {
        let scene = scene(&[2.0]);
        let object = scene.objects().next().unwrap();
        let center = object.transform().transform_point3(object.model.center);
        assert!(center.length() < 1e-5);
        assert_eq!(scene.radius(), 2.0);
    }

    #[test]
    fn spawning_and_despawning_raise_events() {
        let mut scene = scene(&[1.0]);
        scene.take_events();
        let id = scene.spawn(Object::new(Rc::new(Model::empty(5.0))));
        assert_eq!(scene.take_events(), [GameEvent::ObjectSpawned(id)]);

        scene.object_mut(id).unwrap().scale = 2.0;
        assert_eq!(scene.radius(), 10.0);

        assert!(scene.despawn(id).is_some());
        assert!(scene.despawn(id).is_none());
        assert_eq!(scene.take_events(), [GameEvent::ObjectDespawned(id)]);
        assert!(scene.object_mut(id).is_none());
        assert_eq!(scene.objects().len(), 1);
    }
}
