//! Strict numeric output corpus verifier for the actual two game formats.
use crate::{format, verify::Verification};
use std::{collections::BTreeMap, io::BufRead};
pub fn verify(reader: impl BufRead) -> Result<Verification, String> {
    let mut lines = reader.lines();
    if lines
        .next()
        .transpose()
        .map_err(|e| e.to_string())?
        .as_deref()
        != Some("tfwr-format-v1")
    {
        return Err("missing formatting header".into());
    }
    let mut result = Verification {
        assertions: 0,
        categories: BTreeMap::new(),
    };
    let mut rows = 0;
    let mut ended = false;
    for (index, line) in lines.enumerate() {
        if ended {
            return Err("data after formatting footer".into());
        }
        let line = line.map_err(|e| e.to_string())?;
        let words: Vec<_> = line.split_whitespace().collect();
        if let ["end", count] = words.as_slice() {
            if count.parse::<usize>().ok() != Some(rows) {
                return Err("formatting row count mismatch".into());
            }
            ended = true;
            continue;
        }
        let [bits, nice, general] = words.as_slice() else {
            return Err("invalid formatting record".into());
        };
        let bits = u64::from_str_radix(bits, 16).map_err(|e| e.to_string())?;
        let value = f64::from_bits(bits);
        for (category, got, want) in [
            ("format_nice", format::nice(value), *nice),
            ("format_general", format::general(value), *general),
        ] {
            if got != want {
                return Err(format!(
                    "formatting line {} {category} {bits:016x}: expected {want}, got {got}",
                    index + 2
                ));
            }
            result.assertions += 1;
            *result.categories.entry(category.into()).or_default() += 1;
        }
        rows += 1;
    }
    if !ended || rows == 0 {
        return Err("incomplete formatting corpus".into());
    }
    Ok(result)
}
