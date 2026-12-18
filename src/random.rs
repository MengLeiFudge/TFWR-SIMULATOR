//! Internal seeded stream compatibility, not a script-visible prediction helper.
//! Entropy-backed leaderboard streams are a separate, not-yet-implemented system.

#[derive(Clone)]
pub struct MonoRandom {
    values: [i32; 56],
    next: usize,
    next_pair: usize,
}

#[derive(Debug, PartialEq, Eq)]
pub struct InvalidRange;

impl MonoRandom {
    /// Engine checkpoint/debug state, never a script-visible RNG facility.
    pub fn snapshot(&self) -> (usize, usize, [i32; 56]) {
        (self.next, self.next_pair, self.values)
    }
    pub fn new(seed: i32) -> Self {
        let magnitude = seed.checked_abs().unwrap_or(i32::MAX);
        let mut values = [0_i32; 56];
        let mut previous = 161_803_398_i32.wrapping_sub(magnitude);
        values[55] = previous;
        let mut current = 1_i32;
        let mut slot = 0;
        for _ in 1..55 {
            slot = (slot + 21) % 55;
            values[slot] = current;
            current = previous.wrapping_sub(current);
            if current < 0 {
                current = current.wrapping_add(i32::MAX);
            }
            previous = values[slot];
        }
        for _ in 0..4 {
            for slot in 1..56 {
                values[slot] = values[slot].wrapping_sub(values[1 + (slot + 30) % 55]);
                if values[slot] < 0 {
                    values[slot] = values[slot].wrapping_add(i32::MAX);
                }
            }
        }
        Self {
            values,
            next: 0,
            next_pair: 21,
        }
    }

    pub fn next_i32(&mut self) -> i32 {
        // Indices stay within 0..=55, where this equals `index % 55 + 1`.
        self.next = if self.next >= 55 { 1 } else { self.next + 1 };
        self.next_pair = if self.next_pair >= 55 {
            1
        } else {
            self.next_pair + 1
        };
        let mut value = self.values[self.next].wrapping_sub(self.values[self.next_pair]);
        if value == i32::MAX {
            value -= 1;
        }
        if value < 0 {
            value = value.wrapping_add(i32::MAX);
        }
        self.values[self.next] = value;
        value
    }

    pub fn next_double(&mut self) -> f64 {
        self.next_i32() as f64 * (1.0 / i32::MAX as f64)
    }

    pub fn below(&mut self, exclusive_max: i32) -> Result<i32, InvalidRange> {
        if exclusive_max < 0 {
            return Err(InvalidRange);
        }
        Ok((self.next_double() * exclusive_max as f64) as i32)
    }

    pub fn between(&mut self, min: i32, exclusive_max: i32) -> Result<i32, InvalidRange> {
        if min > exclusive_max {
            return Err(InvalidRange);
        }
        let width = exclusive_max as i64 - min as i64;
        if width <= i32::MAX as i64 {
            return Ok((self.next_double() * width as f64) as i32 + min);
        }
        let mut signed = self.next_i32();
        if self.next_i32() % 2 == 0 {
            signed = -signed;
        }
        let sample = (signed as f64 + 2_147_483_646.0) / 4_294_967_293.0;
        Ok(((sample * width as f64) as i64 + min as i64) as i32)
    }

    /// One draw per byte, computed in runs. The pair index trails the written
    /// index by 34 draws, so a run that wraps neither index reads only values
    /// written before it started: the draws in a run are independent.
    pub fn fill_bytes(&mut self, output: &mut [u8]) {
        let mut done = 0;
        while done < output.len() {
            let write = if self.next >= 55 { 1 } else { self.next + 1 };
            let read = if self.next_pair >= 55 {
                1
            } else {
                self.next_pair + 1
            };
            let length = (output.len() - done).min(56 - write).min(56 - read);
            let mut run = [0_i32; 34];
            let run = &mut run[..length];
            let written = &self.values[write..write + length];
            let pairs = &self.values[read..read + length];
            for ((slot, &value), &pair) in run.iter_mut().zip(written).zip(pairs) {
                let mut value = value.wrapping_sub(pair);
                if value == i32::MAX {
                    value -= 1;
                }
                if value < 0 {
                    value = value.wrapping_add(i32::MAX);
                }
                *slot = value;
            }
            self.values[write..write + length].copy_from_slice(run);
            for (byte, value) in output[done..done + length].iter_mut().zip(run.iter()) {
                *byte = *value as u8;
            }
            self.next = write + length - 1;
            self.next_pair = read + length - 1;
            done += length;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn invalid_ranges_do_not_advance_stream() {
        let mut actual = MonoRandom::new(7);
        assert_eq!(actual.below(-1), Err(InvalidRange));
        assert_eq!(actual.between(1, 0), Err(InvalidRange));
        assert_eq!(actual.next_i32(), MonoRandom::new(7).next_i32());
    }

    #[test]
    fn run_fill_matches_one_draw_per_byte() {
        for seed in [0, 1, 7, -12345, i32::MIN, i32::MAX] {
            let mut fast = MonoRandom::new(seed);
            let mut slow = MonoRandom::new(seed);
            // Mixed lengths and interleaved draws cover every run boundary.
            for length in [0, 1, 3, 20, 21, 33, 34, 35, 55, 56, 110, 4096, 7] {
                let mut actual = vec![0_u8; length];
                fast.fill_bytes(&mut actual);
                let expected: Vec<u8> = (0..length).map(|_| slow.next_i32() as u8).collect();
                assert_eq!(actual, expected, "seed {seed} length {length}");
                assert_eq!(fast.next_i32(), slow.next_i32());
            }
            assert_eq!(fast.snapshot(), slow.snapshot());
        }
    }

    #[test]
    fn equal_bounds_still_consume_a_draw() {
        let mut actual = MonoRandom::new(7);
        let mut expected = actual.clone();
        assert_eq!(actual.between(42, 42), Ok(42));
        expected.next_i32();
        assert_eq!(actual.next_i32(), expected.next_i32());
    }
}
