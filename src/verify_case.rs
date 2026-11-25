//! Complete BMP mapping and original UTF16 string casing corpus validator.
use crate::{
    case::{self, Culture},
    verify::Verification,
};
use std::{collections::BTreeMap, io::BufRead};
fn unit(s: &str) -> Result<u16, String> {
    u16::from_str_radix(s, 16).map_err(|e| e.to_string())
}
fn units(s: &str) -> Result<Vec<u16>, String> {
    if !s.len().is_multiple_of(4) {
        return Err("invalid case UTF16".into());
    }
    s.as_bytes()
        .as_chunks::<4>()
        .0
        .iter()
        .map(|s| unit(std::str::from_utf8(s).map_err(|_| "invalid case ASCII")?))
        .collect()
}
pub fn verify(reader: impl BufRead) -> Result<Verification, String> {
    let mut lines = reader.lines();
    if lines
        .next()
        .transpose()
        .map_err(|e| e.to_string())?
        .as_deref()
        != Some("tfwr-case-v1")
    {
        return Err("missing case header".into());
    }
    let mut result = Verification {
        assertions: 0,
        categories: BTreeMap::new(),
    };
    let mut next = 0_u32;
    let mut strings = 0;
    let mut ended = false;
    for line in lines {
        if ended {
            return Err("data after case footer".into());
        }
        let line = line.map_err(|e| e.to_string())?;
        let w: Vec<_> = line.split_whitespace().collect();
        if w == ["end", "65536", "4"] {
            if next != 65536 || strings != 4 {
                return Err("incomplete case domain".into());
            }
            ended = true;
            continue;
        }
        if let ["string", x, il, iu, gl, gu] = w.as_slice() {
            if next != 65536 {
                return Err("case character domain incomplete".into());
            }
            let x = units(x)?;
            for (name, got, want) in [
                (
                    "case_string_lower_invariant",
                    case::lower_utf16(&x, Culture::Invariant),
                    *il,
                ),
                (
                    "case_string_upper_invariant",
                    case::upper_utf16(&x, Culture::Invariant),
                    *iu,
                ),
                (
                    "case_string_lower_gb",
                    case::lower_utf16(&x, Culture::EnGb),
                    *gl,
                ),
                (
                    "case_string_upper_gb",
                    case::upper_utf16(&x, Culture::EnGb),
                    *gu,
                ),
            ] {
                if got != units(want)? {
                    return Err(format!("case string mismatch {name}"));
                }
                result.assertions += 1;
                *result.categories.entry(name.into()).or_default() += 1;
            }
            strings += 1;
            continue;
        }
        let [cp, il, iu, gl, gu] = w.as_slice() else {
            return Err("invalid case record".into());
        };
        let cp = unit(cp)?;
        if cp as u32 != next {
            return Err("case code unit domain must be complete ordered".into());
        }
        next += 1;
        for (name, got, want) in [
            (
                "case_lower_invariant",
                case::lower_unit(cp, Culture::Invariant),
                *il,
            ),
            (
                "case_upper_invariant",
                case::upper_unit(cp, Culture::Invariant),
                *iu,
            ),
            ("case_lower_gb", case::lower_unit(cp, Culture::EnGb), *gl),
            ("case_upper_gb", case::upper_unit(cp, Culture::EnGb), *gu),
        ] {
            if got != unit(want)? {
                return Err(format!("case mismatch {name} U+{cp:04x}"));
            }
            result.assertions += 1;
            *result.categories.entry(name.into()).or_default() += 1;
        }
    }
    if !ended {
        return Err("incomplete case corpus".into());
    }
    Ok(result)
}
