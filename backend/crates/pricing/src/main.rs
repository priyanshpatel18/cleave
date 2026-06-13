//! CLEAVE pricing service - feeds marks + greeks to the ER hot path. Spot comes
//! from the market's own Pyth pull account (`market.oracle`, the same account
//! settlement TWAPs), with `CLEAVE_SPOT_USD` kept as an explicit override for
//! tests and offline dev. `update_greeks` is permissionless, so the cranker key
//! needs no special authority.

// `surface` is the public, fully-tested pricing API; the reference loop below
// uses `mark_greeks` directly, while `build_surface`/`SurfacePoint`/etc. are
// consumed by callers and tests.
#[allow(dead_code)]
mod surface;

use std::collections::{HashMap, VecDeque};
use std::time::{Instant, SystemTime, UNIX_EPOCH};

use anyhow::Result;
use cleave_backend_core::{
    bs::Kind,
    config, init_tracing,
    markets,
    oracle::{self, SpotSample},
    rpc::{dual, load_keypair, DualRpc},
    sdk::{
        instructions::{UpdateGreeks, UpdateGreeksInstructionArgs},
        types::OptionKind,
    },
};
use solana_address::Address;
use solana_signer::Signer;

use surface::{float_to_micro, mark_greeks, quotable_iv, realized_vol_ewma, years_to_expiry};

fn now_ts() -> i64 {
    SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_secs() as i64
}

fn kind_of(k: OptionKind) -> Kind {
    match k {
        OptionKind::Call => Kind::Call,
        OptionKind::Put => Kind::Put,
    }
}

/// Spot for one oracle account: the base layer is authoritative (it's what
/// settlement reads); fall back to the ER clone if base misses.
async fn fetch_spot(rpc: &DualRpc, oracle_key: &Address) -> Option<SpotSample> {
    match oracle::read_spot(&rpc.base, oracle_key).await {
        Some(s) => Some(s),
        None => oracle::read_spot(&rpc.er, oracle_key).await,
    }
}

#[tokio::main]
async fn main() -> Result<()> {
    init_tracing("pricing");
    let rpc = dual();
    let signer = load_keypair()?;
    let interval = config::env_num("CLEAVE_PRICING_INTERVAL_MS", 1000.0) as u64;
    // Seed/fallback IV used while realised-vol history warms up or spot is
    // overridden; once enough oracle samples accrue, marks price off the live
    // realised volatility of the same Pyth feed settlement reads.
    let iv_seed = config::env_num("CLEAVE_PRICING_IV", 0.65);
    // Realised-vol IV estimator knobs (all env-tunable, no redeploy needed).
    let iv_premium = config::env_num("CLEAVE_IV_PREMIUM", 1.0); // vol-risk premium multiplier
    let iv_floor = config::env_num("CLEAVE_IV_FLOOR", 0.10);
    let iv_cap = config::env_num("CLEAVE_IV_CAP", 3.0);
    let iv_lambda = config::env_num("CLEAVE_IV_EWMA_LAMBDA", 0.97);
    let iv_min_returns = config::env_num("CLEAVE_IV_MIN_RETURNS", 30.0) as usize;
    let iv_hist_cap = config::env_num("CLEAVE_IV_HIST_CAP", 600.0) as usize; // ~10min @1s
    let max_age = config::env_num("CLEAVE_SPOT_MAX_AGE_SECS", 120.0) as i64;
    let rediscover_ms = config::env_num("CLEAVE_DISCOVERY_INTERVAL_MS", 60_000.0) as u64;

    let mut entries = markets::discover(&rpc.base).await?;
    let mut last_discover = Instant::now();
    // Rolling per-oracle spot history (unix_secs, price) for realised-vol IV.
    let mut spot_hist: HashMap<Address, VecDeque<(i64, f64)>> = HashMap::new();
    tracing::info!(markets = entries.len(), "pricing started");

    loop {
        // Pick up newly listed series without a restart.
        if last_discover.elapsed().as_millis() as u64 >= rediscover_ms {
            match markets::discover(&rpc.base).await {
                Ok(e) => {
                    if e.len() != entries.len() {
                        tracing::info!(markets = e.len(), "market set changed");
                    }
                    entries = e;
                }
                Err(e) => tracing::warn!(err = %e, "re-discovery failed"),
            }
            last_discover = Instant::now();
        }

        let now = now_ts();
        let spot_override = config::env_num("CLEAVE_SPOT_USD", 0.0);
        // Markets share oracle accounts; fetch each one once per tick.
        let mut spot_cache: HashMap<Address, Option<SpotSample>> = HashMap::new();

        for m in &entries {
            if m.data.expiry_ts <= now {
                continue; // expired series belong to settlement, not quoting
            }

            let spot = if spot_override > 0.0 {
                spot_override
            } else {
                let sample = match spot_cache.get(&m.data.oracle) {
                    Some(s) => *s,
                    None => {
                        let s = fetch_spot(&rpc, &m.data.oracle).await;
                        // Record fresh samples for the realised-vol estimator,
                        // deduped by publish_time so a static Pyth slot doesn't
                        // inject a zero-dt return.
                        if let Some(sample) = s {
                            if oracle::is_fresh(&sample, now, max_age) {
                                let buf = spot_hist.entry(m.data.oracle).or_default();
                                let newer = buf
                                    .back()
                                    .map(|&(t, _)| sample.publish_time > t)
                                    .unwrap_or(true);
                                if newer && sample.price_usd > 0.0 {
                                    buf.push_back((sample.publish_time, sample.price_usd));
                                    while buf.len() > iv_hist_cap {
                                        buf.pop_front();
                                    }
                                }
                            }
                        }
                        spot_cache.insert(m.data.oracle, s);
                        s
                    }
                };
                match sample {
                    Some(s) if oracle::is_fresh(&s, now, max_age) => s.price_usd,
                    Some(s) => {
                        tracing::warn!(
                            market = %m.market,
                            age_secs = now.saturating_sub(s.publish_time),
                            "spot stale; skipping greeks push"
                        );
                        continue;
                    }
                    None => {
                        tracing::warn!(market = %m.market, oracle = %m.data.oracle,
                            "no decodable spot; skipping greeks push");
                        continue;
                    }
                }
            };

            let strike = m.data.strike as f64 / 1e6;
            let kind = kind_of(m.data.kind);
            let t = years_to_expiry(m.data.expiry_ts, now);
            // Realised-vol IV off this oracle's recent spot path; falls back to
            // the seed IV until enough samples accrue (or spot is overridden).
            let iv = match spot_hist.get_mut(&m.data.oracle) {
                Some(buf) => realized_vol_ewma(buf.make_contiguous(), iv_min_returns, iv_lambda)
                    .map(|rv| quotable_iv(rv, iv_premium, iv_floor, iv_cap))
                    .unwrap_or(iv_seed),
                None => iv_seed,
            };
            let (mark, iv_bps) = mark_greeks(spot, strike, t, iv, kind);

            let ix = UpdateGreeks {
                cranker: signer.pubkey(),
                market: m.market,
                mark: m.pdas.mark,
            }
            .instruction(UpdateGreeksInstructionArgs {
                spot: float_to_micro(spot, 6),
                iv_bps,
            });
            if let Err(e) = rpc.er.send_ixs(&signer, &[ix]).await {
                tracing::warn!(market = %m.market, err = %e, "update_greeks failed");
            } else {
                tracing::debug!(market = %m.market, mark, iv_bps, "greeks pushed");
            }
        }
        tokio::time::sleep(std::time::Duration::from_millis(interval)).await;
    }
}
