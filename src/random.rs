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

    pub fn fill_bytes(&mut self, output: &mut [u8]) {
        let mut next = self.next;
        let mut next_pair = self.next_pair;
        let values = &mut self.values;
        for byte in output {
            next = if next >= 55 { 1 } else { next + 1 };
            next_pair = if next_pair >= 55 { 1 } else { next_pair + 1 };
            let mut value = values[next].wrapping_sub(values[next_pair]);
            if value == i32::MAX {
                value -= 1;
            }
            if value < 0 {
                value = value.wrapping_add(i32::MAX);
            }
            values[next] = value;
            *byte = value as u8;
        }
        self.next = next;
        self.next_pair = next_pair;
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
    fn equal_bounds_still_consume_a_draw() {
        let mut actual = MonoRandom::new(7);
        let mut expected = actual.clone();
        assert_eq!(actual.between(42, 42), Ok(42));
        expected.next_i32();
        assert_eq!(actual.next_i32(), expected.next_i32());
    }
}
