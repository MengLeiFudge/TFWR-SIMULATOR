//! Simulation clock and event queue. Gameplay events are typed by the owning
//! world; the VM supplies its next execution deadline and consumes Execute work.
use crate::{numeric::Duration, timer_queue::TimerQueue};
use std::collections::HashMap;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct TimerOwner {
    pub slot: usize,
    pub generation: u64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TimerId {
    slot: usize,
    generation: u64,
}

#[derive(Clone, Debug)]
struct Timer<E> {
    generation: u64,
    event: Option<E>,
    stopped: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Next<E> {
    Timer { id: TimerId, event: E },
    Execute { budget: Duration },
    Idle,
    Paused,
}

#[derive(Clone, Debug)]
pub struct Clock<E> {
    pub now: Duration,
    pub paused: bool,
    queue: TimerQueue<TimerId>,
    timers: Vec<Timer<E>>,
    free: Vec<usize>,
    discarded: Vec<E>,
    event_owner: Option<fn(&E) -> Option<TimerOwner>>,
    owner_counts: HashMap<TimerOwner, usize>,
}

impl<E> Default for Clock<E> {
    fn default() -> Self {
        Self::new()
    }
}

impl<E> Clock<E> {
    pub fn new() -> Self {
        Self {
            now: Duration(0),
            paused: false,
            queue: TimerQueue::new(),
            timers: vec![],
            free: vec![],
            discarded: vec![],
            event_owner: None,
            owner_counts: HashMap::new(),
        }
    }

    pub fn with_event_owners(owner: fn(&E) -> Option<TimerOwner>) -> Self {
        Self {
            event_owner: Some(owner),
            ..Self::new()
        }
    }

    /// Counts queued callbacks, including stopped timers until their removal.
    /// The currently executing callback has already left the queue.
    pub fn owner_event_count(&self, owner: TimerOwner) -> usize {
        self.owner_counts.get(&owner).copied().unwrap_or(0)
    }

    pub fn schedule(&mut self, event: E, after: Duration) -> TimerId {
        self.schedule_at(event, self.now + after)
    }

    pub fn schedule_at(&mut self, event: E, time: Duration) -> TimerId {
        if let Some(owner) = self.event_owner.and_then(|classify| classify(&event)) {
            *self.owner_counts.entry(owner).or_default() += 1;
        }
        let slot = if let Some(slot) = self.free.pop() {
            let timer = &mut self.timers[slot];
            timer.generation = timer.generation.wrapping_add(1);
            timer.event = Some(event);
            timer.stopped = false;
            slot
        } else {
            self.timers.push(Timer {
                generation: 0,
                event: Some(event),
                stopped: false,
            });
            self.timers.len() - 1
        };
        let id = TimerId {
            slot,
            generation: self.timers[slot].generation,
        };
        self.queue.push(id, time);
        id
    }

    pub fn stop(&mut self, id: TimerId) {
        if let Some(timer) = self.timers.get_mut(id.slot)
            && timer.generation == id.generation
            && timer.event.is_some()
        {
            timer.stopped = true;
        }
    }

    fn stopped(&self, id: TimerId) -> bool {
        self.timers
            .get(id.slot)
            .is_none_or(|timer| timer.generation != id.generation || timer.stopped)
    }

    fn remove(&mut self, id: TimerId) -> Option<E> {
        let timer = &mut self.timers[id.slot];
        if timer.generation != id.generation {
            return None;
        }
        let event = timer.event.take();
        self.free.push(id.slot);
        if let Some(owner) = event
            .as_ref()
            .and_then(|event| self.event_owner.and_then(|classify| classify(event)))
        {
            let count = self
                .owner_counts
                .get_mut(&owner)
                .expect("queued timer owner");
            *count -= 1;
            if *count == 0 {
                self.owner_counts.remove(&owner);
            }
        }
        event
    }

    pub fn next_timer_time(&self) -> Option<Duration> {
        self.queue.peek().map(|(_, time)| time)
    }
    pub fn events(&self) -> impl Iterator<Item = &E> {
        self.timers.iter().filter_map(|timer| timer.event.as_ref())
    }
    pub fn take_discarded(&mut self) -> Vec<E> {
        std::mem::take(&mut self.discarded)
    }

    /// Original RunNextStep ordering, including non-FIFO equal-time timers,
    /// stopped-head draining only while current time is below goal, and the
    /// execution cutoff one nanosecond before the next timer.
    pub fn advance(
        &mut self,
        goal: Duration,
        execution_next: Option<Duration>,
        stop_on_finished: bool,
    ) -> Next<E> {
        if self.paused || (stop_on_finished && execution_next.is_none()) {
            return Next::Paused;
        }
        while self.now < goal && self.queue.peek().is_some_and(|(id, _)| self.stopped(*id)) {
            let (id, _) = self.queue.pop().unwrap();
            if let Some(event) = self.remove(id) {
                self.discarded.push(event);
            }
        }
        let timer_time = self.next_timer_time();
        if !execution_next.is_some_and(|time| time <= goal)
            && !timer_time.is_some_and(|time| time <= goal)
        {
            self.now = goal;
            return Next::Idle;
        }
        if let Some(time) = timer_time
            && execution_next.is_none_or(|next| next >= time)
        {
            self.now = time;
            let (id, _) = self.queue.pop().unwrap();
            // A stopped timer at an exact goal boundary can still execute
            // in the shipped method because its pruning guard is strict.
            return Next::Timer {
                id,
                event: self.remove(id).expect("live queued timer"),
            };
        }
        self.now = execution_next.expect("due execution or timer");
        self.paused = false;
        let cutoff = Duration(timer_time.unwrap_or_default().0.wrapping_sub(1)).min(goal);
        Next::Execute {
            budget: cutoff - self.now,
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Position {
    pub x: i32,
    pub y: i32,
}

impl Position {
    pub const fn new(x: i32, y: i32) -> Self {
        Self { x, y }
    }
    pub fn offset(self, direction: Direction) -> Self {
        let (x, y) = direction.vector();
        Self {
            x: self.x.wrapping_add(x),
            y: self.y.wrapping_add(y),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub enum Direction {
    North,
    East,
    South,
    West,
}

impl Direction {
    pub const ALL: [Self; 4] = [Self::North, Self::East, Self::South, Self::West];
    pub const fn vector(self) -> (i32, i32) {
        match self {
            Self::North => (0, 1),
            Self::East => (1, 0),
            Self::South => (0, -1),
            Self::West => (-1, 0),
        }
    }
    pub const fn reverse(self) -> Self {
        match self {
            Self::North => Self::South,
            Self::East => Self::West,
            Self::South => Self::North,
            Self::West => Self::East,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Size {
    pub width: i32,
    pub height: i32,
}

impl Size {
    pub fn contains(self, position: Position) -> bool {
        position.x >= 0 && position.y >= 0 && position.x < self.width && position.y < self.height
    }
    pub fn index(self, position: Position) -> usize {
        (position.y * self.width + position.x) as usize
    }
    pub fn wrap(self, position: Position) -> Position {
        Position::new(
            position.x.wrapping_add(self.width) % self.width,
            position.y.wrapping_add(self.height) % self.height,
        )
    }
    pub fn from_expansion(level: i32, limit: i32) -> Self {
        let scale = match level {
            0 => 1,
            1 => 2,
            2 => 3,
            3 => 4,
            4 => 6,
            5 => 8,
            6 => 12,
            7 => 16,
            8 => 22,
            _ => 32,
        };
        if limit > 0 && limit < scale {
            Self {
                width: limit,
                height: limit,
            }
        } else if scale == 2 {
            Self {
                width: 1,
                height: 3,
            }
        } else {
            Self {
                width: scale,
                height: scale,
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn timer_wins_execution_tie_and_cutoff_is_exclusive() {
        let mut clock = Clock::new();
        clock.schedule_at(7, Duration(10));
        assert_eq!(
            clock.advance(Duration(100), Some(Duration(4)), false),
            Next::Execute {
                budget: Duration(5)
            }
        );
        assert!(matches!(
            clock.advance(Duration(100), Some(Duration(10)), false),
            Next::Timer { event: 7, .. }
        ));
    }
    #[test]
    fn stale_cancellation_cannot_stop_reused_slot() {
        let mut clock = Clock::new();
        let old = clock.schedule_at(1, Duration(1));
        clock.advance(Duration(10), None, false);
        let new = clock.schedule_at(2, Duration(2));
        clock.stop(old);
        assert!(
            matches!(clock.advance(Duration(10), None, false), Next::Timer { id, event: 2 } if id == new)
        );
    }

    #[test]
    fn owner_counts_keep_cancelled_callbacks_until_dequeue_and_separate_generations() {
        let owner = TimerOwner {
            slot: 3,
            generation: 1,
        };
        let reused = TimerOwner {
            slot: 3,
            generation: 2,
        };
        let mut clock = Clock::with_event_owners(|event: &Option<TimerOwner>| *event);
        let old = clock.schedule_at(Some(owner), Duration(10));
        clock.stop(old);
        assert_eq!(clock.owner_event_count(owner), 1);
        clock.now = Duration(10);
        assert!(
            matches!(clock.advance(Duration(10), Some(Duration(10)), false), Next::Timer { event: Some(value), .. } if value == owner)
        );
        assert_eq!(clock.owner_event_count(owner), 0);
        clock.schedule_at(Some(owner), Duration(20));
        clock.schedule_at(Some(reused), Duration(15));
        clock.stop(old);
        assert_eq!(clock.owner_event_count(owner), 1);
        assert_eq!(clock.owner_event_count(reused), 1);
        clock.advance(Duration(30), None, false);
        assert_eq!(clock.owner_event_count(owner), 1);
        assert_eq!(clock.owner_event_count(reused), 0);
    }

    #[test]
    fn owner_counts_match_queued_event_scan_across_timer_lifecycle() {
        let mut clock = Clock::with_event_owners(|event: &Option<TimerOwner>| *event);
        let mut handles = vec![];
        let mut state = 729_u64;
        for _ in 0..2000 {
            state = state.wrapping_mul(6364136223846793005).wrapping_add(1);
            let owner = TimerOwner {
                slot: (state >> 8) as usize % 4,
                generation: (state >> 16) % 5,
            };
            match state % 4 {
                0 | 1 => {
                    let event = (state & 16 != 0).then_some(owner);
                    handles.push(clock.schedule(event, Duration((state >> 24) as i64 & 31)));
                }
                2 if !handles.is_empty() => {
                    clock.stop(handles[(state >> 32) as usize % handles.len()])
                }
                _ => {
                    clock.advance(clock.now + Duration(11), None, false);
                }
            }
            for slot in 0..4 {
                for generation in 0..5 {
                    let owner = TimerOwner { slot, generation };
                    let scanned = clock
                        .events()
                        .filter(|event| **event == Some(owner))
                        .count();
                    assert_eq!(clock.owner_event_count(owner), scanned);
                }
            }
        }
    }
}
