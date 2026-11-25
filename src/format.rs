//! Original System.Number display formats used by script values and ranges.
//! The initial 15 significant decimal digits and subsequent half-up rounding
//! follow the audited runtime. No libc or managed formatter is invoked.
struct Number {
    digits: Vec<u8>,
    scale: i32,
    negative: bool,
}
impl Number {
    fn new(value: f64) -> Self {
        let s = format!("{:.14e}", value.abs());
        let (sig, exponent) = s.split_once('e').unwrap();
        let mut digits: Vec<u8> = sig.bytes().filter(|b| *b != b'.').collect();
        let scale = exponent.parse::<i32>().unwrap() + 1;
        // Rust scientific formatting rounds exact decimal ties to even. The original
        // ecvt rounds ties away from zero. Test a tie using integer factorization:
        // x = odd * 2^e; 2*x/10^k must be an odd integer, k=scale-15.
        // Its residue modulo four tells whether the even rounding went downward.
        let bits = value.to_bits() & 0x7fffffffffffffff;
        let exp = (bits >> 52) as i32;
        let mant = (bits & 0xfffffffffffff) | if exp == 0 { 0 } else { 1 << 52 };
        if mant != 0 {
            let zeros = mant.trailing_zeros();
            let odd = mant >> zeros;
            let e = (if exp == 0 { -1074 } else { exp - 1075 }) + zeros as i32;
            let k = scale - 15;
            if e == k - 1 {
                let quotient = if k <= 0 {
                    Some(odd)
                } else if k <= 22 {
                    let divisor = 5_u64.pow(k as u32);
                    if odd.is_multiple_of(divisor) {
                        Some(odd / divisor)
                    } else {
                        None
                    }
                } else {
                    None
                };
                if quotient.is_some_and(|q| q & 3 == 1) {
                    *digits.last_mut().unwrap() += 1;
                }
            }
        }
        Self {
            digits,
            scale,
            negative: value.is_sign_negative(),
        }
    }
    fn round(&mut self, pos: i32) {
        let mut i = 0;
        while i < pos && (i as usize) < self.digits.len() {
            i += 1;
        }
        if i == pos && self.digits.get(i as usize).is_some_and(|d| *d >= b'5') {
            while i > 0 && self.digits[(i - 1) as usize] == b'9' {
                i -= 1;
            }
            if i > 0 {
                self.digits[(i - 1) as usize] += 1;
            } else {
                self.scale += 1;
                self.digits[0] = b'1';
                i = 1;
            }
        } else {
            while i > 0 && self.digits[(i - 1) as usize] == b'0' {
                i -= 1;
            }
        }
        self.digits.truncate(i as usize);
        if i == 0 {
            self.scale = 0;
            self.negative = false;
        }
    }
    fn fixed(&self) -> String {
        let mut out = String::new();
        if self.negative {
            out.push('-');
        }
        let len = self.digits.len() as i32;
        if self.scale > 0 {
            for i in 0..self.scale {
                out.push(self.digits.get(i as usize).copied().unwrap_or(b'0') as char);
            }
        } else {
            out.push('0');
        }
        if len > self.scale {
            out.push('.');
            for _ in self.scale..0 {
                out.push('0');
            }
            for i in self.scale.max(0)..len {
                out.push(self.digits[i as usize] as char);
            }
        }
        out
    }
}
fn special(value: f64) -> Option<String> {
    if value.is_nan() {
        Some("NaN".into())
    } else if value == f64::INFINITY {
        Some("Infinity".into())
    } else if value == f64::NEG_INFINITY {
        Some("-Infinity".into())
    } else {
        None
    }
}
/// CodeUtilities.ToNiceString(PyNumber): invariant custom format `0.##`.
pub fn nice(value: f64) -> String {
    if let Some(s) = special(value) {
        return s;
    }
    let mut n = Number::new(value);
    n.round(n.scale + 2);
    n.fixed()
}
/// Double.ToString() under the explicit original en-GB/invariant number culture.
pub fn general(value: f64) -> String {
    if let Some(s) = special(value) {
        return s;
    }
    let mut n = Number::new(value);
    n.round(15);
    if n.scale > 15 || n.scale < -3 {
        let mut out = String::new();
        if n.negative {
            out.push('-');
        }
        out.push(n.digits[0] as char);
        if n.digits.len() > 1 {
            out.push('.');
            for d in &n.digits[1..] {
                out.push(*d as char);
            }
        }
        let e = n.scale - 1;
        out.push('E');
        out.push(if e < 0 { '-' } else { '+' });
        out.push_str(&format!("{:02}", e.abs()));
        out
    } else {
        n.fixed()
    }
}
