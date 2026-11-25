//! Ordered events for an attached native ordinary-game controller.
use serde_json::{Value, json};
use std::{cell::RefCell, collections::VecDeque, rc::Rc};

#[derive(Default)]
struct Queue {
    pending: VecDeque<(i64, Value)>,
    sent: i64,
    ack: i64,
    barrier: i64,
}

#[derive(Clone, Default)]
pub(crate) struct ControllerEvents(Option<Rc<RefCell<Queue>>>);
impl ControllerEvents {
    pub(crate) fn attached(&self) -> bool {
        self.0.is_some()
    }
    pub(super) fn cancel_leaderboard_start(&self) {
        if let Some(queue) = &self.0 {
            for (_, event) in &mut queue.borrow_mut().pending {
                if event["kind"] == "leaderboard_start" {
                    *event = json!({"kind":"leaderboard_cancelled"});
                }
            }
        }
    }
    pub(super) fn pending_leaderboard_drone(&self, id: i64) -> Option<usize> {
        let q = self.0.as_ref()?.borrow();
        let (next, event) = q.pending.front()?;
        if *next != id || event["kind"] != "leaderboard_start" {
            return None;
        }
        usize::try_from(event["drone"].as_u64()?).ok()
    }
    pub(super) fn enabled() -> Self {
        Self(Some(Rc::default()))
    }
    pub(crate) fn emit(&self, event: impl FnOnce() -> Value, barrier: bool) {
        if let Some(queue) = &self.0 {
            let mut q = queue.borrow_mut();
            q.sent += 1;
            let id = q.sent;
            if barrier {
                q.barrier = id;
            }
            q.pending.push_back((id, event()));
        }
    }
    pub(crate) fn achievement(&self, key: &str) {
        self.emit(|| json!({"kind":"achievement","key":key}), false);
    }

    pub(crate) fn stat(&self, key: &str, amount: i32) {
        self.emit(|| json!({"kind":"stat","key":key,"amount":amount}), false);
    }

    pub(super) fn waiting(&self) -> bool {
        self.0.as_ref().is_some_and(|q| {
            let q = q.borrow();
            q.barrier > q.ack || q.pending.len() >= 128
        })
    }
    pub(super) fn read(&self, ack: i64) -> Result<Vec<u8>, String> {
        let mut q = self
            .0
            .as_ref()
            .ok_or("controller not attached")?
            .borrow_mut();
        if ack > q.ack {
            if q.pending.front().map(|(id, _)| *id) != Some(ack) {
                return Err("event acknowledgement out of order".into());
            }
            q.ack = ack;
            q.pending.pop_front();
        }
        let row = q.pending.front().map(|(id, event)| json!([id, event]));
        serde_json::to_vec(&row).map_err(|e| e.to_string())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn child_transition_waits_for_its_own_acknowledgement() {
        let events = ControllerEvents::enabled();
        events.stat("flips", 1);
        events.emit(|| json!({"kind": "child_cancelled"}), true);
        assert!(events.waiting());
        assert!(events.read(2).is_err());
        let first = events.read(0).unwrap();
        assert_eq!(first, events.read(0).unwrap());
        let second = events.read(1).unwrap();
        assert_eq!(second, events.read(1).unwrap());
        assert!(events.waiting());
        assert_eq!(events.read(2).unwrap(), b"null");
        assert!(!events.waiting());
    }
}
