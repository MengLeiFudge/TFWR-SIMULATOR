//! Strict original-runtime OpenSimplex corpus consumer.
use crate::{opensimplex::OpenSimplexNoise, verify::Verification};
use std::{collections::BTreeMap, io::BufRead};
fn bits(s: &str) -> Result<u64, String> {
    u64::from_str_radix(s, 16).map_err(|e| e.to_string())
}
pub fn verify(reader: impl BufRead) -> Result<Verification, String> {
    let mut lines = reader.lines();
    if lines
        .next()
        .transpose()
        .map_err(|e| e.to_string())?
        .as_deref()
        != Some("tfwr-noise-v1")
    {
        return Err("missing noise header".into());
    }
    let mut result = Verification {
        assertions: 0,
        categories: BTreeMap::new(),
    };
    let mut noise = None;
    let mut rows = 0;
    let mut ended = false;
    for (index, line) in lines.enumerate() {
        if ended {
            return Err("data after noise footer".into());
        }
        let line = line.map_err(|e| e.to_string())?;
        let words: Vec<_> = line.split_whitespace().collect();
        match words.as_slice() {
            ["end", count] => {
                if count.parse::<usize>().ok() != Some(rows) {
                    return Err("noise row count mismatch".into());
                }
                ended = true;
                continue;
            }
            ["seed", seed, permutation] => {
                let n = OpenSimplexNoise::new(seed.parse().map_err(|_| "invalid noise seed")?);
                let actual = n
                    .permutation()
                    .iter()
                    .map(|b| format!("{b:02x}"))
                    .collect::<String>();
                if !actual.eq_ignore_ascii_case(permutation) {
                    return Err(format!("noise permutation mismatch line {}", index + 2));
                }
                noise = Some(n);
                result.assertions += 1;
                *result
                    .categories
                    .entry("noise_permutation".into())
                    .or_default() += 1;
            }
            ["noise", x, y, z, a, b] => {
                let n = noise.as_ref().ok_or("noise seed required")?;
                let x = f64::from_bits(bits(x)?);
                let y = f64::from_bits(bits(y)?);
                let z = f64::from_bits(bits(z)?);
                for (category, got, want) in [
                    ("noise_two", n.evaluate2(x, y), *a),
                    ("noise_three", n.evaluate3(x, y, z), *b),
                ] {
                    let valid = if want == "error" {
                        got.is_err()
                    } else {
                        matches!(got,Ok(v)if v.to_bits()==bits(want)?)
                    };
                    if !valid {
                        return Err(format!(
                            "noise line {} {category}: expected {want}, got {got:?}",
                            index + 2
                        ));
                    }
                    result.assertions += 1;
                    *result.categories.entry(category.into()).or_default() += 1;
                }
            }
            _ => return Err(format!("invalid noise record line {}", index + 2)),
        }
        rows += 1;
    }
    if !ended
        || ["noise_permutation", "noise_two", "noise_three"]
            .iter()
            .any(|k| result.categories.get(*k).copied().unwrap_or(0) == 0)
    {
        return Err("incomplete noise evidence".into());
    }
    Ok(result)
}
