//! Compatibility with the shipped framework's historical NumberToDouble path.
//! Its truncated integer scaling is observably different from nearest decimal
//! conversion, especially for subnormals and long literals. No host parser is
//! used. Algorithm lineage: .NET CoreCLR Number.cpp, MIT; see notices.

const POW10: [u64; 30] = [
    11529215046068469760,
    14411518807585587200,
    18014398509481984000,
    11258999068426240000,
    14073748835532800000,
    17592186044416000000,
    10995116277760000000,
    13743895347200000000,
    17179869184000000000,
    10737418240000000000,
    13421772800000000000,
    16777216000000000000,
    10485760000000000000,
    13107200000000000000,
    16384000000000000000,
    14757395258967641293,
    11805916207174113035,
    9444732965739290428,
    15111572745182864686,
    12089258196146291749,
    9671406556917033399,
    15474250491067253438,
    12379400392853802751,
    9903520314283042201,
    15845632502852867522,
    12676506002282294018,
    10141204801825835215,
    16225927682921336344,
    12980742146337069075,
    10384593717069655260,
];
const EXP10: [i32; 15] = [4, 7, 10, 14, 17, 20, 24, 27, 30, 34, 37, 40, 44, 47, 50];
const POW16: [u64; 42] = [
    10240000000000000000,
    11368683772161602974,
    12621774483536188886,
    14012984643248170708,
    15557538194652854266,
    17272337110188889248,
    9588073174409622172,
    10644899600020376798,
    11818212630765741798,
    13120851772591970216,
    14567071740625403792,
    16172698447808779622,
    17955302187076837696,
    9967194951097567532,
    11065809325636130658,
    12285516299433008778,
    13639663065038175358,
    15143067982934716296,
    16812182738118149112,
    9332636185032188787,
    10361307573072618722,
    16615349947311448416,
    14965776766268445891,
    13479973333575319909,
    12141680576410806707,
    10936253623915059637,
    9850501549098619819,
    17745086042373215136,
    15983352577617880260,
    14396524142538228461,
    12967236152753103031,
    11679847981112819795,
    10520271803096747049,
    9475818434452569218,
    17070116948172427008,
    15375394465392026135,
    13848924157002783096,
    12474001934591998882,
    11235582092889474480,
    10120112665365530972,
    18230774251475056952,
    16420821625123739930,
];
const EXP16: [i32; 21] = [
    54, 107, 160, 213, 266, 319, 373, 426, 479, 532, 585, 638, 691, 745, 798, 851, 904, 957, 1010,
    1064, 1117,
];

fn multiply(left: u64, right: u64, exponent: &mut i32) -> u64 {
    let high_left = left >> 32;
    let low_left = left as u32 as u64;
    let high_right = right >> 32;
    let low_right = right as u32 as u64;
    let mut result = (high_left * high_right)
        .wrapping_add((high_left * low_right) >> 32)
        .wrapping_add((low_left * high_right) >> 32);
    if result & (1 << 63) == 0 {
        result <<= 1;
        *exponent -= 1;
    }
    result
}

fn assemble(digits: &[u8], scale: i32, negative: bool) -> f64 {
    if digits.is_empty() {
        return 0.0;
    }
    let count = digits.len().min(18);
    let mut mantissa = digits[..count]
        .iter()
        .fold(0_u64, |value, digit| value * 10 + (*digit - b'0') as u64);
    let power = scale - count as i32;
    let absolute = power.unsigned_abs() as usize;
    let sign = if negative { 1_u64 << 63 } else { 0 };
    if absolute >= 352 {
        return f64::from_bits(sign | if power > 0 { 0x7ff0_0000_0000_0000 } else { 0 });
    }
    let shift = mantissa.leading_zeros();
    mantissa <<= shift;
    let mut exponent = 64 - shift as i32;
    let low = absolute & 15;
    if low != 0 {
        exponent += if power < 0 {
            -EXP10[low - 1] + 1
        } else {
            EXP10[low - 1]
        };
        mantissa = multiply(
            mantissa,
            POW10[low + if power < 0 { 15 } else { 0 } - 1],
            &mut exponent,
        );
    }
    let high = absolute >> 4;
    if high != 0 {
        exponent += if power < 0 {
            -EXP16[high - 1] + 1
        } else {
            EXP16[high - 1]
        };
        mantissa = multiply(
            mantissa,
            POW16[high + if power < 0 { 21 } else { 0 } - 1],
            &mut exponent,
        );
    }
    if mantissa & 1024 != 0 {
        let rounded = mantissa.wrapping_add(1023 + ((mantissa >> 11) & 1));
        if rounded < mantissa {
            mantissa = (rounded >> 1) | (1 << 63);
            exponent += 1;
        } else {
            mantissa = rounded;
        }
    }
    exponent += 1022;
    let bits = if exponent <= 0 {
        if exponent == -52 && mantissa >= 0x8000_0000_0000_0058 {
            1
        } else if exponent > -52 {
            mantissa >> (12 - exponent)
        } else {
            0
        }
    } else if exponent < 2047 {
        ((exponent as u64) << 52) + ((mantissa >> 11) & 0x000f_ffff_ffff_ffff)
    } else {
        0x7ff0_0000_0000_0000
    };
    // NumberBufferToDouble canonicalizes all zero results to positive zero.
    if bits == 0 {
        0.0
    } else {
        f64::from_bits(bits | sign)
    }
}

/// Strict ASCII decimal/scientific token conversion. Overflow returns infinity;
/// callers decide whether their original boundary throws or accepts overflow.
pub fn parse(text: &str) -> Option<f64> {
    let bytes = text.as_bytes();
    let mut position = 0;
    let negative = match bytes.first() {
        Some(b'-') => {
            position = 1;
            true
        }
        Some(b'+') => {
            position = 1;
            false
        }
        _ => false,
    };
    let mut digits = Vec::with_capacity(50);
    let mut meaningful = 0;
    let mut scale = 0_i32;
    let mut decimal = false;
    let mut any = false;
    let mut significant = false;
    while let Some(byte) = bytes.get(position).copied() {
        if byte.is_ascii_digit() {
            any = true;
            if byte != b'0' || significant {
                if digits.len() < 50 {
                    digits.push(byte);
                    if byte != b'0' {
                        meaningful = digits.len();
                    }
                }
                if !decimal {
                    scale = scale.wrapping_add(1);
                }
                significant = true;
            } else if decimal {
                scale = scale.wrapping_sub(1);
            }
        } else if byte == b'.' && !decimal {
            decimal = true;
        } else {
            break;
        }
        position += 1;
    }
    if !any {
        return None;
    }
    if matches!(bytes.get(position), Some(b'e' | b'E')) {
        position += 1;
        let inverse = match bytes.get(position) {
            Some(b'-') => {
                position += 1;
                true
            }
            Some(b'+') => {
                position += 1;
                false
            }
            _ => false,
        };
        let begin = position;
        let mut exponent = 0_i32;
        while let Some(byte) = bytes.get(position).copied().filter(u8::is_ascii_digit) {
            exponent = if exponent >= 9999 {
                9999
            } else {
                let candidate = exponent * 10 + (byte - b'0') as i32;
                if candidate > 1000 { 9999 } else { candidate }
            };
            position += 1;
        }
        if begin == position {
            return None;
        }
        scale = scale.wrapping_add(if inverse { -exponent } else { exponent });
    }
    if position != bytes.len() {
        return None;
    }
    digits.truncate(meaningful);
    Some(assemble(&digits, scale, negative))
}

pub fn parse_literal(text: &str) -> Option<f64> {
    if !text
        .bytes()
        .all(|byte| byte.is_ascii_digit() || byte == b'.')
    {
        return None;
    }
    parse(text)
}
