//! Mono SimpleCollator for the two audited cultures and CompareOptions.None.
//! Copyright (C) 2005 Novell, Inc.; translated under MIT, see THIRD_PARTY_NOTICES.md.
//! The en-GB and invariant tables have the same 35 single-unit expansions, no
//! CJK override, no level-two remapping, and no French reverse-secondary sort.
use crate::{
    case::Culture,
    collation_tables::{CONTRACTIONS, WEIGHTS},
};
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Weight {
    pub category: u8,
    pub level1: u8,
    pub level2: u8,
    pub level3: u8,
    pub flags: u8,
}
pub fn weight(unit: u16) -> Weight {
    let i = WEIGHTS.partition_point(|r| r.0 <= unit) - 1;
    let (start, end, initial, delta) = WEIGHTS[i];
    debug_assert!(unit <= end);
    let packed = ((initial as i64) + delta * ((unit - start) as i64)) as u64;
    Weight {
        category: packed as u8,
        level1: (packed >> 8) as u8,
        level2: (packed >> 16) as u8,
        level3: (packed >> 24) as u8,
        flags: (packed >> 32) as u8,
    }
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Extender {
    None,
    Simple,
    Voiced,
    Conditional,
    Buggy,
}
fn extender(unit: u16) -> Extender {
    if !(0x3005..=0xff70).contains(&unit) {
        return Extender::None;
    }
    if unit >= 0xfe7c {
        match unit {
            0xfe7c | 0xfe7d => return Extender::Simple,
            0xff70 => return Extender::Conditional,
            0xff9e | 0xff9f => return Extender::Voiced,
            _ => {}
        }
    }
    if unit > 0x30fe {
        return Extender::None;
    }
    match unit {
        0x3005 => Extender::Buggy,
        0x3031 | 0x3032 | 0x309d | 0x30fd => Extender::Simple,
        0x309e | 0x30fe => Extender::Voiced,
        0x30fc => Extender::Conditional,
        _ => Extender::None,
    }
}
fn second(unit: u16, ext: Extender) -> u8 {
    match ext {
        Extender::Buggy => 5,
        Extender::Conditional => 0,
        _ => weight(unit).level2,
    }
}
fn filtered_extender(unit: u16, ext: Extender) -> u16 {
    let w = weight(unit);
    if ext == Extender::Conditional && w.flags & 4 != 0 {
        let half = w.flags & 32 != 0;
        let katakana = w.flags & 16 == 0;
        if let 2..=6 = w.level1 & 7 {
            return if half {
                0xff71 + u16::from((w.level1 & 7) - 2)
            } else if katakana {
                0x30a2 + u16::from((w.level1 & 7) - 2) * 2
            } else {
                0x3042 + u16::from((w.level1 & 7) - 2) * 2
            };
        }
    }
    unit
}
fn dash(ext: Extender) -> i32 {
    match ext {
        Extender::None => 3,
        Extender::Conditional => 5,
        _ => 4,
    }
}
fn contraction(unit: u16) -> Option<&'static [u16]> {
    CONTRACTIONS
        .binary_search_by_key(&unit, |r| r.0)
        .ok()
        .map(|i| CONTRACTIONS[i].1)
}
#[derive(Clone, Copy)]
struct Saved<'a> {
    text: &'a [u16],
    index: usize,
    start: usize,
    end: usize,
    quick: usize,
}
struct Cursor<'a> {
    text: &'a [u16],
    index: usize,
    start: usize,
    end: usize,
    quick: usize,
    escape: Option<Saved<'a>>,
    prev: Option<u16>,
    key: [u8; 4],
}
impl<'a> Cursor<'a> {
    fn new(text: &'a [u16]) -> Self {
        let mut index = 0;
        while index < text.len() && extender(text[index]) != Extender::None {
            index += 1;
        }
        Self {
            text,
            index,
            start: 0,
            end: text.len(),
            quick: index,
            escape: None,
            prev: None,
            key: [0; 4],
        }
    }
    fn skip_ignorables(&mut self) {
        while self.index < self.end && weight(self.text[self.index]).flags & 1 != 0 {
            self.index += 1;
        }
    }
    fn restore(&mut self) -> bool {
        if let Some(saved) = self.escape.take() {
            self.text = saved.text;
            self.index = saved.index;
            self.start = saved.start;
            self.end = saved.end;
            self.quick = saved.quick;
            true
        } else {
            false
        }
    }
    fn expand(&mut self, replacement: &'static [u16]) {
        assert!(self.escape.is_none(), "audited expansions do not nest");
        self.escape = Some(Saved {
            text: self.text,
            index: self.index + 1,
            start: self.start,
            end: self.end,
            quick: self.quick,
        });
        self.text = replacement;
        self.index = 0;
        self.start = 0;
        self.end = replacement.len();
        self.quick = 0;
    }
    fn punctuation_position(&self, current: usize) -> i32 {
        if let Some(saved) = self.escape {
            (saved.index - saved.start) as i32
        } else {
            (current - self.start) as i32
        }
    }
    fn fill(&mut self, unit: u16, w: Weight, ext: Extender, level: i32) -> bool {
        self.key[0] = w.category;
        self.key[1] = w.level1;
        if level > 1 {
            self.key[2] = second(unit, ext);
        }
        if level > 2 {
            self.key[3] = w.level3;
        }
        if w.category > 1 {
            self.prev = Some(unit);
        }
        level > 3 && w.flags & 4 != 0
    }
    fn marks(&mut self) {
        while self.index < self.end {
            let w = weight(self.text[self.index]);
            if w.category != 1 {
                break;
            }
            if self.key[2] == 0 {
                self.key[2] = 2;
            }
            self.key[2] = self.key[2].wrapping_add(w.level2);
            self.index += 1;
        }
    }
}
/// Exact sign returned by the original culture-sensitive string comparison.
/// Both enum cultures are supported; this API deliberately exposes no other options.
pub fn compare_utf16(a: &[u16], b: &[u16], _culture: Culture) -> i32 {
    let mut a = Cursor::new(a);
    let mut b = Cursor::new(b);
    let mut result = 0_i32;
    let mut level = 5;
    let (mut at_a, mut at_b) = (-1_i32, -1_i32);
    let (mut val_a, mut val_b) = (0_i32, 0_i32);
    let (mut ext_a, mut ext_b) = (Extender::None, Extender::None);
    loop {
        a.skip_ignorables();
        b.skip_ignorables();
        if a.index >= a.end {
            if a.restore() {
                continue;
            }
            break;
        }
        if b.index >= b.end {
            if b.restore() {
                continue;
            }
            break;
        }
        if a.quick < a.index && b.quick < b.index {
            while a.index < a.end && b.index < b.end && a.text[a.index] == b.text[b.index] {
                a.index += 1;
                b.index += 1;
            }
            if a.index == a.end || b.index == b.end {
                continue;
            }
            let back_a = a.quick;
            let back_b = b.quick;
            a.quick = a.index;
            b.quick = b.index;
            a.index -= 1;
            b.index -= 1;
            while a.index > back_a && weight(a.text[a.index]).category == 1 {
                a.index -= 1;
            }
            while b.index > back_b && weight(b.text[b.index]).category == 1 {
                b.index -= 1;
            }
            // All audited contractions are one unit: every unit is safe for backtracking.
        }
        let cur_a = a.index;
        let cur_b = b.index;
        let mut ua = a.text[a.index];
        let mut ub = b.text[b.index];
        ext_a = extender(ua);
        if ext_a != Extender::None {
            if let Some(prev) = a.prev {
                ua = filtered_extender(prev, ext_a);
            } else {
                a.index += 1;
                continue;
            }
        }
        ext_b = extender(ub);
        if ext_b != Extender::None {
            if let Some(prev) = b.prev {
                ub = filtered_extender(prev, ext_b);
            } else {
                b.index += 1;
                continue;
            }
        }
        let wa = weight(ua);
        let wb = weight(ub);
        if wa.category == 6 {
            if level == 5 {
                at_a = a.punctuation_position(cur_a);
                val_a = (wa.level1 as i32).wrapping_shl(8 + u32::from(wa.level3));
            }
            a.prev = Some(ua);
            a.index += 1;
        }
        if wb.category == 6 {
            if level == 5 {
                at_b = b.punctuation_position(cur_b);
                val_b = (wb.level1 as i32).wrapping_shl(8 + u32::from(wb.level3));
            }
            b.prev = Some(ub);
            b.index += 1;
        }
        if wa.category == 6 || wb.category == 6 {
            if level == 5 {
                if val_a == val_b {
                    at_a = -1;
                    at_b = -1;
                    val_a = 0;
                    val_b = 0;
                } else {
                    level = 4;
                }
            }
            continue;
        }
        if ext_a == Extender::None
            && let Some(replacement) = contraction(ua)
        {
            a.expand(replacement);
            continue;
        }
        let special_a = a.fill(ua, wa, ext_a, level);
        if ext_b == Extender::None
            && let Some(replacement) = contraction(ub)
        {
            b.expand(replacement);
            continue;
        }
        let special_b = b.fill(ub, wb, ext_b, level);
        b.index += 1;
        a.index += 1;
        a.marks();
        b.marks();
        let primary = (a.key[0] as i32) - (b.key[0] as i32);
        let primary = if primary != 0 {
            primary
        } else {
            (a.key[1] as i32) - (b.key[1] as i32)
        };
        if primary != 0 {
            return primary.signum();
        }
        if level == 1 {
            continue;
        }
        let secondary = (a.key[2] as i32) - (b.key[2] as i32);
        if secondary != 0 {
            result = secondary;
            level = 1;
            continue;
        }
        if level == 2 {
            continue;
        }
        let tertiary = (a.key[3] as i32) - (b.key[3] as i32);
        if tertiary != 0 {
            result = tertiary;
            level = 2;
            continue;
        }
        if level == 3 {
            continue;
        }
        if special_a != special_b {
            result = if special_a { 1 } else { -1 };
            level = 3;
            continue;
        }
        if special_a {
            let mut difference = i32::from(wa.flags & 8 == 0) - i32::from(wb.flags & 8 == 0);
            if difference == 0 {
                difference = dash(ext_a) - dash(ext_b);
            }
            if difference == 0 {
                difference = i32::from(wa.flags & 16 != 0) - i32::from(wb.flags & 16 != 0);
            }
            if difference == 0 {
                difference = i32::from(wa.flags & 32 == 0) - i32::from(wb.flags & 32 == 0);
            }
            if difference != 0 {
                result = difference;
                level = 3;
                continue;
            }
        }
    }
    if result != 0 && level > 2 {
        while a.index < a.end && b.index < b.end {
            let ua = a.text[a.index];
            let ub = b.text[b.index];
            if weight(ua).flags & 2 == 0 || weight(ub).flags & 2 == 0 {
                break;
            }
            result = (second(ua, ext_a) as i32) - (second(ub, ext_b) as i32);
            if result != 0 {
                break;
            }
            a.index += 1;
            b.index += 1;
            ext_a = Extender::None;
            ext_b = Extender::None;
        }
    }
    if level == 1 && result != 0 {
        while a.index < a.end && weight(a.text[a.index]).flags & 2 != 0 {
            a.index += 1;
        }
        while b.index < b.end && weight(b.text[b.index]).flags & 2 != 0 {
            b.index += 1;
        }
    }
    if result == 0 {
        result = if at_a < 0 && at_b >= 0 {
            -1
        } else if at_b < 0 && at_a >= 0 {
            1
        } else {
            let d = at_a.wrapping_sub(at_b);
            if d == 0 { val_a.wrapping_sub(val_b) } else { d }
        };
    }
    (if a.index != a.end {
        1
    } else if b.index == b.end {
        result
    } else {
        -1
    })
    .signum()
}
pub fn compare(a: &str, b: &str, culture: Culture) -> i32 {
    compare_utf16(
        &a.encode_utf16().collect::<Vec<_>>(),
        &b.encode_utf16().collect::<Vec<_>>(),
        culture,
    )
}
