//! Complete BMP weights and original culture-sensitive comparison corpus verifier.
use crate::{case::Culture, collation, collation_tables::CONTRACTIONS, verify::Verification};
use std::{collections::BTreeMap, io::BufRead};
fn units(s: &str) -> Result<Vec<u16>, String> {
    if s == "-" {
        return Ok(vec![]);
    }
    if !s.len().is_multiple_of(4) || !s.is_ascii() {
        return Err("invalid collation UTF16".into());
    }
    s.as_bytes()
        .as_chunks::<4>()
        .0
        .iter()
        .map(|s| {
            u16::from_str_radix(std::str::from_utf8(s).map_err(|e| e.to_string())?, 16)
                .map_err(|e| e.to_string())
        })
        .collect()
}
fn culture(s: &str) -> Result<Culture, String> {
    match s {
        "invariant" => Ok(Culture::Invariant),
        "en_gb" => Ok(Culture::EnGb),
        _ => Err("unsupported collation culture".into()),
    }
}
pub fn verify(reader: impl BufRead) -> Result<Verification, String> {
    let mut lines = reader.lines();
    if lines
        .next()
        .transpose()
        .map_err(|e| e.to_string())?
        .as_deref()
        != Some("tfwr-collation-v1")
    {
        return Err("missing collation header".into());
    }
    let mut result = Verification {
        assertions: 0,
        categories: BTreeMap::new(),
    };
    let mut rows = 0;
    let mut next = 0_u32;
    let mut cultures = BTreeMap::<String, usize>::new();
    let mut ended = false;
    for (index, line) in lines.enumerate() {
        if ended {
            return Err("data after collation footer".into());
        }
        let line = line.map_err(|e| e.to_string())?;
        let fields: Vec<_> = line.split_whitespace().collect();
        let category = match fields.as_slice() {
            ["end", count] => {
                if count.parse::<usize>().ok() != Some(rows) {
                    return Err("collation row count mismatch".into());
                }
                ended = true;
                continue;
            }
            ["weight", cp, cat, l1, l2, l3, flags] => {
                let cp = u16::from_str_radix(cp, 16).map_err(|e| e.to_string())?;
                if cp as u32 != next {
                    return Err("collation codeunit domain must be complete ordered".into());
                }
                next += 1;
                let parse = |v: &str| v.parse::<u8>().map_err(|e| e.to_string());
                let want = collation::Weight {
                    category: parse(cat)?,
                    level1: parse(l1)?,
                    level2: parse(l2)?,
                    level3: parse(l3)?,
                    flags: parse(flags)?,
                };
                if collation::weight(cp) != want {
                    return Err(format!("collation weight mismatch U+{cp:04x}"));
                }
                "collation_weights"
            }
            ["culture", name, "0"] => {
                culture(name)?;
                if next != 65536 || cultures.insert((*name).into(), 0).is_some() {
                    return Err("invalid collation culture metadata".into());
                }
                "collation_culture"
            }
            ["contraction", name, source, replacement, "null"] => {
                culture(name)?;
                let index = cultures
                    .get_mut(*name)
                    .ok_or("culture required before contractions")?;
                let (src, repl) = CONTRACTIONS
                    .get(*index)
                    .ok_or("unexpected collation contraction")?;
                if units(source)? != [*src] || units(replacement)? != *repl {
                    return Err("collation contraction mismatch".into());
                }
                *index += 1;
                "collation_contraction"
            }
            ["compare", name, a, b, want] => {
                let c = culture(name)?;
                if cultures.get(*name).copied() != Some(CONTRACTIONS.len()) {
                    return Err("complete culture metadata required".into());
                }
                let got = collation::compare_utf16(&units(a)?, &units(b)?, c);
                let want = want.parse::<i32>().map_err(|e| e.to_string())?;
                if got != want {
                    return Err(format!(
                        "collation line {} {name} {a} {b}: expected {want}, got {got}",
                        index + 2
                    ));
                }
                if c == Culture::Invariant {
                    "collation_invariant"
                } else {
                    "collation_en_gb"
                }
            }
            _ => return Err("invalid collation record".into()),
        };
        result.assertions += 1;
        *result.categories.entry(category.into()).or_default() += 1;
        rows += 1;
    }
    if !ended
        || next != 65536
        || ["invariant", "en_gb"]
            .iter()
            .any(|c| cultures.get(*c).copied() != Some(CONTRACTIONS.len()))
        || ["collation_invariant", "collation_en_gb"]
            .iter()
            .any(|c| result.categories.get(*c).copied().unwrap_or(0) == 0)
    {
        return Err("incomplete collation evidence".into());
    }
    Ok(result)
}
