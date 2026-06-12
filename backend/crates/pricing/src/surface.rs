//! IV surface construction and greeks — pure, unit-tested. All math is in human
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
    fn mark_greeks_atm_band() {
        // ATM call, 1y, 20% vol -> ~7.97 USDC, iv 2000 bps.
        let (mark, iv_bps) = mark_greeks(100.0, 100.0, 1.0, 0.2, Kind::Call);
        assert_eq!(iv_bps, 2000);
        let m = micro_to_float(mark, 6);
        assert!((m - 7.9656).abs() < 0.05, "mark {m}");
        assert!(mark > 0);
    }
}
