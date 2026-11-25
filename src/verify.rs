//! Strict differential-corpus reader. Expectations come from the original Mono
//! runtime in a separate process, never from this implementation.

use crate::script::{RangeIter, ScriptRange, floor_division, modulo, number_compare, number_hash};
use crate::{
    numeric::{Duration, growth_factor, operation_duration},
    random::MonoRandom,
    timer_queue::TimerQueue,
};
use std::{collections::BTreeMap, io::BufRead, str::FromStr};

#[derive(Debug)]
pub struct Verification {
    pub assertions: usize,
    pub categories: BTreeMap<String, usize>,
}

fn number<T: FromStr>(text: &str) -> Result<T, String> {
    text.parse().map_err(|_| format!("invalid number {text:?}"))
}

fn bits(text: &str) -> Result<f64, String> {
    u64::from_str_radix(text, 16)
        .map(f64::from_bits)
        .map_err(|_| format!("invalid f64 bits {text:?}"))
}

fn float(text: &str) -> Result<f32, String> {
    u32::from_str_radix(text, 16)
        .map(f32::from_bits)
        .map_err(|_| format!("invalid f32 bits {text:?}"))
}

fn equal<T: std::fmt::Debug + PartialEq>(actual: T, expected: T) -> Result<(), String> {
    if actual == expected {
        Ok(())
    } else {
        Err(format!("expected {expected:?}, got {actual:?}"))
    }
}

pub fn verify(reader: impl BufRead) -> Result<Verification, String> {
    let mut reader = reader.lines();
    if reader
        .next()
        .transpose()
        .map_err(|e| e.to_string())?
        .as_deref()
        != Some("tfwr-compat-v1")
    {
        return Err("missing tfwr-compat-v1 header".into());
    }
    let mut result = Verification {
        assertions: 0,
        categories: BTreeMap::new(),
    };
    let mut random = None;
    let mut queue = TimerQueue::<i32>::new();
    let mut range = None;
    let mut range_iterator: Option<RangeIter> = None;
    let mut ended = false;
    let mut rows = 0;
    for (index, row) in reader.enumerate() {
        let row = row.map_err(|e| e.to_string())?;
        if ended {
            return Err("unexpected data after corpus footer".into());
        }
        let fields: Vec<_> = row.split_whitespace().collect();
        let check = (|| -> Result<bool, String> {
            match fields.as_slice() {
                ["end", expected] => {
                    equal(rows, number::<usize>(expected)?)?;
                    ended = true;
                    return Ok(false);
                }
                ["seconds", input, expected] => {
                    equal(Duration::from_seconds(bits(input)?).0, number(expected)?)?
                }
                ["to_seconds", input, expected] => equal(
                    Duration(number(input)?).seconds().to_bits(),
                    bits(expected)?.to_bits(),
                )?,
                ["ticks", input, expected] => {
                    equal(Duration(number(input)?).timespan_ticks(), number(expected)?)?
                }
                ["add", a, b, expected] => equal(
                    (Duration(number(a)?) + Duration(number(b)?)).0,
                    number(expected)?,
                )?,
                ["sub", a, b, expected] => equal(
                    (Duration(number(a)?) - Duration(number(b)?)).0,
                    number(expected)?,
                )?,
                ["mul", a, b, expected] => {
                    equal((Duration(number(a)?) * bits(b)?).0, number(expected)?)?
                }
                ["div", a, b, expected] => {
                    equal((Duration(number(a)?) / bits(b)?).0, number(expected)?)?
                }
                ["op_duration", speed, expected] => {
                    equal(operation_duration(bits(speed)?).0, number(expected)?)?
                }
                ["growth", input, deviation, expected, nanos] => {
                    let factor = growth_factor(bits(input)?, float(deviation)?);
                    equal(factor.to_bits(), float(expected)?.to_bits())?;
                    equal(
                        Duration::from_seconds(7.0 * factor as f64).0,
                        number(nanos)?,
                    )?;
                }
                ["rng_begin", seed] => {
                    random = Some(MonoRandom::new(number(seed)?));
                    return Ok(false);
                }
                ["rng_next", expected] => equal(
                    random.as_mut().ok_or("rng_begin required")?.next_i32(),
                    number(expected)?,
                )?,
                ["rng_double", expected] => equal(
                    random
                        .as_mut()
                        .ok_or("rng_begin required")?
                        .next_double()
                        .to_bits(),
                    bits(expected)?.to_bits(),
                )?,
                ["rng_below", max, expected] => equal(
                    random
                        .as_mut()
                        .ok_or("rng_begin required")?
                        .below(number(max)?)
                        .map_err(|_| "unexpected invalid range")?,
                    number(expected)?,
                )?,
                ["rng_between", min, max, expected] => equal(
                    random
                        .as_mut()
                        .ok_or("rng_begin required")?
                        .between(number(min)?, number(max)?)
                        .map_err(|_| "unexpected invalid range")?,
                    number(expected)?,
                )?,
                ["rng_invalid_below", max] => equal(
                    random
                        .as_mut()
                        .ok_or("rng_begin required")?
                        .below(number(max)?)
                        .is_err(),
                    true,
                )?,
                ["rng_invalid_between", min, max] => equal(
                    random
                        .as_mut()
                        .ok_or("rng_begin required")?
                        .between(number(min)?, number(max)?)
                        .is_err(),
                    true,
                )?,
                ["rng_bytes", expected] => {
                    if expected.len() % 2 != 0 {
                        return Err("invalid byte string".into());
                    }
                    let mut actual = vec![0; expected.len() / 2];
                    random
                        .as_mut()
                        .ok_or("rng_begin required")?
                        .fill_bytes(&mut actual);
                    let actual: String = actual.iter().map(|x| format!("{x:02X}")).collect();
                    equal(actual, expected.to_string())?;
                }
                ["queue_reset"] => {
                    queue = TimerQueue::new();
                    return Ok(false);
                }
                ["queue_push", id, time] => {
                    queue.push(number(id)?, Duration(number(time)?));
                    return Ok(false);
                }
                ["queue_pop", id, time] => {
                    equal(queue.pop(), Some((number(id)?, Duration(number(time)?))))?
                }
                ["queue_peek", id, time] => equal(
                    queue.peek().map(|(id, time)| (*id, time)),
                    Some((number(id)?, Duration(number(time)?))),
                )?,
                ["queue_empty"] => equal(
                    queue.is_empty() && queue.pop().is_none() && queue.peek().is_none(),
                    true,
                )?,
                ["number_hash", input, expected] => {
                    equal(number_hash(bits(input)?), number(expected)?)?
                }
                ["number_compare", left, right, expected] => {
                    equal(number_compare(bits(left)?, bits(right)?), number(expected)?)?
                }
                ["modulo", left, right, expected] => equal(
                    modulo(bits(left)?, bits(right)?).to_bits(),
                    bits(expected)?.to_bits(),
                )?,
                ["floor_div", left, right, expected] => equal(
                    floor_division(bits(left)?, bits(right)?).to_bits(),
                    bits(expected)?.to_bits(),
                )?,
                ["range_begin", start, end, step, count] => {
                    let new_range = ScriptRange::new(bits(start)?, bits(end)?, bits(step)?)
                        .map_err(|_| "unexpected invalid range")?;
                    equal(new_range.count(), number(count)?)?;
                    range_iterator = Some(new_range.iter());
                    range = Some(new_range);
                }
                ["range_index", index, expected] => equal(
                    range
                        .ok_or("range_begin required")?
                        .index(number(index)?)
                        .map_err(|_| "unexpected invalid index")?
                        .to_bits(),
                    bits(expected)?.to_bits(),
                )?,
                ["range_invalid_index", index] => equal(
                    range
                        .ok_or("range_begin required")?
                        .index(number(index)?)
                        .is_err(),
                    true,
                )?,
                ["range_next", expected] => equal(
                    range_iterator
                        .as_mut()
                        .ok_or("range_begin required")?
                        .next()
                        .ok_or("range exhausted early")?
                        .to_bits(),
                    bits(expected)?.to_bits(),
                )?,
                ["range_iter_end"] => equal(
                    range_iterator
                        .as_mut()
                        .ok_or("range_begin required")?
                        .next()
                        .is_none(),
                    true,
                )?,
                ["range_contains", value, expected, expected_steps] => {
                    let mut steps = 0;
                    equal(
                        range
                            .ok_or("range_begin required")?
                            .contains_number(bits(value)?, &mut steps),
                        number::<u8>(expected)? != 0,
                    )?;
                    equal(steps, number(expected_steps)?)?;
                }
                ["range_invalid_step", step] => {
                    equal(ScriptRange::new(0.0, 1.0, bits(step)?).is_err(), true)?
                }
                _ => return Err("unknown operation or incorrect field count".into()),
            }
            Ok(true)
        })();
        match check {
            Ok(true) => {
                result.assertions += 1;
                *result.categories.entry(fields[0].to_string()).or_default() += 1;
            }
            Ok(false) => (),
            Err(error) => return Err(format!("line {} ({row}): {error}", index + 2)),
        }
        if !ended {
            rows += 1;
        }
    }
    // A truncated or empty capture must not be reported as a complete gate.
    if !ended {
        return Err("missing corpus footer (incomplete capture)".into());
    }
    for required in [
        "seconds",
        "to_seconds",
        "ticks",
        "add",
        "sub",
        "mul",
        "div",
        "op_duration",
        "growth",
        "rng_next",
        "rng_double",
        "rng_below",
        "rng_between",
        "rng_bytes",
        "rng_invalid_below",
        "rng_invalid_between",
        "queue_pop",
        "queue_peek",
        "queue_empty",
        "number_hash",
        "number_compare",
        "modulo",
        "floor_div",
        "range_begin",
        "range_index",
        "range_invalid_index",
        "range_next",
        "range_iter_end",
        "range_contains",
        "range_invalid_step",
    ] {
        if !result.categories.contains_key(required) {
            return Err(format!("incomplete corpus: missing {required}"));
        }
    }
    Ok(result)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn malformed_and_incomplete_evidence_cannot_pass() {
        for input in [
            "",
            "tfwr-compat-v1\n",
            "tfwr-compat-v1\nunknown 1\n",
            "tfwr-compat-v1\nseconds 0 1\n",
            "tfwr-compat-v1\nrng_next 1\n",
        ] {
            assert!(verify(input.as_bytes()).is_err());
        }
    }
}
