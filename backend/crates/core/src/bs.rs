//! Black-Scholes pricing, greeks, implied-vol solver, and a raw-SVI smile fit.
//! Float math in human units; callers convert to/from micro-USDC and bps.

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Call,
    Put,
}

/// Abramowitz-Stegun standard normal CDF (max abs error ~7.5e-8).
pub fn norm_cdf(x: f64) -> f64 {
    let t = 1.0 / (1.0 + 0.231_641_9 * x.abs());
    let d = 0.398_942_280_401_432_7 * (-(x * x) / 2.0).exp();
    let p = d
        * t
        * (0.319_381_53
            + t * (-0.356_563_782
                + t * (1.781_477_937 + t * (-1.821_255_978 + t * 1.330_274_429))));
    if x >= 0.0 {
        1.0 - p
    } else {
        p
    }
}

pub fn norm_pdf(x: f64) -> f64 {
    0.398_942_280_401_432_7 * (-(x * x) / 2.0).exp()
}

#[derive(Debug, Clone, Copy)]
pub struct Greeks {
    pub price: f64,
    pub delta: f64,
    pub gamma: f64,
    pub vega: f64,
    pub theta: f64,
}

#[derive(Debug, Clone, Copy)]
pub struct BsInputs {
    pub spot: f64,
    pub strike: f64,
    pub t: f64,
    pub vol: f64,
    pub rate: f64,
    pub kind: Kind,
}

pub fn bs(inp: BsInputs) -> Greeks {
    let r = inp.rate;
    let t = inp.t.max(1e-9);
    let vol = inp.vol.max(1e-9);
    let sqrt_t = t.sqrt();
    let d1 = ((inp.spot / inp.strike).ln() + (r + vol * vol / 2.0) * t) / (vol * sqrt_t);
    let d2 = d1 - vol * sqrt_t;
    let disc = (-r * t).exp();
    let nd1 = norm_cdf(d1);
    let nd2 = norm_cdf(d2);
    let pdf = norm_pdf(d1);
    let gamma = pdf / (inp.spot * vol * sqrt_t);
    let vega = inp.spot * pdf * sqrt_t;
    match inp.kind {
        Kind::Call => {
            let price = inp.spot * nd1 - inp.strike * disc * nd2;
            let theta = -(inp.spot * pdf * vol) / (2.0 * sqrt_t) - r * inp.strike * disc * nd2;
            Greeks { price, delta: nd1, gamma, vega, theta }
        }
        Kind::Put => {
            let price = inp.strike * disc * (1.0 - nd2) - inp.spot * (1.0 - nd1);
            let theta =
                -(inp.spot * pdf * vol) / (2.0 * sqrt_t) + r * inp.strike * disc * (1.0 - nd2);
            Greeks { price, delta: nd1 - 1.0, gamma, vega, theta }
        }
    }
}

/// Implied vol from a market price: Newton seeded by Brenner-Subrahmanyam with a
/// bisection fallback. `None` if the price is outside no-arbitrage bounds.
pub fn implied_vol(market_price: f64, spot: f64, strike: f64, t: f64, kind: Kind, rate: f64) -> Option<f64> {
    let tt = t.max(1e-9);
    let disc = (-rate * tt).exp();
    let intrinsic = match kind {
        Kind::Call => (spot - strike * disc).max(0.0),
        Kind::Put => (strike * disc - spot).max(0.0),
    };
    let upper = match kind {
        Kind::Call => spot,
        Kind::Put => strike * disc,
    };
    if market_price <= intrinsic + 1e-12 {
        return Some(1e-6);
    }
    if market_price >= upper - 1e-12 {
        return None;
    }

    let mut vol = (2.0 * std::f64::consts::PI / tt).sqrt() * (market_price / spot);
    if !vol.is_finite() || vol <= 0.0 {
        vol = 0.5;
    }
    for _ in 0..50 {
        let g = bs(BsInputs { spot, strike, t: tt, vol, rate, kind });
        let diff = g.price - market_price;
        if diff.abs() < 1e-8 {
            return Some(vol);
        }
        if g.vega < 1e-10 {
            break;
        }
        vol -= diff / g.vega;
        if vol <= 0.0 || vol > 1e3 || !vol.is_finite() {
            break;
        }
    }
    let mut lo = 1e-6;
    let mut hi = 10.0;
    for _ in 0..200 {
        let mid = (lo + hi) / 2.0;
        let price = bs(BsInputs { spot, strike, t: tt, vol: mid, rate, kind }).price;
        if (price - market_price).abs() < 1e-9 {
            return Some(mid);
        }
        if price > market_price {
            hi = mid;
        } else {
            lo = mid;
        }
    }
    let mid = (lo + hi) / 2.0;
    if mid.is_finite() {
        Some(mid)
    } else {
        None
    }
}

// ---- raw-SVI total-variance smile (Gatheral) ----

#[derive(Debug, Clone, Copy)]
pub struct SviParams {
    pub a: f64,
    pub b: f64,
    pub rho: f64,
    pub m: f64,
    pub sigma: f64,
}

pub fn svi_total_variance(p: &SviParams, k: f64) -> f64 {
    let d = k - p.m;
    p.a + p.b * (p.rho * d + (d * d + p.sigma * p.sigma).sqrt())
}

pub fn svi_vol(p: &SviParams, k: f64, t: f64) -> f64 {
    (svi_total_variance(p, k).max(1e-12) / t.max(1e-9)).sqrt()
}

#[derive(Debug, Clone, Copy)]
pub struct SmilePoint {
    pub strike: f64,
    pub iv: f64,
}

/// Fit raw-SVI by coordinate descent on total-variance least squares.
pub fn fit_svi(forward: f64, t: f64, points: &[SmilePoint]) -> SviParams {
    let ks: Vec<f64> = points.iter().map(|p| (p.strike / forward).ln()).collect();
    let ws: Vec<f64> = points.iter().map(|p| p.iv * p.iv * t).collect();
    let w_min = ws.iter().cloned().fold(f64::INFINITY, f64::min);
    let mut p = SviParams {
        a: w_min.max(1e-6),
        b: 0.1,
        rho: 0.0,
        m: 0.0,
        sigma: 0.1,
    };
    let loss = |q: &SviParams| -> f64 {
        ks.iter()
            .zip(ws.iter())
            .map(|(k, w)| {
                let e = svi_total_variance(q, *k) - w;
                e * e
            })
            .sum()
    };
    let mut step = 0.2;
    for _ in 0..400 {
        for key in 0..5 {
            let base = loss(&p);
            for dir in [1.0, -1.0] {
                let mut trial = p;
                match key {
                    0 => trial.a = (trial.a + dir * step).max(0.0),
                    1 => trial.b = (trial.b + dir * step).max(0.0),
                    2 => trial.rho = (trial.rho + dir * step).clamp(-0.999, 0.999),
                    3 => trial.m += dir * step,
                    _ => trial.sigma = (trial.sigma + dir * step).max(1e-4),
                }
                if loss(&trial) < base {
                    p = trial;
                    break;
                }
            }
        }
        step *= 0.985;
    }
    p
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn norm_cdf_known_values() {
        assert!((norm_cdf(0.0) - 0.5).abs() < 1e-6);
        assert!((norm_cdf(1.96) - 0.975).abs() < 1e-3);
        assert!((norm_cdf(-1.96) - 0.025).abs() < 1e-3);
    }

    #[test]
    fn atm_call_reference_and_parity() {
        let c = bs(BsInputs { spot: 100.0, strike: 100.0, t: 1.0, vol: 0.2, rate: 0.0, kind: Kind::Call });
        assert!((c.price - 7.9656).abs() < 0.01);
        assert!((c.delta - 0.5398).abs() < 1e-3);
        // put-call parity at rate 0: C - P = S - K
        let cc = bs(BsInputs { spot: 120.0, strike: 100.0, t: 0.5, vol: 0.35, rate: 0.0, kind: Kind::Call });
        let pp = bs(BsInputs { spot: 120.0, strike: 100.0, t: 0.5, vol: 0.35, rate: 0.0, kind: Kind::Put });
        assert!((cc.price - pp.price - 20.0).abs() < 1e-6);
    }

    #[test]
    fn implied_vol_round_trips() {
        for &(s, k, t, vol, kind) in &[
            (100.0, 100.0, 1.0, 0.2, Kind::Call),
            (100.0, 120.0, 0.5, 0.8, Kind::Call),
            (100.0, 80.0, 0.25, 0.4, Kind::Put),
            (50.0, 55.0, 2.0, 0.15, Kind::Put),
        ] {
            let price = bs(BsInputs { spot: s, strike: k, t, vol, rate: 0.0, kind }).price;
            let iv = implied_vol(price, s, k, t, kind, 0.0).unwrap();
            assert!((iv - vol).abs() < 1e-3, "iv {iv} vs {vol}");
        }
    }

    #[test]
    fn svi_recovers_smile() {
        let forward = 100.0;
        let t = 0.5;
        let pts = [
            SmilePoint { strike: 80.0, iv: 0.45 },
            SmilePoint { strike: 90.0, iv: 0.38 },
            SmilePoint { strike: 100.0, iv: 0.35 },
            SmilePoint { strike: 110.0, iv: 0.37 },
            SmilePoint { strike: 120.0, iv: 0.42 },
        ];
        let params = fit_svi(forward, t, &pts);
        for pt in &pts {
            let k = (pt.strike / forward).ln();
            assert!((svi_vol(&params, k, t) - pt.iv).abs() < 0.1);
        }
    }
}
