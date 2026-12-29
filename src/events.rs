//! Things that happened in the game, for any system that wants to react.
//!
//! Whoever causes something pushes a `GameEvent` without knowing who cares.
//! Once per frame `State::dispatch_events` in `app.rs` hands each event to
//! every listener, in a fixed order.

use crate::data::Side;
use crate::orders::Order;
use crate::scene::ObjectId;

#[derive(Clone, Debug, PartialEq)]
pub enum GameEvent {
    /// Everything in the scene was replaced. Earlier ids are no longer valid.
    SceneLoaded,
    #[allow(dead_code, reason = "no listener needs the id yet")]
    ObjectSpawned(ObjectId),
    /// The object is already gone, so its id can no longer be looked up.
    #[allow(dead_code, reason = "no listener needs the id yet")]
    ObjectDespawned(ObjectId),
    /// Something the player's crews want to tell.
    Report {
        text: String,
    },
    /// The player's side has just noticed missiles or torpedoes.
    MissileWarning(Warning),
    /// The player's ships want permission to fire. Urgent if it is in defence.
    FireRequested {
        urgent: bool,
    },
    BattleOver {
        winner: Side,
    },
    /// `group` is an index into the fleet's groups.
    OrderFinished {
        group: usize,
        order: Order,
    },
}

/// Everything that was noticed in the same moment.
#[derive(Clone, Debug, PartialEq)]
pub struct Warning {
    pub missiles: u32,
    pub torpedoes: u32,
    /// The groups that they come closest to defend themselves: see `watch.rs`.
    pub handled: bool,
    /// Seen while they were launched, instead of on their way.
    pub launch: bool,
}

#[derive(Default)]
pub struct EventQueue {
    pending: Vec<GameEvent>,
}

impl EventQueue {
    pub fn push(&mut self, event: GameEvent) {
        self.pending.push(event);
    }

    /// Remove and return everything queued so far, oldest first. Events pushed
    /// while these are being handled wait for the next call, so listeners that
    /// trigger each other can't loop forever within one frame.
    pub fn take(&mut self) -> Vec<GameEvent> {
        std::mem::take(&mut self.pending)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn events_pushed_while_handling_wait_for_the_next_take() {
        let mut queue = EventQueue::default();
        let [a, b] = [1, 2].map(|i| GameEvent::ObjectSpawned(ObjectId::from_raw(i)));
        queue.push(a.clone());
        queue.push(b.clone());
        let mut handled = Vec::new();
        for event in queue.take() {
            handled.push(event.clone());
            queue.push(event);
        }
        let expected = [a, b];
        assert_eq!(handled, expected);
        assert_eq!(queue.take(), expected);
        assert!(queue.take().is_empty());
    }
}
