//! The game's quaternary min-heap is deliberately not a stable FIFO queue.
//! Equal priorities must follow the original heap's sift and child-selection rules.

use crate::numeric::Duration;

#[derive(Clone, Debug, Default)]
pub struct TimerQueue<T> {
    times: Vec<i64>,
    values: Vec<T>,
}

impl<T: Copy> TimerQueue<T> {
    pub fn new() -> Self {
        Self {
            times: Vec::new(),
            values: Vec::new(),
        }
    }

    pub fn len(&self) -> usize {
        self.times.len()
    }

    pub fn is_empty(&self) -> bool {
        self.times.is_empty()
    }

    #[inline]
    pub fn peek(&self) -> Option<(&T, Duration)> {
        let time = *self.times.first()?;
        Some((&self.values[0], Duration(time)))
    }

    #[inline]
    pub fn push(&mut self, value: T, time: Duration) {
        let key = time.0;
        let mut slot = self.times.len();
        self.times.push(key);
        self.values.push(value);
        while slot > 0 {
            let parent = (slot - 1) >> 2;
            let parent_time = self.times[parent];
            if key >= parent_time {
                break;
            }
            self.times[slot] = parent_time;
            self.values[slot] = self.values[parent];
            slot = parent;
        }
        self.times[slot] = key;
        self.values[slot] = value;
    }

    #[inline]
    pub fn pop(&mut self) -> Option<(T, Duration)> {
        let len = self.times.len();
        if len == 0 {
            return None;
        }
        let result = (self.values[0], Duration(self.times[0]));
        let last_time = self.times.pop().unwrap();
        let last_value = self.values.pop().unwrap();
        let new_len = len - 1;
        if new_len == 0 {
            return Some(result);
        }
        let mut slot = 0;
        loop {
            let first = (slot << 2) + 1;
            if first >= new_len {
                break;
            }
            let best = if first + 4 <= new_len {
                let t0 = self.times[first];
                let t1 = self.times[first + 1];
                let t2 = self.times[first + 2];
                let t3 = self.times[first + 3];
                // Preserve strict leftmost tie-breaking: `<` only replaces on strictly smaller.
                let (b01, v01) = if t1 < t0 {
                    (first + 1, t1)
                } else {
                    (first, t0)
                };
                let (b23, v23) = if t3 < t2 {
                    (first + 3, t3)
                } else {
                    (first + 2, t2)
                };
                if v23 < v01 { b23 } else { b01 }
            } else {
                let mut best = first;
                let mut best_time = self.times[first];
                for (offset, &t) in self.times[first + 1..new_len].iter().enumerate() {
                    if t < best_time {
                        best_time = t;
                        best = first + 1 + offset;
                    }
                }
                best
            };
            let best_time = self.times[best];
            if last_time <= best_time {
                break;
            }
            self.times[slot] = best_time;
            self.values[slot] = self.values[best];
            slot = best;
        }
        self.times[slot] = last_time;
        self.values[slot] = last_value;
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
