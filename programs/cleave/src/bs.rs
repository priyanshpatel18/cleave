//! Black-Scholes price + greeks in WAD fixed point (rate = 0, v1).

use crate::math::{norm_cdf, norm_pdf, wdiv, wmul, wln, wsqrt, WAD};
use crate::state::OptionKind;

pub const SECONDS_PER_YEAR: i128 = 31_536_000;

/// All values in WAD (1e9). `price` is the option premium; greeks are per unit
/// underlying / per unit vol / per year as standard.
#[derive(Clone, Copy, Debug, Default)]
pub struct Greeks {
    pub price: i128,
    pub delta: i128,
    pub gamma: i128,
    pub vega: i128,
    pub theta: i128,
}

fn intrinsic_only(spot: i128, strike: i128, kind: OptionKind) -> Greeks {
    let (price, delta) = match kind {
        OptionKind::Call => {
            if spot > strike {
                (spot - strike, WAD)
            } else {
                (0, 0)
            }
        }
        OptionKind::Put => {
            if strike > spot {
                (strike - spot, -WAD)
            } else {
                (0, 0)
            }
        }
    };
    Greeks { price, delta, gamma: 0, vega: 0, theta: 0 }
}

/// Black-Scholes for `spot`/`strike`/`t`(years)/`vol` all in WAD.
pub fn black_scholes(spot: i128, strike: i128, t: i128, vol: i128, kind: OptionKind) -> Greeks {
    if t <= 0 || vol <= 0 || spot <= 0 || strike <= 0 {
        return intrinsic_only(spot, strike, kind);
    }
    let sqrt_t = wsqrt(t);
    let vol_sqrt_t = wmul(vol, sqrt_t);
    if vol_sqrt_t == 0 {
        return intrinsic_only(spot, strike, kind);
    }
    let ln_sk = match wln(wdiv(spot, strike).unwrap_or(WAD)) {
        Ok(v) => v,
        Err(_) => return intrinsic_only(spot, strike, kind),
    };
    let half_var_t = wmul(wmul(vol, vol) / 2, t);
    let d1 = wdiv(ln_sk + half_var_t, vol_sqrt_t).unwrap_or(0);
    let d2 = d1 - vol_sqrt_t;
    let pdf1 = norm_pdf(d1);

    let (price, delta) = match kind {
        OptionKind::Call => {
            let p = wmul(spot, norm_cdf(d1)) - wmul(strike, norm_cdf(d2));
            (p.max(0), norm_cdf(d1))
        }
        OptionKind::Put => {
            let p = wmul(strike, norm_cdf(-d2)) - wmul(spot, norm_cdf(-d1));
            (p.max(0), norm_cdf(d1) - WAD)
        }
    };
    let gamma = wdiv(pdf1, wmul(spot, vol_sqrt_t)).unwrap_or(0);
    let vega = wmul(wmul(spot, pdf1), sqrt_t);
    // theta (per year), call/put share the spot-decay term at r=0.
    let theta = -wdiv(wmul(wmul(spot, pdf1), vol), 2 * sqrt_t).unwrap_or(0);

    Greeks { price, delta, gamma, vega, theta }
}

/// Price-only Black-Scholes: equals `black_scholes().price` but skips the
/// greeks, saving transcendental cost. Used by `maintenance_margin`.
pub fn bs_price(spot: i128, strike: i128, t: i128, vol: i128, kind: OptionKind) -> i128 {
    if t <= 0 || vol <= 0 || spot <= 0 || strike <= 0 {
        return intrinsic_only(spot, strike, kind).price;
    }
    let sqrt_t = wsqrt(t);
    let vol_sqrt_t = wmul(vol, sqrt_t);
    if vol_sqrt_t == 0 {
        return intrinsic_only(spot, strike, kind).price;
    }
    let ln_sk = match wln(wdiv(spot, strike).unwrap_or(WAD)) {
        Ok(v) => v,
        Err(_) => return intrinsic_only(spot, strike, kind).price,
    };
    let half_var_t = wmul(wmul(vol, vol) / 2, t);
    let d1 = wdiv(ln_sk + half_var_t, vol_sqrt_t).unwrap_or(0);
    let d2 = d1 - vol_sqrt_t;
    match kind {
        OptionKind::Call => (wmul(spot, norm_cdf(d1)) - wmul(strike, norm_cdf(d2))).max(0),
        OptionKind::Put => (wmul(strike, norm_cdf(-d2)) - wmul(spot, norm_cdf(-d1))).max(0),
    }
}

// ---- micro-USDC <-> WAD helpers (collateral is 6dp, WAD is 9dp) ----

pub fn micro_to_wad(x: u64) -> i128 {
    x as i128 * 1_000
}
pub fn wad_to_micro(x: i128) -> u64 {
    if x <= 0 {
        0
    } else {
        (x / 1_000) as u64
    }
}
pub fn iv_bps_to_wad(bps: u32) -> i128 {
    bps as i128 * 100_000
}
pub fn years_wad(seconds_remaining: i64) -> i128 {
    if seconds_remaining <= 0 {
        0
    } else {
        seconds_remaining as i128 * WAD / SECONDS_PER_YEAR
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::math::{norm_cdf, wexp, wln, WAD};

    fn approx(a: i128, b: i128, tol: i128) {
        assert!((a - b).abs() <= tol, "got {a}, want {b} (tol {tol})");
    }

    #[test]
    fn primitives() {
        approx(wexp(WAD), 2_718_281_828, 5_000_000); // e
        approx(wln(2 * WAD).unwrap(), 693_147_181, 2_000_000); // ln 2
        approx(norm_cdf(0), 500_000_000, 1_000_000); // 0.5
        approx(norm_cdf(WAD), 841_344_746, 3_000_000); // N(1)
        approx(norm_cdf(-WAD), 158_655_254, 3_000_000); // N(-1)
    }

    #[test]
    fn atm_call_matches_reference() {
        // S=K=100, T=1y, vol=20%, r=0  ->  call ≈ 7.9656, delta = N(0.1) ≈ 0.5398
        let g = black_scholes(100 * WAD, 100 * WAD, WAD, 200_000_000, OptionKind::Call);
        approx(g.price, 7_965_600_000, 120_000_000); // ±0.12
        approx(g.delta, 539_828_000, 12_000_000);
        assert!(g.gamma > 0 && g.vega > 0 && g.theta < 0);
    }

    #[test]
    fn put_call_parity_atm() {
        // ATM r=0: call - put = S - K = 0
        let c = black_scholes(100 * WAD, 100 * WAD, WAD, 200_000_000, OptionKind::Call);
        let p = black_scholes(100 * WAD, 100 * WAD, WAD, 200_000_000, OptionKind::Put);
        approx(c.price - p.price, 0, 50_000_000);
        approx(c.delta - p.delta, WAD, 20_000_000); // delta_call - delta_put = 1
    }

    #[test]
    fn bs_price_matches_full_and_is_cheaper() {
        use crate::math::WEXP_CALLS;
        use std::sync::atomic::Ordering;

        let shock = 2_000i128;
        let spot = 100 * WAD;
        let moneyness = [60, 80, 95, 100, 105, 120, 140];
        let tenors_days = [1i128, 7, 30, 90, 365];
        let vols_bps = [200_000_000i128, 500_000_000, 800_000_000];

        // 1) Exactness: price-only must equal the full pricer's .price everywhere.
        for kind in [OptionKind::Call, OptionKind::Put] {
            for &mpct in &moneyness {
                let k = spot * mpct / 100;
                for &days in &tenors_days {
                    let t = days * WAD / 365;
                    for &vol in &vols_bps {
                        let full = black_scholes(spot, k, t, vol, kind).price;
                        let lean = bs_price(spot, k, t, vol, kind);
                        assert_eq!(full, lean, "kind={kind:?} K={mpct}% T={days}d vol={vol}");
                    }
                }
            }
        }

        // 2) Transcendental cost: count wexp calls for one maintenance_margin-style
        //    worst-case eval (two reprices at S·(1±shock)) under each pricer.
        let k = 100 * WAD;
        let t = 30 * WAD / 365;
        let vol = 500_000_000i128;
        let up = spot * (10_000 + shock) / 10_000;
        let dn = spot * (10_000 - shock) / 10_000;

        WEXP_CALLS.store(0, Ordering::Relaxed);
        let _ = black_scholes(up, k, t, vol, OptionKind::Call).price;
        let _ = black_scholes(dn, k, t, vol, OptionKind::Call).price;
        let full_wexp = WEXP_CALLS.load(Ordering::Relaxed);

        WEXP_CALLS.store(0, Ordering::Relaxed);
        let _ = bs_price(up, k, t, vol, OptionKind::Call);
        let _ = bs_price(dn, k, t, vol, OptionKind::Call);
        let lean_wexp = WEXP_CALLS.load(Ordering::Relaxed);

        println!("--- wexp calls per maintenance_margin eval (2 reprices) ---");
        println!("current black_scholes : {full_wexp}");
        println!("price-only bs_price   : {lean_wexp}");
        println!("reduction             : {} wexp", full_wexp - lean_wexp);
        assert!(lean_wexp < full_wexp);
    }

    // A portfolio leg for the margin-method comparison (contract_size == SCALE_UNIT,
    // so contract_mult == WAD and a unit qty contributes its raw option value).
    struct Leg {
        qty: i128, // signed: + long, - short
        strike: i128,
        kind: OptionKind,
    }

    // Old method: delta-gamma-vega bucket charge off the netted greeks at base spot.
    fn bucket_margin(legs: &[Leg], spot: i128, t: i128, vol: i128, shock: i128, vshock: i128) -> i128 {
        let (mut nd, mut ng, mut nv) = (0i128, 0i128, 0i128);
        for l in legs {
            let g = black_scholes(spot, l.strike, t, vol, l.kind);
            nd += l.qty * g.delta;
            ng += l.qty * g.gamma;
            nv += l.qty * g.vega;
        }
        let ds = wmul(spot, WAD * shock / 10_000);
        let dvol = WAD * vshock / 10_000;
        let delta_term = wmul(nd, ds).abs();
        let gamma_term = wmul(ng, wmul(ds, ds)).abs() / 2;
        let vega_term = wmul(nv, dvol).abs();
        delta_term + gamma_term + vega_term
    }

    // New method: scenario reprice for spot + linear vega add for vol.
    fn scenario_margin(legs: &[Leg], spot: i128, t: i128, vol: i128, shock: i128, vshock: i128) -> i128 {
        let s_up = spot * (10_000 + shock) / 10_000;
        let s_dn = spot * (10_000 - shock) / 10_000;
        let (mut pv0, mut pvu, mut pvd, mut nv) = (0i128, 0i128, 0i128, 0i128);
        for l in legs {
            pv0 += l.qty * bs_price(spot, l.strike, t, vol, l.kind);
            pvu += l.qty * bs_price(s_up, l.strike, t, vol, l.kind);
            pvd += l.qty * bs_price(s_dn, l.strike, t, vol, l.kind);
            nv += l.qty * black_scholes(spot, l.strike, t, vol, l.kind).vega;
        }
        let spot_charge = (pv0 - pvu).max(pv0 - pvd).max(0);
        let vega_term = wmul(nv, WAD * vshock / 10_000).abs();
        spot_charge + vega_term
    }

    // Ground-truth spot risk: exact worst portfolio loss under the ±shock reprice.
    fn true_spot_loss(legs: &[Leg], spot: i128, t: i128, vol: i128, shock: i128) -> i128 {
        let s_up = spot * (10_000 + shock) / 10_000;
        let s_dn = spot * (10_000 - shock) / 10_000;
        let (mut pv0, mut pvu, mut pvd) = (0i128, 0i128, 0i128);
        for l in legs {
            pv0 += l.qty * bs_price(spot, l.strike, t, vol, l.kind);
            pvu += l.qty * bs_price(s_up, l.strike, t, vol, l.kind);
            pvd += l.qty * bs_price(s_dn, l.strike, t, vol, l.kind);
        }
        (pv0 - pvu).max(pv0 - pvd).max(0)
    }

    #[test]
    fn portfolio_bucket_vs_scenario() {
        let spot = 100 * WAD;
        let t = 7 * WAD / 365; // 7 days: high gamma, where the bucket fails worst
        let vol = 500_000_000; // 50%
        let shock = 2_000; // 20% spot
        let vshock = 2_000; // 20% vol

        // (a) single OTM short call: 20% up move drags it toward ITM.
        let otm_short = [Leg { qty: -WAD, strike: 120 * WAD, kind: OptionKind::Call }];
        // (b) vertical call spread: long 100 / short 120, netting must survive.
        let spread = [
            Leg { qty: WAD, strike: 100 * WAD, kind: OptionKind::Call },
            Leg { qty: -WAD, strike: 120 * WAD, kind: OptionKind::Call },
        ];

        for (name, legs) in [("OTM short call", &otm_short[..]), ("long 100 / short 120 spread", &spread[..])] {
            let bucket = bucket_margin(legs, spot, t, vol, shock, vshock);
            let scenario = scenario_margin(legs, spot, t, vol, shock, vshock);
            let truth = true_spot_loss(legs, spot, t, vol, shock);
            println!("--- {name} ---");
            println!("  bucket   margin = {bucket}");
            println!("  scenario margin = {scenario}  (spot charge should match truth {truth})");
        }

        // 1) Under-margin hole: on the OTM short, the bucket charges far less than
        //    the true worst-case loss; the scenario method covers it.
        let bucket = bucket_margin(&otm_short, spot, t, vol, shock, vshock);
        let scenario = scenario_margin(&otm_short, spot, t, vol, shock, vshock);
        let truth = true_spot_loss(&otm_short, spot, t, vol, shock);
        assert!(bucket < truth / 2, "bucket {bucket} should grossly under-cover truth {truth}");
        assert!(scenario >= truth, "scenario {scenario} must cover the true loss {truth}");

        // 2) Netting preserved: the spread's scenario margin must stay below the
        //    sum of its legs' standalone margins.
        let leg_a = scenario_margin(&[Leg { qty: WAD, strike: 100 * WAD, kind: OptionKind::Call }], spot, t, vol, shock, vshock);
        let leg_b = scenario_margin(&[Leg { qty: -WAD, strike: 120 * WAD, kind: OptionKind::Call }], spot, t, vol, shock, vshock);
        let spread_margin = scenario_margin(&spread, spot, t, vol, shock, vshock);
        println!("--- netting check ---");
        println!("  sum of standalone legs = {}", leg_a + leg_b);
        println!("  netted spread margin   = {spread_margin}");
        assert!(spread_margin < leg_a + leg_b, "netting must reduce margin below sum-of-legs");
    }

    #[test]
    fn expired_is_intrinsic() {
        let g = black_scholes(120 * WAD, 100 * WAD, 0, 200_000_000, OptionKind::Call);
        assert_eq!(g.price, 20 * WAD);
        assert_eq!(g.delta, WAD);
    }
}
