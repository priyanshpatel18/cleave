//! REST history handlers. Queries are parameterized and row-capped; NUMERIC
//! columns stay decimal text so full u64/i128 precision survives JSON.

use cleave_backend_core::db::PgPool;
use serde_json::{json, Value};
use sqlx::Row;

const LIMIT: i64 = 1000;
/// Candles need more headroom: a full hourly market at 1s resolution is
/// 3,600 rows; 7,200 covers two hours of ticks or 5 days of 1m.
const CANDLE_LIMIT: i64 = 7_200;

/// Helper: read an optional NUMERIC/text column as a JSON value (string or null).
fn text_or_null(row: &sqlx::postgres::PgRow, col: &str) -> Value {
    match row.try_get::<Option<String>, _>(col) {
        Ok(Some(s)) => Value::String(s),
        _ => Value::Null,
    }
}

fn text(row: &sqlx::postgres::PgRow, col: &str) -> Value {
    Value::String(row.try_get::<String, _>(col).unwrap_or_default())
}

fn int(row: &sqlx::postgres::PgRow, col: &str) -> Value {
    json!(row.try_get::<i64, _>(col).unwrap_or(0))
}

pub async fn get_markets(pool: &PgPool) -> Value {
    let rows = sqlx::query(
        "SELECT market, underlying, strike::text AS strike, expiry_ts, kind, fee_bps, \
         market_idx, created_ts \
         FROM markets ORDER BY market_idx NULLS LAST LIMIT $1",
    )
    .bind(LIMIT)
    .fetch_all(pool)
    .await;

    match rows {
        Ok(rows) => Value::Array(
            rows.iter()
                .map(|r| {
                    json!({
                        "market": text(r, "market"),
                        "underlying": text(r, "underlying"),
                        "strike": text_or_null(r, "strike"),
                        "expiry_ts": int(r, "expiry_ts"),
                        "kind": json!(r.try_get::<i16, _>("kind").unwrap_or(0)),
                        "fee_bps": json!(r.try_get::<i32, _>("fee_bps").unwrap_or(0)),
                        "market_idx": match r.try_get::<Option<i32>, _>("market_idx") {
                            Ok(Some(v)) => json!(v),
                            _ => Value::Null,
                        },
                        "created_ts": int(r, "created_ts"),
                    })
                })
                .collect(),
        ),
        Err(e) => err_value(&e),
    }
}

/// Fills for a market since `since_i64`. When `owner` is set, only fills where
/// that wallet was the resting MAKER are returned - the per-user trade history.
/// (Taker-side fills aren't attributable from book-diff derivation; see the
/// `taker` follow-up note on the indexer.)
pub async fn get_fills(pool: &PgPool, market: &str, since_i64: i64, owner: Option<&str>) -> Value {
    const SELECT: &str = "SELECT market, slot, seq, price::text AS price, qty::text AS qty, \
         maker, taker_side, ts FROM fills WHERE market = $1 AND ts >= $2";
    let rows = match owner {
        Some(owner) => {
            sqlx::query(&format!(
                "{SELECT} AND maker = $3 ORDER BY ts DESC LIMIT $4"
            ))
            .bind(market)
            .bind(since_i64)
            .bind(owner)
            .bind(LIMIT)
            .fetch_all(pool)
            .await
        }
        None => {
            sqlx::query(&format!("{SELECT} ORDER BY ts DESC LIMIT $3"))
                .bind(market)
                .bind(since_i64)
                .bind(LIMIT)
                .fetch_all(pool)
                .await
        }
    };

    match rows {
        Ok(rows) => Value::Array(
            rows.iter()
                .map(|r| {
                    json!({
                        "market": text(r, "market"),
                        "slot": int(r, "slot"),
                        "seq": int(r, "seq"),
                        "price": text_or_null(r, "price"),
                        "qty": text_or_null(r, "qty"),
                        "maker": text(r, "maker"),
                        "taker_side": json!(r.try_get::<i16, _>("taker_side").unwrap_or(0)),
                        "ts": int(r, "ts"),
                    })
                })
                .collect(),
        ),
        Err(e) => err_value(&e),
    }
}

pub async fn get_oi(pool: &PgPool, market: &str, since_i64: i64) -> Value {
    let rows = sqlx::query(
        "SELECT market, slot, oi_long::text AS oi_long, oi_short::text AS oi_short, ts \
         FROM oi_snapshots WHERE market = $1 AND ts >= $2 ORDER BY ts DESC LIMIT $3",
    )
    .bind(market)
    .bind(since_i64)
    .bind(LIMIT)
    .fetch_all(pool)
    .await;

    match rows {
        Ok(rows) => Value::Array(
            rows.iter()
                .map(|r| {
                    json!({
                        "market": text(r, "market"),
                        "slot": int(r, "slot"),
                        "oi_long": text_or_null(r, "oi_long"),
                        "oi_short": text_or_null(r, "oi_short"),
                        "ts": int(r, "ts"),
                    })
                })
                .collect(),
        ),
        Err(e) => err_value(&e),
    }
}

pub async fn get_iv_history(pool: &PgPool, market: &str, since_i64: i64) -> Value {
    let rows = sqlx::query(
        "SELECT market, slot, spot::text AS spot, mark_price::text AS mark_price, iv_bps, \
         delta::text AS delta, gamma::text AS gamma, vega::text AS vega, \
         theta::text AS theta, ts \
         FROM iv_history WHERE market = $1 AND ts >= $2 ORDER BY ts DESC LIMIT $3",
    )
    .bind(market)
    .bind(since_i64)
    .bind(LIMIT)
    .fetch_all(pool)
    .await;

    match rows {
        Ok(rows) => Value::Array(rows.iter().map(iv_row).collect()),
        Err(e) => err_value(&e),
    }
}

fn iv_row(r: &sqlx::postgres::PgRow) -> Value {
    json!({
        "market": text(r, "market"),
        "slot": int(r, "slot"),
        "spot": text_or_null(r, "spot"),
        "mark_price": text_or_null(r, "mark_price"),
        "iv_bps": json!(r.try_get::<i32, _>("iv_bps").unwrap_or(0)),
        "delta": text_or_null(r, "delta"),
        "gamma": text_or_null(r, "gamma"),
        "vega": text_or_null(r, "vega"),
        "theta": text_or_null(r, "theta"),
        "ts": int(r, "ts"),
    })
}

pub async fn get_settlement(pool: &PgPool, market: &str) -> Value {
    let row = sqlx::query(
        "SELECT market, final_mark::text AS final_mark, \
         payout_per_long::text AS payout_per_long, twap_sample_count, settled_ts, slot \
         FROM settlement_events WHERE market = $1 LIMIT 1",
    )
    .bind(market)
    .fetch_optional(pool)
    .await;

    match row {
        Ok(Some(r)) => settlement_row(&r),
        Ok(None) => Value::Null,
        Err(e) => err_value(&e),
    }
}

fn settlement_row(r: &sqlx::postgres::PgRow) -> Value {
    json!({
        "market": text(r, "market"),
        "final_mark": text_or_null(r, "final_mark"),
        "payout_per_long": text_or_null(r, "payout_per_long"),
        "twap_sample_count": json!(r.try_get::<i32, _>("twap_sample_count").unwrap_or(0)),
        "settled_ts": int(r, "settled_ts"),
        "slot": int(r, "slot"),
    })
}

/// Spot OHLC history for the terminal chart, ascending by bucket.
/// Values are micro-USD decimal text.
pub async fn get_candles(pool: &PgPool, period_secs: i64, since_i64: i64) -> Value {
    let rows = sqlx::query(
        "SELECT period_start, open::text AS open, high::text AS high, \
         low::text AS low, close::text AS close \
         FROM spot_candles WHERE period_secs = $1 AND period_start >= $2 \
         ORDER BY period_start DESC LIMIT $3",
    )
    .bind(period_secs)
    .bind(since_i64)
    .bind(CANDLE_LIMIT)
    .fetch_all(pool)
    .await;

    match rows {
        Ok(rows) => Value::Array(
            rows.iter()
                .rev()
                .map(|r| {
                    json!({
                        "time": int(r, "period_start"),
                        "open": text_or_null(r, "open"),
                        "high": text_or_null(r, "high"),
                        "low": text_or_null(r, "low"),
                        "close": text_or_null(r, "close"),
                    })
                })
                .collect(),
        ),
        Err(e) => err_value(&e),
    }
}

/// Aggregate risk view per market: the latest commit_health row joined with the
/// latest iv_history + oi_snapshot, plus settlement (if any).
pub async fn get_risk(pool: &PgPool, market: &str) -> Value {
    // Latest commit_health for the market.
    let health = sqlx::query(
        "SELECT market, slot, last_commit_slot, fills_since_commit, delegated, ts \
         FROM commit_health WHERE market = $1 ORDER BY slot DESC LIMIT 1",
    )
    .bind(market)
    .fetch_optional(pool)
    .await;

    let health_json = match health {
        Ok(Some(r)) => json!({
            "slot": int(&r, "slot"),
            "last_commit_slot": int(&r, "last_commit_slot"),
            "fills_since_commit": json!(r.try_get::<i32, _>("fills_since_commit").unwrap_or(0)),
            "delegated": json!(r.try_get::<bool, _>("delegated").unwrap_or(false)),
            "ts": int(&r, "ts"),
        }),
        Ok(None) => Value::Null,
        Err(e) => return err_value(&e),
    };

    // Latest iv_history.
    let iv = sqlx::query(
        "SELECT market, slot, spot::text AS spot, mark_price::text AS mark_price, iv_bps, \
         delta::text AS delta, gamma::text AS gamma, vega::text AS vega, \
         theta::text AS theta, ts \
         FROM iv_history WHERE market = $1 ORDER BY slot DESC LIMIT 1",
    )
    .bind(market)
    .fetch_optional(pool)
    .await;
    let iv_json = match iv {
        Ok(Some(r)) => iv_row(&r),
        Ok(None) => Value::Null,
        Err(e) => return err_value(&e),
    };

    // Latest oi snapshot.
    let oi = sqlx::query(
        "SELECT market, slot, oi_long::text AS oi_long, oi_short::text AS oi_short, ts \
         FROM oi_snapshots WHERE market = $1 ORDER BY slot DESC LIMIT 1",
    )
    .bind(market)
    .fetch_optional(pool)
    .await;
    let oi_json = match oi {
        Ok(Some(r)) => json!({
            "slot": int(&r, "slot"),
            "oi_long": text_or_null(&r, "oi_long"),
            "oi_short": text_or_null(&r, "oi_short"),
            "ts": int(&r, "ts"),
        }),
        Ok(None) => Value::Null,
        Err(e) => return err_value(&e),
    };

    // Settlement (reuse handler).
    let settlement = get_settlement(pool, market).await;

    json!({
        "market": market,
        "commit_health": health_json,
        "iv": iv_json,
        "oi": oi_json,
        "settlement": settlement,
    })
}

/// Global risk dashboard: one entry per market with the freshest commit lag, OI,
/// oracle/mark freshness, and settled flag. Used when `/risk` has no `market`.
pub async fn get_risk_all(pool: &PgPool) -> Value {
    let markets = sqlx::query("SELECT market FROM markets ORDER BY market")
        .fetch_all(pool)
        .await;
    let rows = match markets {
        Ok(r) => r,
        Err(e) => return err_value(&e),
    };
    let mut out = Vec::new();
    for r in &rows {
        if let Ok(m) = r.try_get::<String, _>("market") {
            out.push(get_risk(pool, &m).await);
        }
    }
    json!({ "markets": out })
}

fn opt_int(row: &sqlx::postgres::PgRow, col: &str) -> Value {
    match row.try_get::<Option<i64>, _>(col) {
        Ok(Some(v)) => json!(v),
        _ => Value::Null,
    }
}

fn opt_i32(row: &sqlx::postgres::PgRow, col: &str) -> Value {
    match row.try_get::<Option<i32>, _>(col) {
        Ok(Some(v)) => json!(v),
        _ => Value::Null,
    }
}

fn venue_health_row(r: &sqlx::postgres::PgRow) -> Value {
    json!({
        "market": text(r, "market"),
        "ts": int(r, "ts"),
        "expiry_ts": int(r, "expiry_ts"),
        "base_slot": int(r, "base_slot"),
        "er_slot": int(r, "er_slot"),
        "delegated": json!(r.try_get::<bool, _>("delegated").unwrap_or(false)),
        "last_commit_slot": opt_int(r, "last_commit_slot"),
        "commit_lag_slots": opt_int(r, "commit_lag_slots"),
        "fills_since_commit": opt_i32(r, "fills_since_commit"),
        "oracle_last_publish": opt_int(r, "oracle_last_publish"),
        "oracle_age_secs": opt_int(r, "oracle_age_secs"),
        "oracle_samples_window": opt_i32(r, "oracle_samples_window"),
        "spot": text_or_null(r, "spot"),
        "mark_price": text_or_null(r, "mark_price"),
        "iv_bps": opt_i32(r, "iv_bps"),
        "oi_long": text_or_null(r, "oi_long"),
        "oi_short": text_or_null(r, "oi_short"),
        "settled": json!(r.try_get::<bool, _>("settled").unwrap_or(false)),
        "cranker_lamports": opt_int(r, "cranker_lamports"),
    })
}

/// Admin dashboard: the monitor's freshest `venue_health` row per market,
/// plus the derived per-service status table.
pub async fn get_venue_health_latest(pool: &PgPool) -> Value {
    let rows = sqlx::query(
        "SELECT DISTINCT ON (market) market, ts, expiry_ts, base_slot, er_slot, delegated, \
         last_commit_slot, commit_lag_slots, fills_since_commit, oracle_last_publish, \
         oracle_age_secs, oracle_samples_window, spot::text AS spot, \
         mark_price::text AS mark_price, iv_bps, oi_long::text AS oi_long, \
         oi_short::text AS oi_short, settled, cranker_lamports \
         FROM venue_health ORDER BY market, ts DESC",
    )
    .fetch_all(pool)
    .await;
    let services = sqlx::query("SELECT service, ok, detail, ts FROM service_status ORDER BY service")
        .fetch_all(pool)
        .await
        .map(|rows| {
            rows.iter()
                .map(|r| {
                    json!({
                        "service": text(r, "service"),
                        "ok": json!(r.try_get::<bool, _>("ok").unwrap_or(false)),
                        "detail": text(r, "detail"),
                        "ts": int(r, "ts"),
                    })
                })
                .collect::<Vec<_>>()
        })
        .unwrap_or_default();
    match rows {
        Ok(rows) => json!({
            "markets": rows.iter().map(venue_health_row).collect::<Vec<_>>(),
            "services": services,
        }),
        Err(e) => err_value(&e),
    }
}

/// One frame of the realtime admin stream: /admin/health payload plus the
/// newest 1s candle bucket.
pub async fn get_admin_stream_payload(pool: &PgPool) -> Value {
    let mut v = get_venue_health_latest(pool).await;
    let last = sqlx::query(
        "SELECT max(period_start) AS ts FROM spot_candles WHERE period_secs = 1",
    )
    .fetch_optional(pool)
    .await;
    let last_ts = match last {
        Ok(Some(r)) => opt_int(&r, "ts"),
        _ => Value::Null,
    };
    if let Value::Object(map) = &mut v {
        map.insert("last_candle_ts".into(), last_ts);
    }
    v
}

/// Admin dashboard: `venue_health` time series for one market.
pub async fn get_venue_health_history(pool: &PgPool, market: &str, since_i64: i64) -> Value {
    let rows = sqlx::query(
        "SELECT market, ts, expiry_ts, base_slot, er_slot, delegated, last_commit_slot, \
         commit_lag_slots, fills_since_commit, oracle_last_publish, oracle_age_secs, \
         oracle_samples_window, spot::text AS spot, mark_price::text AS mark_price, iv_bps, \
         oi_long::text AS oi_long, oi_short::text AS oi_short, settled, cranker_lamports \
         FROM venue_health WHERE market = $1 AND ts >= $2 ORDER BY ts DESC LIMIT $3",
    )
    .bind(market)
    .bind(since_i64)
    .bind(LIMIT)
    .fetch_all(pool)
    .await;
    match rows {
        Ok(rows) => Value::Array(rows.iter().map(venue_health_row).collect()),
        Err(e) => err_value(&e),
    }
}

fn err_value(e: &sqlx::Error) -> Value {
    tracing::warn!(err = %e, "rest query failed");
    json!({ "error": e.to_string() })
}
