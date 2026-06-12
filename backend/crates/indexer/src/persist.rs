//! Postgres writers. NUMERIC columns receive decimal text; every writer is
//! idempotent via ON CONFLICT, so re-polling the same slot is a no-op.

use anyhow::Result;
use cleave_backend_core::book::DerivedFill;
use cleave_backend_core::db::PgPool;
use cleave_backend_core::sdk::accounts::{MarkState, Market, OrderBook, Position, Settlement};
use cleave_backend_core::sdk::types::OptionKind;

fn kind_to_i16(kind: OptionKind) -> i16 {
    match kind {
        OptionKind::Call => 0,
        OptionKind::Put => 1,
    }
}

/// Upsert the static-ish market metadata row.
pub async fn upsert_market(pool: &PgPool, market: &str, m: &Market) -> Result<()> {
    sqlx::query(
        r#"INSERT INTO markets (market, underlying, strike, expiry_ts, kind, fee_bps, created_ts)
           VALUES ($1, $2, $3::numeric, $4, $5, $6, $7)
           ON CONFLICT (market) DO UPDATE SET
             underlying = EXCLUDED.underlying,
             strike = EXCLUDED.strike,
             expiry_ts = EXCLUDED.expiry_ts,
             kind = EXCLUDED.kind,
             fee_bps = EXCLUDED.fee_bps,
             created_ts = EXCLUDED.created_ts,
             updated_at = now()"#,
    )
    .bind(market)
    .bind(bs58::encode(m.underlying.as_ref()).into_string())
    .bind((m.strike).to_string())
    .bind(m.expiry_ts)
    .bind(kind_to_i16(m.kind))
    .bind(m.fee_bps as i32)
    .bind(m.created_ts)
    .execute(pool)
    .await?;
    Ok(())
}

/// Insert a batch of derived fills, assigning each a `seq` = its index within the
/// (market, slot) batch. Re-inserting the same batch is a no-op.
pub async fn insert_fills(
    pool: &PgPool,
    market: &str,
    slot: i64,
    fills: &[DerivedFill],
    ts: i64,
) -> Result<()> {
    for (seq, f) in fills.iter().enumerate() {
        sqlx::query(
            r#"INSERT INTO fills (market, slot, seq, price, qty, maker, taker_side, ts)
               VALUES ($1, $2, $3, $4::numeric, $5::numeric, $6, $7, $8)
               ON CONFLICT (market, slot, seq) DO NOTHING"#,
        )
        .bind(market)
        .bind(slot)
        .bind(seq as i64)
        .bind(f.price.to_string())
        .bind(f.qty.to_string())
        .bind(&f.maker)
        .bind(f.taker_side as i16)
        .bind(ts)
        .execute(pool)
        .await?;
    }
    Ok(())
}

/// Snapshot open interest for a (market, slot).
pub async fn insert_oi(
    pool: &PgPool,
    market: &str,
    slot: i64,
    oi_long: u64,
    oi_short: u64,
    ts: i64,
) -> Result<()> {
    sqlx::query(
        r#"INSERT INTO oi_snapshots (market, slot, oi_long, oi_short, ts)
           VALUES ($1, $2, $3::numeric, $4::numeric, $5)
           ON CONFLICT (market, slot) DO NOTHING"#,
    )
    .bind(market)
    .bind(slot)
    .bind(oi_long.to_string())
    .bind(oi_short.to_string())
    .bind(ts)
    .execute(pool)
    .await?;
    Ok(())
}

/// Record the mark/greeks state for a (market, slot).
pub async fn insert_iv(
    pool: &PgPool,
    market: &str,
    slot: i64,
    m: &MarkState,
    ts: i64,
) -> Result<()> {
    sqlx::query(
        r#"INSERT INTO iv_history (market, slot, spot, mark_price, iv_bps, delta, gamma, vega, theta, ts)
           VALUES ($1, $2, $3::numeric, $4::numeric, $5, $6::numeric, $7::numeric, $8::numeric, $9::numeric, $10)
           ON CONFLICT (market, slot) DO NOTHING"#,
    )
    .bind(market)
    .bind(slot)
    .bind(m.spot.to_string())
    .bind(m.mark_price.to_string())
    .bind(m.iv_bps as i32)
    .bind(m.delta.to_string())
    .bind(m.gamma.to_string())
    .bind(m.vega.to_string())
    .bind(m.theta.to_string())
    .bind(ts)
    .execute(pool)
    .await?;
    Ok(())
}

/// Upsert the settlement row for a settled market.
pub async fn upsert_settlement(
    pool: &PgPool,
    market: &str,
    s: &Settlement,
    slot: i64,
) -> Result<()> {
    sqlx::query(
        r#"INSERT INTO settlement_events
             (market, final_mark, payout_per_long, twap_sample_count, settled_ts, slot)
           VALUES ($1, $2::numeric, $3::numeric, $4, $5, $6)
           ON CONFLICT (market) DO UPDATE SET
             final_mark = EXCLUDED.final_mark,
             payout_per_long = EXCLUDED.payout_per_long,
             twap_sample_count = EXCLUDED.twap_sample_count,
             settled_ts = EXCLUDED.settled_ts,
             slot = EXCLUDED.slot"#,
    )
    .bind(market)
    .bind(s.final_mark.to_string())
    .bind(s.payout_per_long.to_string())
    .bind(s.twap_sample_count as i32)
    .bind(s.settled_ts)
    .bind(slot)
    .execute(pool)
    .await?;
    Ok(())
}

/// Upsert the latest position snapshot for an owner in a market.
pub async fn upsert_position(
    pool: &PgPool,
    market: &str,
    p: &Position,
    slot: i64,
    ts: i64,
) -> Result<()> {
    let owner = bs58::encode(p.owner.as_ref()).into_string();
    sqlx::query(
        r#"INSERT INTO position_snapshots
             (market, owner, collateral, locked, long_size, short_size,
              committed_short, is_margin, slot, ts)
           VALUES ($1, $2, $3::numeric, $4::numeric, $5::numeric, $6::numeric, $7::numeric, $8, $9, $10)
           ON CONFLICT (market, owner) DO UPDATE SET
             collateral = EXCLUDED.collateral,
             locked = EXCLUDED.locked,
             long_size = EXCLUDED.long_size,
             short_size = EXCLUDED.short_size,
             committed_short = EXCLUDED.committed_short,
             is_margin = EXCLUDED.is_margin,
             slot = EXCLUDED.slot,
             ts = EXCLUDED.ts"#,
    )
    .bind(market)
    .bind(owner)
    .bind(p.collateral.to_string())
    .bind(p.locked.to_string())
    .bind(p.long_size.to_string())
    .bind(p.short_size.to_string())
    .bind(p.committed_short.to_string())
    .bind(p.is_margin)
    .bind(slot)
    .bind(ts)
    .execute(pool)
    .await?;
    Ok(())
}

/// Fold one spot sample (micro-USD) into a candle bucket: first write opens
/// the candle, every later write in the same bucket extends high/low/close.
pub async fn upsert_spot_candle(
    pool: &PgPool,
    period_secs: i32,
    period_start: i64,
    spot_micro: u64,
) -> Result<()> {
    sqlx::query(
        r#"INSERT INTO spot_candles (period_secs, period_start, open, high, low, close)
           VALUES ($1, $2, $3::numeric, $3::numeric, $3::numeric, $3::numeric)
           ON CONFLICT (period_secs, period_start) DO UPDATE SET
             high  = GREATEST(spot_candles.high, EXCLUDED.close),
             low   = LEAST(spot_candles.low, EXCLUDED.close),
             close = EXCLUDED.close"#,
    )
    .bind(period_secs)
    .bind(period_start)
    .bind(spot_micro.to_string())
    .execute(pool)
    .await?;
    Ok(())
}

/// Markets past expiry whose tick history hasn't been compacted yet.
pub async fn uncompacted_closed_markets(pool: &PgPool, before_ts: i64) -> Result<Vec<String>> {
    use sqlx::Row;
    let rows = sqlx::query(
        "SELECT market FROM markets WHERE expiry_ts < $1 \
         AND market NOT IN (SELECT market FROM compacted_markets)",
    )
    .bind(before_ts)
    .fetch_all(pool)
    .await?;
    Ok(rows
        .iter()
        .filter_map(|r| r.try_get::<String, _>("market").ok())
        .collect())
}

/// Downsample a closed market's tick tables to one row per minute and record
/// the compaction. Fills are untouched: those are real trades.
pub async fn compact_market_ticks(pool: &PgPool, market: &str, now_ts: i64) -> Result<u64> {
    let mut removed = 0u64;

    // (table, bucket column, tiebreak column kept at max within the bucket)
    for (table, ts_col, keep_col) in [
        ("iv_history", "ts", "slot"),
        ("oi_snapshots", "ts", "slot"),
        ("commit_health", "ts", "slot"),
        ("venue_health", "ts", "ts"),
    ] {
        let sql = format!(
            "DELETE FROM {table} d USING ( \
               SELECT {ts_col} / 60 AS bucket, max({keep_col}) AS keep \
               FROM {table} WHERE market = $1 GROUP BY {ts_col} / 60 \
             ) k \
             WHERE d.market = $1 AND d.{ts_col} / 60 = k.bucket AND d.{keep_col} <> k.keep"
        );
        let res = sqlx::query(&sql).bind(market).execute(pool).await?;
        removed += res.rows_affected();
    }

    sqlx::query(
        "INSERT INTO compacted_markets (market, compacted_ts, rows_removed) \
         VALUES ($1, $2, $3) ON CONFLICT (market) DO NOTHING",
    )
    .bind(market)
    .bind(now_ts)
    .bind(removed as i64)
    .execute(pool)
    .await?;
    Ok(removed)
}

/// Delete candles at one resolution older than `before_ts`. Used to compact
/// 1s realtime ticks after retention; returns rows removed.
pub async fn prune_spot_candles(pool: &PgPool, period_secs: i32, before_ts: i64) -> Result<u64> {
    let res = sqlx::query(
        "DELETE FROM spot_candles WHERE period_secs = $1 AND period_start < $2",
    )
    .bind(period_secs)
    .bind(before_ts)
    .execute(pool)
    .await?;
    Ok(res.rows_affected())
}

/// Record commit-cadence health for a (market, slot).
pub async fn insert_commit_health(
    pool: &PgPool,
    market: &str,
    slot: i64,
    b: &OrderBook,
    delegated: bool,
    ts: i64,
) -> Result<()> {
    sqlx::query(
        r#"INSERT INTO commit_health
             (market, slot, last_commit_slot, fills_since_commit, delegated, ts)
           VALUES ($1, $2, $3, $4, $5, $6)
           ON CONFLICT (market, slot) DO NOTHING"#,
    )
    .bind(market)
    .bind(slot)
    .bind(b.last_commit_slot as i64)
    .bind(b.fills_since_last_commit as i32)
    .bind(delegated)
    .bind(ts)
    .execute(pool)
    .await?;
    Ok(())
}
