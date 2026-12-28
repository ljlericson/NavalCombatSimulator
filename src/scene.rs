//! What is in the world and how it changes over time. Knows nothing about
//! windows or how things are drawn.

use std::{collections::BTreeMap, rc::Rc, time::Duration};

use glam::{Mat4, Quat, Vec2, Vec3};

use crate::camera::Camera;
use crate::data::Level;
use crate::environment::Environment;
use crate::events::{EventQueue, GameEvent};
use crate::land::Land;
use crate::model::Model;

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
    /// Where the model's own origin goes. For ships that is the waterline.
    pub position: Vec3,
    pub rotation: Quat,
    pub scale: f32,
}

impl Object {
    /// Model space to world space.
    pub fn transform(&self) -> Mat4 {
        Mat4::from_scale_rotation_translation(Vec3::splat(self.scale), self.rotation, self.position)
    }
}

/// Turn from looking north to a compass heading.
pub fn heading_rotation(degrees: f32) -> Quat {
    Quat::from_rotation_y(-degrees.to_radians())
}

/// The sea is at height 0. One unit is one metre.
pub struct Scene {
    pub camera: Camera,
    pub environment: Environment,
    pub lands: Vec<Land>,
    objects: BTreeMap<ObjectId, Object>,
    next_id: u64,
    events: EventQueue,
}

impl Scene {
    pub fn new() -> Self {
        Self {
            camera: Camera::new(),
            environment: Environment::new(&Level::default(), 0.0),
            lands: Vec::new(),
            objects: BTreeMap::new(),
            next_id: 0,
            events: EventQueue::default(),
        }
    }

    /// Replace everything except the camera. This raises one `SceneLoaded`
    /// instead of an event for each object.
    pub fn load(&mut self, environment: Environment, objects: Vec<Object>, lands: Vec<Land>) {
        self.environment = environment;
        self.lands = lands;
        self.objects.clear();
        for object in objects {
            self.insert(object);
        }
        self.events.push(GameEvent::SceneLoaded);
    }

    fn insert(&mut self, object: Object) -> ObjectId {
        let id = ObjectId(self.next_id);
        self.next_id += 1;
        self.objects.insert(id, object);
        id
    }

    #[allow(dead_code, reason = "for gameplay; levels are loaded as a whole")]
    pub fn spawn(&mut self, object: Object) -> ObjectId {
        let id = self.insert(object);
        self.events.push(GameEvent::ObjectSpawned(id));
        id
    }

    /// Returns the removed object, or `None` if it was already gone.
    #[allow(dead_code, reason = "for gameplay; levels are loaded as a whole")]
    pub fn despawn(&mut self, id: ObjectId) -> Option<Object> {
        let object = self.objects.remove(&id)?;
        self.events.push(GameEvent::ObjectDespawned(id));
        Some(object)
    }

    #[allow(dead_code, reason = "for gameplay; levels are loaded as a whole")]
    pub fn object_mut(&mut self, id: ObjectId) -> Option<&mut Object> {
        self.objects.get_mut(&id)
    }

    pub fn objects(&self) -> impl ExactSizeIterator<Item = &Object> {
        self.objects.values()
    }

    /// Height of the ground or sea floor, or `None` over open sea.
    pub fn ground_height(&self, position: Vec2) -> Option<f32> {
        self.lands
            .iter()
            .filter_map(|land| land.height(position))
            .reduce(f32::max)
    }

    pub fn update(&mut self, elapsed: Duration) {
        self.camera.update(elapsed);
        self.environment.update(elapsed);
    }

    pub fn take_events(&mut self) -> Vec<GameEvent> {
        self.events.take()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn object() -> Object {
        Object {
            model: Rc::new(Model::empty()),
            position: Vec3::ZERO,
            rotation: Quat::IDENTITY,
            scale: 1.0,
        }
    }

    #[test]
    fn loading_replaces_everything_with_one_event() {
        let mut scene = Scene::new();
        scene.spawn(object());
        scene.take_events();
        let environment = Environment::new(&Level::default(), 0.0);
        scene.load(environment, vec![object(), object()], Vec::new());
        assert_eq!(scene.objects().len(), 2);
        assert_eq!(scene.take_events(), [GameEvent::SceneLoaded]);
    }

    #[test]
    fn spawning_and_despawning_raise_events() {
        let mut scene = Scene::new();
        let id = scene.spawn(object());
        assert_eq!(scene.take_events(), [GameEvent::ObjectSpawned(id)]);
        assert!(scene.object_mut(id).is_some());

        assert!(scene.despawn(id).is_some());
        assert!(scene.despawn(id).is_none());
        assert_eq!(scene.take_events(), [GameEvent::ObjectDespawned(id)]);
        assert!(scene.object_mut(id).is_none());
    }

    #[test]
    fn headings_turn_clockwise_from_north() {
        let east = heading_rotation(90.0) * Vec3::NEG_Z;
        assert!(east.distance(Vec3::X) < 1e-6);
    }
}
