//! Version-bound Mono simple UTF16 casing. A surrogate pair is preserved as two
//! unmapped code units, matching this original runtime's System.String behavior.
use crate::case_bmp::*;
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Culture {
    Invariant,
    EnGb,
}
fn map(unit: u16, ranges: &[(u16, u16, u16, i32)]) -> u16 {
    let index = ranges.partition_point(|r| r.0 <= unit);
    if index == 0 {
        return unit;
    }
    let &(start, end, stride, delta) = &ranges[index - 1];
    if unit <= end && (unit - start).is_multiple_of(stride) {
        ((unit as i32) + delta) as u16
    } else {
        unit
    }
}
pub fn lower_unit(unit: u16, culture: Culture) -> u16 {
    map(
        unit,
        match culture {
            Culture::Invariant => &LOWER_INVARIANT,
            Culture::EnGb => &LOWER_EN_GB,
        },
    )
}
pub fn upper_unit(unit: u16, culture: Culture) -> u16 {
    map(
        unit,
        match culture {
            Culture::Invariant => &UPPER_INVARIANT,
            Culture::EnGb => &UPPER_EN_GB,
        },
    )
}
pub fn lower_utf16(value: &[u16], culture: Culture) -> Vec<u16> {
    value.iter().map(|u| lower_unit(*u, culture)).collect()
}
pub fn upper_utf16(value: &[u16], culture: Culture) -> Vec<u16> {
    value.iter().map(|u| upper_unit(*u, culture)).collect()
}
pub fn lower(value: &str, culture: Culture) -> String {
    // Both cultures map ASCII as `to_ascii_lowercase` does (tested below).
    if value.is_ascii() {
        return value.to_ascii_lowercase();
    }
    let units: Vec<_> = value
        .encode_utf16()
        .map(|u| lower_unit(u, culture))
        .collect();
    String::from_utf16(&units).expect("casing preserves valid UTF16")
}
pub fn upper(value: &str, culture: Culture) -> String {
    if value.is_ascii() {
        return value.to_ascii_uppercase();
    }
    let units: Vec<_> = value
        .encode_utf16()
        .map(|u| upper_unit(u, culture))
        .collect();
    String::from_utf16(&units).expect("casing preserves valid UTF16")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ascii_casing_matches_the_culture_tables() {
        for culture in [Culture::Invariant, Culture::EnGb] {
            for unit in 0..128_u8 {
                let lower = lower_unit(u16::from(unit), culture);
                let upper = upper_unit(u16::from(unit), culture);
                assert_eq!(
                    lower,
                    u16::from(unit.to_ascii_lowercase()),
                    "{unit} {culture:?}"
                );
                assert_eq!(
                    upper,
                    u16::from(unit.to_ascii_uppercase()),
                    "{unit} {culture:?}"
                );
            }
        }
    }
}
