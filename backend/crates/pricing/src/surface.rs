//! IV surface construction and greeks - pure, unit-tested. All math is in human
//! units (price/strike in float USDC, t in years, vol annualised); callers
//! convert to/from micro-USDC and bps at the edges via the helpers here.

use cleave_backend_core::bs::{bs, fit_svi, implied_vol, svi_vol, BsInputs, Greeks, Kind, SmilePoint};

/// Risk-free rate assumed by the surface (matches the program's pricing).
const RATE: f64 = 0.0;

/// Year fraction to expiry, clamped to a tiny positive value so BS never blows up.
pub fn years_to_expiry(expiry_ts: i64, now_ts: i64) -> f64 {
    const SECS_PER_YEAR: f64 = 365.25 * 24.0 * 3600.0;
    let secs = (expiry_ts - now_ts) as f64;
    (secs / SECS_PER_YEAR).max(1e-9)
}

/// Convert a fixed-point micro value to float: `x / 10^decimals`.
pub fn micro_to_float(x: u64, decimals: i32) -> f64 {
    x as f64 / 10f64.powi(decimals)
}

/// Convert a float to fixed-point micro: `round(x * 10^decimals)`, half-up,
/// clamped to >= 0.
pub fn float_to_micro(x: f64, decimals: i32) -> u64 {
    let scaled = x * 10f64.powi(decimals);
    if !scaled.is_finite() || scaled <= 0.0 {
        return 0;
    }
    // round half-up
    scaled.floor() as u64 + if scaled.fract() >= 0.5 { 1 } else { 0 }
}

/// Convert an annualised IV (e.g. 0.65) to basis points, rounded, clamped >= 1.
pub fn iv_to_bps(iv: f64) -> u32 {
    let bps = (iv * 10_000.0).round();
    if !bps.is_finite() || bps < 1.0 {
        return 1;
    }
    bps as u32
}

#[derive(Debug, Clone, Copy)]
pub struct SurfacePoint {
    pub strike: f64,
    pub raw_iv: f64,
    pub svi_iv: f64,
    pub greeks: Greeks,
}

/// Build a smoothed IV surface from a set of market quotes. Each price is
/// inverted to a raw IV (skipping no-arb violations), a raw-SVI smile is fit to
/// the survivors, and a smoothed `svi_iv` + greeks are re-emitted per strike.
pub fn build_surface(
    forward: f64,
    t: f64,
    market_prices: &[(f64, f64, Kind)],
) -> Vec<SurfacePoint> {
    // Invert each price to an implied vol; keep only the strikes that resolve.
    let mut raw: Vec<(f64, f64, Kind)> = Vec::with_capacity(market_prices.len());
    for &(strike, price, kind) in market_prices {
        if let Some(iv) = implied_vol(price, forward, strike, t, kind, RATE) {
            raw.push((strike, iv, kind));
        }
    }
    if raw.is_empty() {
        return Vec::new();
    }

    let smile: Vec<SmilePoint> = raw
        .iter()
        .map(|&(strike, iv, _)| SmilePoint { strike, iv })
        .collect();
    let params = fit_svi(forward, t, &smile);

    raw.into_iter()
        .map(|(strike, raw_iv, kind)| {
            let k = (strike / forward).ln();
            let svi_iv = svi_vol(&params, k, t);
            let greeks = bs(BsInputs {
                spot: forward,
                strike,
                t,
                vol: svi_iv,
                rate: RATE,
                kind,
            });
            SurfacePoint { strike, raw_iv, svi_iv, greeks }
        })
        .collect()
}

/// Price an option at a known IV and return `(mark micro-USDC, iv_bps)`.
pub fn mark_greeks(spot: f64, strike: f64, t: f64, iv: f64, kind: Kind) -> (u64, u32) {
    let g = bs(BsInputs { spot, strike, t, vol: iv, rate: RATE, kind });
    (float_to_micro(g.price, 6), iv_to_bps(iv))
}

const SECS_PER_YEAR: f64 = 365.25 * 24.0 * 3600.0;

/// Annualised realised volatility via an EWMA of per-second-normalised squared
/// log returns over a `(unix_secs, price)` series ordered oldest -> newest.
///
/// Each squared log return is scaled by `SECS_PER_YEAR / dt` to an annualised
/// instantaneous variance, so irregular sampling and gaps (a long `dt` with a
/// small move reads as low instantaneous variance) are handled gracefully.
/// `lambda` is the EWMA decay on that variance (RiskMetrics-style); larger =
/// smoother/slower. Returns `None` until at least `min_returns` usable returns
/// exist, so the caller can fall back to a seed vol while history warms up.
pub fn realized_vol_ewma(samples: &[(i64, f64)], min_returns: usize, lambda: f64) -> Option<f64> {
    let lambda = lambda.clamp(0.0, 0.999_999);
    let mut var: Option<f64> = None;
    let mut used = 0usize;
    for w in samples.windows(2) {
        let (t0, p0) = w[0];
        let (t1, p1) = w[1];
        let dt = (t1 - t0) as f64;
        if dt <= 0.0 || !(p0 > 0.0) || !(p1 > 0.0) {
            continue; // duplicate/old timestamp or bad price -> skip
        }
        let r = (p1 / p0).ln();
        let inst = r * r * (SECS_PER_YEAR / dt); // annualised instantaneous variance
        var = Some(match var {
            Some(prev) => lambda * prev + (1.0 - lambda) * inst,
            None => inst,
        });
        used += 1;
    }
    match var {
        Some(v) if used >= min_returns.max(1) && v.is_finite() && v >= 0.0 => Some(v.sqrt()),
        _ => None,
    }
}

/// Turn a realised-vol estimate into a quotable IV: apply a vol-risk-premium
/// multiplier (options trade above realised vol) and clamp to `[floor, cap]`.
pub fn quotable_iv(realized: f64, premium: f64, floor: f64, cap: f64) -> f64 {
    let iv = realized * premium.max(0.0);
    if !iv.is_finite() {
        return floor;
    }
    iv.clamp(floor, cap.max(floor))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn micro_float_round_trip_and_half_up() {
        // round-trip
        assert_eq!(float_to_micro(micro_to_float(1_234_567, 6), 6), 1_234_567);
        assert!((micro_to_float(float_to_micro(12.5, 6), 6) - 12.5).abs() < 1e-9);
        // round half-up: 1.2345675 * 1e6 = 1234567.5 -> 1234568
        assert_eq!(float_to_micro(1.234_567_5, 6), 1_234_568);
        // just below .5 rounds down
        assert_eq!(float_to_micro(1.234_567_4, 6), 1_234_567);
        // negatives and non-finite clamp to 0
        assert_eq!(float_to_micro(-5.0, 6), 0);
        assert_eq!(float_to_micro(f64::NAN, 6), 0);
        assert_eq!(float_to_micro(f64::INFINITY, 6), 0);
    }

    #[test]
    fn years_clamp() {
        // expired or past => clamped to >= 1e-9, never negative/zero
        assert_eq!(years_to_expiry(1000, 2000), 1e-9);
        assert_eq!(years_to_expiry(1000, 1000), 1e-9);
        // one year out is ~1.0
        let one_year = 1000 + (365.25 * 24.0 * 3600.0) as i64;
        assert!((years_to_expiry(one_year, 1000) - 1.0).abs() < 1e-3);
    }

    #[test]
    fn iv_to_bps_rounds_and_clamps() {
        assert_eq!(iv_to_bps(0.65), 6500);
        assert_eq!(iv_to_bps(0.123_45), 1235); // 1234.5 -> 1235
        assert_eq!(iv_to_bps(0.0), 1); // clamp >= 1
        assert_eq!(iv_to_bps(-1.0), 1);
        assert_eq!(iv_to_bps(f64::NAN), 1);
    }

    #[test]
    fn build_surface_recovers_synthetic_smile() {
        let forward = 100.0;
        let t = 0.5;
        // synthetic smile: known IVs per strike, priced via bs.
        let inputs = [
            (80.0, 0.45, Kind::Put),
            (90.0, 0.38, Kind::Put),
            (100.0, 0.35, Kind::Call),
            (110.0, 0.37, Kind::Call),
            (120.0, 0.42, Kind::Call),
        ];
        let market: Vec<(f64, f64, Kind)> = inputs
            .iter()
            .map(|&(strike, iv, kind)| {
                let price = bs(BsInputs { spot: forward, strike, t, vol: iv, rate: RATE, kind }).price;
                (strike, price, kind)
            })
            .collect();

        let surface = build_surface(forward, t, &market);
        assert_eq!(surface.len(), inputs.len());

        for (sp, &(_, want_iv, _)) in surface.iter().zip(inputs.iter()) {
            // raw IV inverted tightly back to the input
            assert!((sp.raw_iv - want_iv).abs() < 1e-3, "raw_iv {} vs {}", sp.raw_iv, want_iv);
            // smoothed SVI IV stays close to the input
            assert!((sp.svi_iv - want_iv).abs() < 0.05, "svi_iv {} vs {}", sp.svi_iv, want_iv);
            // greeks all finite
            assert!(sp.greeks.price.is_finite());
            assert!(sp.greeks.delta.is_finite());
            assert!(sp.greeks.gamma.is_finite());
            assert!(sp.greeks.vega.is_finite());
            assert!(sp.greeks.theta.is_finite());
        }
    }

    #[test]
    fn build_surface_empty_when_unresolvable() {
        // a price above the no-arb upper bound for a call is skipped
        let s = build_surface(100.0, 0.5, &[(100.0, 1_000.0, Kind::Call)]);
        assert!(s.is_empty());
    }

    #[test]
    fn realized_vol_none_until_enough_returns() {
        // one sample -> no returns; two samples -> one return, still < min.
        assert!(realized_vol_ewma(&[(0, 100.0)], 5, 0.97).is_none());
        assert!(realized_vol_ewma(&[(0, 100.0), (1, 100.5)], 5, 0.97).is_none());
    }

    #[test]
    fn realized_vol_recovers_known_annual_sigma() {
        // Build a 1s-spaced path with constant per-step log return r so that the
        // annualised vol is exactly sigma: r = sigma / sqrt(SECS_PER_YEAR).
        let sigma = 0.80;
        let r = sigma / SECS_PER_YEAR.sqrt();
        let mut samples = Vec::new();
        let mut p = 100.0_f64;
        for t in 0..600 {
            samples.push((t as i64, p));
            p *= r.exp(); // each step is exactly r in log space
        }
        let v = realized_vol_ewma(&samples, 30, 0.97).unwrap();
        // constant instantaneous variance -> EWMA converges to it exactly.
        assert!((v - sigma).abs() < 1e-3, "vol {v} vs {sigma}");
    }

    #[test]
    fn realized_vol_skips_bad_and_duplicate_timestamps() {
        // duplicate ts (dt=0) and a non-positive price are skipped, not panics.
        let s = [(0, 100.0), (0, 100.0), (1, 101.0), (2, -5.0), (3, 102.0)];
        // 2 usable returns (0->1s: 100->101, 2->3s: skipped due to -5 then 102? )
        // returns: (0,100)->(0,100) dt=0 skip; (0,100)->(1,101) ok;
        // (1,101)->(2,-5) bad price skip; (2,-5)->(3,102) bad price skip.
        assert!(realized_vol_ewma(&s, 5, 0.97).is_none()); // only 1 usable < 5
        assert!(realized_vol_ewma(&s, 1, 0.97).is_some());
    }

    #[test]
    fn quotable_iv_applies_premium_and_clamps() {
        // premium scales realised vol
        assert!((quotable_iv(0.50, 1.2, 0.1, 3.0) - 0.60).abs() < 1e-9);
        // clamp to floor / cap
        assert_eq!(quotable_iv(0.01, 1.0, 0.2, 3.0), 0.2);
        assert_eq!(quotable_iv(5.0, 1.0, 0.2, 3.0), 3.0);
        // non-finite -> floor
        assert_eq!(quotable_iv(f64::NAN, 1.0, 0.2, 3.0), 0.2);
    }

    #[test]
    fn mark_greeks_atm_band() {
        // ATM call, 1y, 20% vol -> ~7.97 USDC, iv 2000 bps.
        let (mark, iv_bps) = mark_greeks(100.0, 100.0, 1.0, 0.2, Kind::Call);
        assert_eq!(iv_bps, 2000);
        let m = micro_to_float(mark, 6);
        assert!((m - 7.9656).abs() < 0.05, "mark {m}");
        assert!(mark > 0);
    }
}
