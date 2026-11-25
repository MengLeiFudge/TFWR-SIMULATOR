//! Strict source-bound original runtime math corpus consumer.
use crate::{exact_math, verify::Verification};
use std::{collections::BTreeMap, io::BufRead};
pub fn verify(reader: impl BufRead) -> Result<Verification, String> {
    let mut lines = reader.lines();
    if lines
        .next()
        .transpose()
        .map_err(|e| e.to_string())?
        .as_deref()
        != Some("tfwr-math-v1")
    {
        return Err("missing math corpus header".into());
    }
    let mut result = Verification {
        assertions: 0,
        categories: BTreeMap::new(),
    };
    let mut ended = false;
    for (index, line) in lines.enumerate() {
        if ended {
            return Err("data after math footer".into());
        }
        let line = line.map_err(|e| e.to_string())?;
        let words: Vec<_> = line.split_whitespace().collect();
        if let ["end", count] = words.as_slice() {
            if count.parse::<usize>().ok() != Some(result.assertions) {
                return Err("math row count mismatch".into());
            }
            ended = true;
            continue;
        }
        let [op, a, b, want] = words.as_slice() else {
            return Err(format!("invalid math record {}", index + 2));
        };
        let parse =
            |v: &str| u64::from_str_radix(v, 16).map_err(|_| "invalid math hex".to_string());
        let x = f64::from_bits(parse(a)?);
        let y = f64::from_bits(parse(b)?);
        let expected = parse(want)?;
        let (category, actual) = match *op {
            "pow" => ("pow", exact_math::pow(x, y).to_bits()),
            "ln" => ("ln", exact_math::ln(x).to_bits()),
            "log10" => ("log10", exact_math::log10(x).to_bits()),
            "log" => ("log", exact_math::log(x, y).to_bits()),
            "pow_single" => (
                "pow_single",
                u64::from((exact_math::pow((x as f32) as f64, (y as f32) as f64) as f32).to_bits()),
            ),
            _ => return Err("unknown math operation".into()),
        };
        if actual != expected {
            return Err(format!(
                "math row {} {op}({a},{b}): expected {expected:016x}, got {actual:016x}",
                index + 2
            ));
        }
        result.assertions += 1;
        *result.categories.entry(category.to_string()).or_default() += 1;
    }
    if !ended
        || ["pow", "ln", "log10", "log", "pow_single"]
            .iter()
            .any(|k| result.categories.get(*k).copied().unwrap_or(0) == 0)
    {
        return Err("incomplete math evidence".into());
    }
    Ok(result)
}
