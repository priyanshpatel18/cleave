//! Fixed-point math for on-chain Black-Scholes (WAD = 1e9 reals, i128).
//! Intermediate products stay within i128 for our option-pricing input ranges.

use crate::errors::CleaveError;
use anchor_lang::prelude::*;

pub const WAD: i128 = 1_000_000_000; // 1e9
const LN2: i128 = 693_147_181; // ln(2) * 1e9
const SQRT_2PI: i128 = 2_506_628_275; // sqrt(2*pi) * 1e9

pub fn wmul(a: i128, b: i128) -> i128 {
    a * b / WAD
}
pub fn wdiv(a: i128, b: i128) -> Result<i128> {
    require!(b != 0, CleaveError::MathOverflow);
    Ok(a * WAD / b)
}

pub fn isqrt(n: u128) -> u128 {
    if n == 0 {
        return 0;
    }
    let mut x = n;
    let mut y = (x + 1) / 2;
    while y < x {
        x = y;
        y = (x + n / x) / 2;
    }
    x
}

/// sqrt of a wad value, returned as a wad (so `wmul(r, r) ≈ x`).
pub fn wsqrt(x: i128) -> i128 {
    if x <= 0 {
        return 0;
    }
    isqrt((x as u128) * (WAD as u128)) as i128
}

/// Test-only counter for `wexp` calls (a proxy for transcendental CU cost).
#[cfg(test)]
pub static WEXP_CALLS: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

/// e^x for x in wad. Range-reduced: x = k*ln2 + r, e^x = 2^k * e^r.
pub fn wexp(x: i128) -> i128 {
    #[cfg(test)]
    WEXP_CALLS.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    // Clamp to avoid overflow; e^41 already exceeds our domain.
    let xc = x.clamp(-41 * WAD, 41 * WAD);
    let mut k = xc / LN2;
    let mut r = xc - k * LN2;
    if r > LN2 / 2 {
        k += 1;
        r -= LN2;
    } else if r < -LN2 / 2 {
        k -= 1;
        r += LN2;
    }
    // e^r via Taylor (r in [-ln2/2, ln2/2]).
    let mut term = WAD;
    let mut sum = WAD;
    for i in 1..=12i128 {
        term = wmul(term, r) / i;
        sum += term;
    }
    // multiply by 2^k
    if k >= 0 {
        let mut out = sum;
        for _ in 0..k {
            out *= 2;
        }
        out
    } else {
        let mut out = sum;
        for _ in 0..(-k) {
            out /= 2;
        }
        out
    }
}

/// ln(x) for x>0 in wad. x = m*2^e with m in [1,2); ln = e*ln2 + ln(m).
pub fn wln(x: i128) -> Result<i128> {
    require!(x > 0, CleaveError::MathOverflow);
    let mut m = x;
    let mut e: i128 = 0;
    while m >= 2 * WAD {
        m /= 2;
        e += 1;
    }
    while m < WAD {
        m *= 2;
        e -= 1;
    }
    // ln(m) = 2*atanh(u), u = (m-1)/(m+1), m in [1,2).
    let u = wdiv(m - WAD, m + WAD)?;
    let u2 = wmul(u, u);
    let mut termu = u;
    let mut sum = u;
    for i in (3..=15i128).step_by(2) {
        termu = wmul(termu, u2);
        sum += termu / i;
    }
    Ok(e * LN2 + 2 * sum)
}

pub fn norm_pdf(x: i128) -> i128 {
    let e = wexp(-wmul(x, x) / 2);
    wdiv(e, SQRT_2PI).unwrap_or(0)
}

/// Standard normal CDF via Abramowitz–Stegun 7.1.26 (|err| < 1.5e-7).
pub fn norm_cdf(x: i128) -> i128 {
    let neg = x < 0;
    let z = if neg { -x } else { x };
    // t = 1 / (1 + p*z), p = 0.2316419
    let p = 231_641_900i128;
    let t = wdiv(WAD, WAD + wmul(p, z)).unwrap_or(0);
    let a1 = 319_381_530i128;
    let a2 = -356_563_782i128;
    let a3 = 1_781_477_937i128;
    let a4 = -1_821_255_978i128;
    let a5 = 1_330_274_429i128;
    let mut poly = a5;
    poly = wmul(poly, t) + a4;
    poly = wmul(poly, t) + a3;
    poly = wmul(poly, t) + a2;
    poly = wmul(poly, t) + a1;
    poly = wmul(poly, t);
    let cdf_pos = WAD - wmul(norm_pdf(z), poly);
    if neg {
        WAD - cdf_pos
    } else {
        cdf_pos
    }
}
