//! The game's quaternary min-heap is deliberately not a stable FIFO queue.
//! Equal priorities must follow the original heap's sift and child-selection rules.

use crate::numeric::Duration;

#[derive(Clone, Debug, Default)]
pub struct TimerQueue<T> {
    nodes: Vec<(T, Duration)>,
}

impl<T> TimerQueue<T> {
    pub fn new() -> Self {
        Self { nodes: Vec::new() }
    }

    pub fn len(&self) -> usize {
        self.nodes.len()
    }

    pub fn is_empty(&self) -> bool {
        self.nodes.is_empty()
    }

    pub fn peek(&self) -> Option<(&T, Duration)> {
        self.nodes.first().map(|(value, time)| (value, *time))
    }

    pub fn push(&mut self, value: T, time: Duration) {
        let mut slot = self.nodes.len();
        self.nodes.push((value, time));
        while slot > 0 {
            let parent = (slot - 1) / 4;
            if time >= self.nodes[parent].1 {
                break;
            }
            self.nodes.swap(slot, parent);
            slot = parent;
        }
    }

    pub fn pop(&mut self) -> Option<(T, Duration)> {
        if self.nodes.is_empty() {
            return None;
        }
        let result = self.nodes.swap_remove(0);
        let mut slot = 0;
        while slot < self.nodes.len() {
            let first_child = 4 * slot + 1;
            if first_child >= self.nodes.len() {
                break;
            }
            let mut best = first_child;
            for child in first_child + 1..(first_child + 4).min(self.nodes.len()) {
                if self.nodes[child].1 < self.nodes[best].1 {
                    best = child;
                }
            }
            if self.nodes[slot].1 <= self.nodes[best].1 {
                break;
            }
            self.nodes.swap(slot, best);
            slot = best;
        }
        Some(result)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ties_are_not_silently_changed_to_fifo() {
        let mut queue = TimerQueue::new();
        for id in 0..5 {
            queue.push(id, Duration(10));
        }
        let order: Vec<_> = std::iter::from_fn(|| queue.pop()).map(|x| x.0).collect();
        assert_eq!(order, vec![0, 4, 3, 2, 1]);
    }
}
