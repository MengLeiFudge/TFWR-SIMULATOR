//! OpenSimplex 2014 two/three-dimensional noise, preserving original operation order.
//! Algorithm Kurt Spencer; C# refactor digitalshadow, Unlicense. See THIRD_PARTY_NOTICES.md.
use crate::{numeric::mono_i32, opensimplex_tables::*};
use std::{fmt, sync::OnceLock};
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Error(pub &'static str);
impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.0.fmt(f)
    }
}
impl std::error::Error for Error {}
#[derive(Clone, Debug)]
pub struct OpenSimplexNoise {
    perm: [u8; 256],
    perm2: [u8; 256],
    perm3: [u8; 256],
}
#[derive(Clone, Copy)]
struct Contribution<const N: usize> {
    delta: [f64; N],
    offset: [i32; N],
}
fn contributions<const N: usize>(
    rows: &[&[impl AsRef<[i32]>]],
    squish: f64,
) -> Vec<Vec<Contribution<N>>> {
    rows.iter()
        .map(|row| {
            row.iter()
                .map(|r| {
                    let r = r.as_ref();
                    let offset = std::array::from_fn(|j| r[j + 1]);
                    let delta = std::array::from_fn(|j| (-offset[j]) as f64 - r[0] as f64 * squish);
                    Contribution { delta, offset }
                })
                .collect()
        })
        .collect()
}
fn floor(x: f64) -> i32 {
    let i = mono_i32(x);
    if x < (i as f64) { i.wrapping_sub(1) } else { i }
}
impl OpenSimplexNoise {
    pub fn new(mut seed: i64) -> Self {
        let mut source = std::array::from_fn::<_, 256, _>(|j| j as u8);
        let mut perm = [0; 256];
        let mut perm2 = [0; 256];
        let mut perm3 = [0; 256];
        let advance = |n: i64| {
            n.wrapping_mul(6364136223846793005)
                .wrapping_add(1442695040888963407)
        };
        for _ in 0..3 {
            seed = advance(seed);
        }
        for i in (0..256).rev() {
            seed = advance(seed);
            let mut r = seed.wrapping_add(31) % ((i + 1) as i64);
            if r < 0 {
                r += (i + 1) as i64;
            }
            let r = r as usize;
            perm[i] = source[r];
            perm2[i] = perm[i] & 0x0e;
            perm3[i] = (perm[i] % 24) * 3;
            source[r] = source[i];
        }
        Self { perm, perm2, perm3 }
    }
    pub fn permutation(&self) -> &[u8; 256] {
        &self.perm
    }
    pub fn evaluate2(&self, x: f64, y: f64) -> Result<f64, Error> {
        static ROWS: OnceLock<Vec<Vec<Contribution<2>>>> = OnceLock::new();
        let rows = ROWS.get_or_init(|| contributions(&CONTRIBUTIONS_2, 0.366025403784439));
        let stretch = (x + y) * -0.211324865405187;
        let xs = x + stretch;
        let ys = y + stretch;
        let xb = floor(xs);
        let yb = floor(ys);
        let squish = xb.wrapping_add(yb) as f64 * 0.366025403784439;
        let dx = x - (xb as f64 + squish);
        let dy = y - (yb as f64 + squish);
        let xi = xs - xb as f64;
        let yi = ys - yb as f64;
        let sum = xi + yi;
        let hash = mono_i32(xi - yi + 1.0)
            | mono_i32(sum).wrapping_shl(1)
            | mono_i32(sum + yi).wrapping_shl(2)
            | mono_i32(sum + xi).wrapping_shl(4);
        let slot = *LOOKUP_2
            .get(hash as usize)
            .ok_or(Error("noise2_lookup_out_of_range"))?;
        if slot == 255 {
            return Ok(0.0);
        }
        let mut value = 0.0;
        for c in &rows[slot as usize] {
            let dx = dx + c.delta[0];
            let dy = dy + c.delta[1];
            let mut attenuation = 2.0 - dx * dx - dy * dy;
            if attenuation > 0.0 {
                let px = xb.wrapping_add(c.offset[0]);
                let py = yb.wrapping_add(c.offset[1]);
                let i = self.perm2
                    [((self.perm[(px & 255) as usize] as i32).wrapping_add(py) & 255) as usize]
                    as usize;
                let part = GRADIENTS_2[i] * dx + GRADIENTS_2[i + 1] * dy;
                attenuation *= attenuation;
                value += (attenuation * attenuation) * part;
            }
        }
        Ok(value * (1.0 / 47.0))
    }
    pub fn evaluate3(&self, x: f64, y: f64, z: f64) -> Result<f64, Error> {
        static ROWS: OnceLock<Vec<Vec<Contribution<3>>>> = OnceLock::new();
        let rows = ROWS.get_or_init(|| contributions(&CONTRIBUTIONS_3, 1.0 / 3.0));
        let stretch = ((x + y) + z) * (-1.0 / 6.0);
        let xs = x + stretch;
        let ys = y + stretch;
        let zs = z + stretch;
        let xb = floor(xs);
        let yb = floor(ys);
        let zb = floor(zs);
        let squish = xb.wrapping_add(yb).wrapping_add(zb) as f64 * (1.0 / 3.0);
        let dx = x - (xb as f64 + squish);
        let dy = y - (yb as f64 + squish);
        let dz = z - (zb as f64 + squish);
        let xi = xs - xb as f64;
        let yi = ys - yb as f64;
        let zi = zs - zb as f64;
        let sum = (xi + yi) + zi;
        let hash = mono_i32(yi - zi + 1.0)
            | mono_i32(xi - yi + 1.0).wrapping_shl(1)
            | mono_i32(xi - zi + 1.0).wrapping_shl(2)
            | mono_i32(sum).wrapping_shl(3)
            | mono_i32(sum + zi).wrapping_shl(5)
            | mono_i32(sum + yi).wrapping_shl(7)
            | mono_i32(sum + xi).wrapping_shl(9);
        let slot = *LOOKUP_3
            .get(hash as usize)
            .ok_or(Error("noise3_lookup_out_of_range"))?;
        if slot == 255 {
            return Ok(0.0);
        }
        let mut value = 0.0;
        for c in &rows[slot as usize] {
            let dx = dx + c.delta[0];
            let dy = dy + c.delta[1];
            let dz = dz + c.delta[2];
            let mut attenuation = ((2.0 - dx * dx) - dy * dy) - dz * dz;
            if attenuation > 0.0 {
                let px = xb.wrapping_add(c.offset[0]);
                let py = yb.wrapping_add(c.offset[1]);
                let pz = zb.wrapping_add(c.offset[2]);
                let p = self.perm
                    [((self.perm[(px & 255) as usize] as i32).wrapping_add(py) & 255) as usize];
                let i = self.perm3[((p as i32).wrapping_add(pz) & 255) as usize] as usize;
                let part =
                    (GRADIENTS_3[i] * dx + GRADIENTS_3[i + 1] * dy) + GRADIENTS_3[i + 2] * dz;
                attenuation *= attenuation;
                value += (attenuation * attenuation) * part;
            }
        }
        Ok(value * (1.0 / 103.0))
    }
}
