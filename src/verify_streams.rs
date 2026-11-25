//! Strict original-runtime stream corpus validator; no fixture is embedded.
use crate::{
    random::MonoRandom,
    streams::{
        self, BufferedCrypto, Entropy, RandomStream, StreamFactory, StreamMode, WorldRandoms,
    },
    verify::Verification,
};
use std::{collections::BTreeMap, io::BufRead, str::FromStr};
fn number<T: FromStr>(value: &str) -> Result<T, String> {
    value
        .parse()
        .map_err(|_| format!("invalid number {value:?}"))
}
fn bits(value: &str) -> Result<u64, String> {
    u64::from_str_radix(value, 16).map_err(|error| error.to_string())
}
fn bytes(value: &str) -> Result<Vec<u8>, String> {
    if value == "-" {
        return Ok(vec![]);
    }
    if !value.len().is_multiple_of(2) || !value.bytes().all(|byte| byte.is_ascii_hexdigit()) {
        return Err("invalid hex bytes".into());
    }
    (0..value.len())
        .step_by(2)
        .map(|index| {
            u8::from_str_radix(&value[index..index + 2], 16).map_err(|error| error.to_string())
        })
        .collect()
}
fn equal<T: std::fmt::Debug + PartialEq>(actual: T, expected: T) -> Result<(), String> {
    if actual == expected {
        Ok(())
    } else {
        Err(format!("expected {expected:?}, got {actual:?}"))
    }
}
fn stream<'a>(world: &'a mut WorldRandoms, name: &str) -> Result<&'a mut RandomStream, String> {
    Ok(match name {
        "various" => &mut world.various,
        "maze" => &mut world.maze,
        "snake" => &mut world.snake,
        "cactus" => &mut world.cactus,
        "sunflower" => &mut world.sunflower,
        "pumpkin" => &mut world.pumpkin,
        "poly" => &mut world.poly,
        "random" => &mut world.random,
        "worldgen" => &mut world.worldgen,
        "bamboo" => &mut world.bamboo,
        _ => return Err("unknown world stream".into()),
    })
}

pub fn verify(reader: impl BufRead) -> Result<Verification, String> {
    let mut lines = reader.lines();
    if lines
        .next()
        .transpose()
        .map_err(|error| error.to_string())?
        .as_deref()
        != Some("tfwr-streams-v1")
    {
        return Err("missing tfwr-streams-v1 header".into());
    }
    let mut result = Verification {
        assertions: 0,
        categories: BTreeMap::new(),
    };
    let mut factory: Option<StreamFactory> = None;
    let mut crypto: Option<BufferedCrypto> = None;
    let mut world: Option<WorldRandoms> = None;
    let mut sha: Option<RandomStream> = None;
    let mut rows = 0;
    let mut ended = false;
    for (index, line) in lines.enumerate() {
        if ended {
            return Err("unexpected data after stream corpus footer".into());
        }
        let line = line.map_err(|error| error.to_string())?;
        let fields: Vec<_> = line.split_whitespace().collect();
        let check = (|| -> Result<Option<&str>, String> {
            match fields.as_slice() {
                ["factory", seed] => {
                    if crypto.is_some() || world.is_some() || sha.is_some() {
                        return Err("factory reset during active case".into());
                    }
                    factory = Some(StreamFactory::new(Entropy::seeded(number(seed)?)));
                    return Ok(None);
                }
                ["sha_begin", seed] => {
                    if sha.is_some() {
                        return Err("SHA case not ended".into());
                    }
                    sha = Some(RandomStream::Seeded(MonoRandom::new(number(seed)?)));
                    return Ok(None);
                }
                ["sha", expected] => equal(
                    streams::sha_seed(sha.as_mut().ok_or("sha_begin required")?)
                        .map_err(|error| error.to_string())?,
                    number::<i32>(expected)?,
                )?,
                ["sha_after", expected] => {
                    equal(
                        sha.as_mut()
                            .ok_or("sha_begin required")?
                            .next_i32()
                            .map_err(|error| error.to_string())?,
                        number::<i32>(expected)?,
                    )?;
                    sha = None;
                }
                ["crypto_begin", salt, size, length] => {
                    if crypto.is_some() || world.is_some() {
                        return Err("prior stream case not ended".into());
                    }
                    let stream = factory
                        .as_mut()
                        .ok_or("factory required")?
                        .crypto(number(salt)?, number(size)?)
                        .map_err(|error| error.to_string())?;
                    equal(stream.snapshot().buffer.len(), number::<usize>(length)?)?;
                    crypto = Some(stream);
                }
                ["next", expected] => equal(
                    crypto
                        .as_mut()
                        .ok_or("crypto_begin required")?
                        .next_i32()
                        .map_err(|error| error.to_string())?,
                    number::<i32>(expected)?,
                )?,
                ["double", expected] => equal(
                    crypto
                        .as_mut()
                        .ok_or("crypto_begin required")?
                        .next_double()
                        .map_err(|error| error.to_string())?
                        .to_bits(),
                    bits(expected)?,
                )?,
                ["below", max, expected] => equal(
                    crypto
                        .as_mut()
                        .ok_or("crypto_begin required")?
                        .below(number(max)?)
                        .map_err(|error| error.to_string())?,
                    number::<i32>(expected)?,
                )?,
                ["between", min, max, expected] => equal(
                    crypto
                        .as_mut()
                        .ok_or("crypto_begin required")?
                        .between(number(min)?, number(max)?)
                        .map_err(|error| error.to_string())?,
                    number::<i32>(expected)?,
                )?,
                ["bytes", expected] | ["span_bytes", expected] => {
                    let expected = bytes(expected)?;
                    let mut actual = vec![0; expected.len()];
                    crypto
                        .as_mut()
                        .ok_or("crypto_begin required")?
                        .fill_bytes(&mut actual)
                        .map_err(|error| error.to_string())?;
                    equal(actual, expected)?;
                }
                ["invalid_below", max] => equal(
                    crypto
                        .as_mut()
                        .ok_or("crypto_begin required")?
                        .below(number(max)?)
                        .is_err(),
                    true,
                )?,
                ["invalid_between", min, max] => equal(
                    crypto
                        .as_mut()
                        .ok_or("crypto_begin required")?
                        .between(number(min)?, number(max)?)
                        .is_err(),
                    true,
                )?,
                ["crypto_end", position, salt, filled, calls] => {
                    let state = crypto.take().ok_or("crypto_begin required")?.snapshot();
                    equal(state.position, number::<usize>(position)?)?;
                    equal(state.salt_state, bits(salt)?)?;
                    equal(
                        factory
                            .as_ref()
                            .ok_or("factory required")?
                            .entropy
                            .counters()
                            .map_err(|error| error.to_string())?,
                        (number::<u64>(filled)?, number::<u64>(calls)?),
                    )?;
                }
                ["invalid_buffer", size] => equal(
                    factory
                        .as_mut()
                        .ok_or("factory required")?
                        .crypto(0, number(size)?)
                        .is_err(),
                    true,
                )?,
                ["instances", expected] => equal(
                    factory.as_ref().ok_or("factory required")?.instance_count(),
                    number::<i32>(expected)?,
                )?,
                ["world_begin", seed, mode] => {
                    if crypto.is_some() || world.is_some() {
                        return Err("prior stream case not ended".into());
                    }
                    let mode = match *mode {
                        "0" => StreamMode::Simulation,
                        "1" => StreamMode::Leaderboard,
                        _ => return Err("unknown stream mode".into()),
                    };
                    world = Some(
                        WorldRandoms::new(
                            number(seed)?,
                            mode,
                            factory.as_mut().ok_or("factory required")?,
                        )
                        .map_err(|error| error.to_string())?,
                    );
                }
                ["world_next", name, expected] => equal(
                    stream(world.as_mut().ok_or("world_begin required")?, name)?
                        .next_i32()
                        .map_err(|error| error.to_string())?,
                    number::<i32>(expected)?,
                )?,
                ["world_double", name, expected] => equal(
                    stream(world.as_mut().ok_or("world_begin required")?, name)?
                        .next_double()
                        .map_err(|error| error.to_string())?
                        .to_bits(),
                    bits(expected)?,
                )?,
                ["world_between", name, min, max, expected] => equal(
                    stream(world.as_mut().ok_or("world_begin required")?, name)?
                        .between(number(min)?, number(max)?)
                        .map_err(|error| error.to_string())?,
                    number::<i32>(expected)?,
                )?,
                ["world_bytes", name, expected] => {
                    let expected = bytes(expected)?;
                    let mut actual = vec![0; expected.len()];
                    stream(world.as_mut().ok_or("world_begin required")?, name)?
                        .fill_bytes(&mut actual)
                        .map_err(|error| error.to_string())?;
                    equal(actual, expected)?;
                }
                ["world_primary", expected] => equal(
                    world
                        .as_mut()
                        .ok_or("world_begin required")?
                        .primary
                        .next_i32(),
                    number::<i32>(expected)?,
                )?,
                ["world_chain", expected] => equal(
                    world
                        .as_mut()
                        .ok_or("world_begin required")?
                        .next_leaderboard_seed()
                        .map_err(|error| error.to_string())?,
                    number::<i32>(expected)?,
                )?,
                ["world_end", filled, calls, instances] => {
                    if world.take().is_none() {
                        return Err("world_begin required".into());
                    }
                    let factory = factory.as_ref().ok_or("factory required")?;
                    equal(
                        factory
                            .entropy
                            .counters()
                            .map_err(|error| error.to_string())?,
                        (number::<u64>(filled)?, number::<u64>(calls)?),
                    )?;
                    equal(factory.instance_count(), number::<i32>(instances)?)?;
                }
                ["end", expected] => {
                    if crypto.is_some() || world.is_some() || sha.is_some() {
                        return Err("unfinished stream case".into());
                    }
                    equal(rows, number::<usize>(expected)?)?;
                    ended = true;
                    return Ok(None);
                }
                _ => return Err("unknown stream operation or incorrect field count".into()),
            }
            Ok(Some(match fields[0] {
                "crypto_begin" => "crypto_ctor",
                "crypto_end" => "crypto_state",
                "world_begin" => "world_ctor",
                "world_end" => "world_state",
                other => other,
            }))
        })();
        match check {
            Ok(Some(category)) => {
                result.assertions += 1;
                *result.categories.entry(category.into()).or_default() += 1;
            }
            Ok(None) => (),
            Err(error) => return Err(format!("line {} ({line}): {error}", index + 2)),
        }
        if !ended {
            rows += 1;
        }
    }
    if !ended {
        return Err("missing stream corpus footer".into());
    }
    for required in [
        "sha",
        "sha_after",
        "crypto_ctor",
        "next",
        "double",
        "below",
        "between",
        "bytes",
        "span_bytes",
        "crypto_state",
        "invalid_buffer",
        "instances",
        "world_ctor",
        "world_next",
        "world_double",
        "world_between",
        "world_bytes",
        "world_primary",
        "world_chain",
        "world_state",
    ] {
        if !result.categories.contains_key(required) {
            return Err(format!("incomplete stream corpus: missing {required}"));
        }
    }
    Ok(result)
}
