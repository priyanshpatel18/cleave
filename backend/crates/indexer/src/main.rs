//! CLEAVE indexer (read-only): polls market accounts, derives fills from book
//! snapshots (the program emits no events), and persists to Postgres.

mod feed;
mod persist;
mod process;

use std::time::{SystemTime, UNIX_EPOCH};

use anyhow::Result;
use borsh::BorshDeserialize;
use cleave_backend_core::{
    config, db, init_tracing,
    markets::{self, MarketEntry},
    oracle,
    rpc::{self, dual, DualRpc, Rpc},
    sdk::accounts::{MarkState, OrderBook, Position, Settlement},
};
use solana_address::Address;

use process::BookTracker;

fn now_ts() -> i64 {
    SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_secs() as i64
}

async fn decode_account<T: borsh::BorshDeserialize>(rpc: &Rpc, key: &Address) -> Option<T> {
    let acc = rpc.account(key).await.ok()??;
    T::deserialize(&mut acc.data.as_slice()).ok()
}

/// Candle resolutions persisted for the terminal chart.
/// 1s ticks are pruned after a day; the 1m series carries history from there.
const CANDLE_PERIODS: [i64; 7] = [1, 60, 300, 900, 3_600, 14_400, 86_400];

/// 1s rows older than this are deleted; coarser resolutions are kept forever.
const TICK_RETENTION_SECS: i64 = 86_400;

/// Sample one spot reading from the venue's Pyth oracle and fold it into
/// every candle resolution.
async fn record_spot_candles(rpc: &DualRpc, pool: &db::PgPool, oracle_key: &Address) {
    let Some(sample) = oracle::read_spot(&rpc.base, oracle_key).await else {
        return;
    };
    let now = now_ts();
    if !oracle::is_fresh(&sample, now, 120) {
        return;
    }
    let spot_micro = (sample.price_usd * 1e6).round() as u64;
    if spot_micro == 0 {
        return;
    }
    for period in CANDLE_PERIODS {
        let start = now - now.rem_euclid(period);
        if let Err(e) = persist::upsert_spot_candle(pool, period as i32, start, spot_micro).await {
            tracing::warn!(period, err = %e, "spot candle upsert failed");
        }
    }
}

/// Compact closed markets' tick history (1s rows -> 1/min) once past expiry.
/// Each market is compacted exactly once (compacted_markets ledger).
async fn compact_loop(pool: db::PgPool) {
    /// Wait this long after expiry so settlement has finished writing.
    const GRACE_SECS: i64 = 900;
    const EVERY_SECS: u64 = 300;
    loop {
        tokio::time::sleep(std::time::Duration::from_secs(EVERY_SECS)).await;
        let now = now_ts();
        let closed = match persist::uncompacted_closed_markets(&pool, now - GRACE_SECS).await {
            Ok(c) => c,
            Err(e) => {
                tracing::warn!(err = %e, "compaction discovery failed");
                continue;
            }
        };
        for market in closed {
            match persist::compact_market_ticks(&pool, &market, now).await {
                Ok(removed) => {
                    tracing::info!(market, removed, "compacted closed market ticks")
                }
                Err(e) => tracing::warn!(market, err = %e, "compaction failed"),
            }
        }
    }
}

/// Dedicated spot-candle sampler, independent of the (slow) per-market pass.
/// All markets share one underlying, so any market's oracle is the venue's spot feed.
async fn candle_loop(rpc: DualRpc, pool: db::PgPool) {
    // CLEAVE_ORACLE pins the feed directly; otherwise resolve via discovery.
    let env_oracle = std::env::var("CLEAVE_ORACLE")
        .ok()
        .filter(|s| !s.is_empty())
        .and_then(|s| s.parse::<Address>().ok());
    let oracle_key = match env_oracle {
        Some(k) => k,
        None => loop {
            match markets::discover(&rpc.base).await {
                Ok(entries) if !entries.is_empty() => break entries[0].data.oracle,
                _ => tokio::time::sleep(std::time::Duration::from_secs(15)).await,
            }
        },
    };
    let interval = config::env_num("CLEAVE_CANDLE_INTERVAL_MS", 1_000.0) as u64;
    tracing::info!(oracle = %oracle_key, interval, "spot candle sampler started");
    let mut last_prune = std::time::Instant::now();
    loop {
        record_spot_candles(&rpc, &pool, &oracle_key).await;
        // Compact ~hourly: drop 1s ticks past retention (1m+ carries the history).
        if last_prune.elapsed().as_secs() >= 3_600 {
            last_prune = std::time::Instant::now();
            match persist::prune_spot_candles(&pool, 1, now_ts() - TICK_RETENTION_SECS).await {
                Ok(n) if n > 0 => tracing::info!(pruned = n, "compacted 1s spot ticks"),
                Ok(_) => {}
                Err(e) => tracing::warn!(err = %e, "tick prune failed"),
            }
        }
        tokio::time::sleep(std::time::Duration::from_millis(interval)).await;
    }
}

/// Index a single market once. Errors are returned so the caller can log and move
/// on without aborting the loop.
async fn index_market(
    rpc: &DualRpc,
    pool: &db::PgPool,
    tracker: &mut BookTracker,
    m: &MarketEntry,
) -> Result<()> {
    let market = m.market.to_string();
    let ts = now_ts();
    let slot = rpc.er.slot().await.unwrap_or(0) as i64;

    // Refresh market metadata (cheap, idempotent).
    persist::upsert_market(pool, &market, &m.data).await?;

    // OrderBook (ER): raw account fetch so the owner (delegation) is readable too.
    if let Some(acc) = rpc.er.account(&m.pdas.book).await? {
        if let Ok(book) = OrderBook::deserialize(&mut acc.data.as_slice()) {
            let update = tracker.on_book(&market, &book);
            persist::insert_fills(pool, &market, slot, &update.fills, ts).await?;
            persist::insert_oi(pool, &market, slot, update.oi_long, update.oi_short, ts).await?;
            let delegated = rpc::is_delegated(&acc.owner);
            persist::insert_commit_health(pool, &market, slot, &book, delegated, ts).await?;
        }
    }

    // MarkState (ER): IV / greeks history.
    if let Some(mark) = decode_account::<MarkState>(&rpc.er, &m.pdas.mark).await {
        persist::insert_iv(pool, &market, slot, &mark, ts).await?;
    }

    // Settlement (base): only persist once settled.
    if let Some(s) = decode_account::<Settlement>(&rpc.base, &m.pdas.settlement).await {
        if s.settled {
            persist::upsert_settlement(pool, &market, &s, slot).await?;
        }
    }

    // Positions: every Position account belonging to this market.
    for (_, acc) in rpc.base.program_accounts(&config::program_id()).await? {
        if acc.data.len() != Position::LEN {
            continue;
        }
        let Ok(p) = Position::deserialize(&mut acc.data.as_slice()) else {
            continue;
        };
        if p.market != m.market {
            continue;
        }
        persist::upsert_position(pool, &market, &p, slot, ts).await?;
    }

    Ok(())
}

#[tokio::main]
async fn main() -> Result<()> {
    init_tracing("indexer");

    let pool = db::connect().await?;
    db::migrate(&pool).await?;

    let rpc = dual();
    let mut entries = markets::discover(&rpc.base).await?;
    let mut last_discover = std::time::Instant::now();
    tracing::info!(markets = entries.len(), "indexer started");

    let interval = config::env_num("CLEAVE_INDEXER_INTERVAL_MS", 1500.0) as u64;
    let rediscover_ms = config::env_num("CLEAVE_DISCOVERY_INTERVAL_MS", 60_000.0) as u64;
    let mut tracker = BookTracker::new();

    tokio::spawn(candle_loop(dual(), pool.clone()));
    tokio::spawn(compact_loop(pool.clone()));

    // Optional realtime trigger: Yellowstone gRPC account writes index the
    // touched market immediately; the periodic pass becomes reconciliation.
    let (feed_tx, mut feed_rx) = tokio::sync::mpsc::channel::<Address>(1024);
    match std::env::var("CLEAVE_GRPC_ENDPOINT") {
        Ok(ep) if !ep.is_empty() => {
            tokio::spawn(feed::grpc_loop(ep, feed_tx));
        }
        _ => drop(feed_tx), // closes the channel; the select arm goes dormant
    }

    loop {
        // Pick up newly listed series without a restart.
        if last_discover.elapsed().as_millis() as u64 >= rediscover_ms {
            match markets::discover(&rpc.base).await {
                Ok(e) => entries = e,
                Err(e) => tracing::warn!(err = %e, "re-discovery failed"),
            }
            last_discover = std::time::Instant::now();
        }
        for m in &entries {
            if let Err(e) = index_market(&rpc, &pool, &mut tracker, m).await {
                tracing::warn!(market = %m.market, err = %e, "index_market failed");
            }
        }

        // Until the next periodic pass, index any market whose book the gRPC
        // stream reports as written.
        let sleep = tokio::time::sleep(std::time::Duration::from_millis(interval));
        tokio::pin!(sleep);
        loop {
            tokio::select! {
                _ = &mut sleep => break,
                Some(key) = feed_rx.recv() => {
                    if let Some(m) = entries.iter().find(|m| m.pdas.book == key) {
                        if let Err(e) = index_market(&rpc, &pool, &mut tracker, m).await {
                            tracing::warn!(market = %m.market, err = %e, "index_market failed");
                        }
                    }
                }
            }
        }
    }
}
