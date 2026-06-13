//! DB-gated integration test for the REST handlers.
//! Skips (returns Ok) when Postgres is unreachable so CI without a DB doesn't fail.

use cleave_backend_core::db;

// Binary-crate modules aren't importable from an integration test;
// compile rest.rs (self-contained) directly via #[path].
#[path = "../src/rest.rs"]
mod rest_shim;

fn db_url() -> String {
    std::env::var("CLEAVE_DATABASE_URL")
        .unwrap_or_else(|_| "postgres://cleave:cleave@localhost:5433/cleave".to_string())
}

#[tokio::test]
async fn rest_handlers_against_live_db() {
    let url = db_url();
    let pool = match db::connect_url(&url).await {
        Ok(p) => p,
        Err(e) => {
            eprintln!("skipping rest_it: db unreachable ({e})");
            return;
        }
    };

    if db::migrate(&pool).await.is_err() {
        eprintln!("skipping rest_it: migrate failed");
        return;
    }

    let market = "TESTMARKET_REST_IT";

    // Clean any prior rows from a previous run.
    let _ = sqlx::query("DELETE FROM fills WHERE market = $1")
        .bind(market)
        .execute(&pool)
        .await;
    let _ = sqlx::query("DELETE FROM oi_snapshots WHERE market = $1")
        .bind(market)
        .execute(&pool)
        .await;
    let _ = sqlx::query("DELETE FROM markets WHERE market = $1")
        .bind(market)
        .execute(&pool)
        .await;

    // Insert a market row.
    sqlx::query(
        "INSERT INTO markets (market, underlying, strike, expiry_ts, kind, fee_bps, market_idx, created_ts) \
         VALUES ($1, 'SOL', '1000000', 1700000000, 0, 5, 0, 1699000000) \
         ON CONFLICT (market) DO NOTHING",
    )
    .bind(market)
    .execute(&pool)
    .await
    .expect("insert market");

    // Insert two fills.
    for (slot, seq, price) in [(10i64, 1i64, "1500000"), (11i64, 2i64, "1501000")] {
        sqlx::query(
            "INSERT INTO fills (market, slot, seq, price, qty, maker, taker_side, ts) \
             VALUES ($1, $2, $3, $4::numeric, '1000000000', 'MakerPubkey', 0, 1699000100) \
             ON CONFLICT (market, slot, seq) DO NOTHING",
        )
        .bind(market)
        .bind(slot)
        .bind(seq)
        .bind(price)
        .execute(&pool)
        .await
        .expect("insert fill");
    }

    // Insert two OI snapshots.
    for slot in [10i64, 11i64] {
        sqlx::query(
            "INSERT INTO oi_snapshots (market, slot, oi_long, oi_short, ts) \
             VALUES ($1, $2, '5000000000', '5000000000', 1699000100) \
             ON CONFLICT (market, slot) DO NOTHING",
        )
        .bind(market)
        .bind(slot)
        .execute(&pool)
        .await
        .expect("insert oi");
    }

    // markets handler returns an array containing our market.
    let markets = rest_shim::get_markets(&pool).await;
    let arr = markets.as_array().expect("markets is array");
    assert!(
        arr.iter().any(|m| m["market"] == market),
        "markets should contain inserted market"
    );

    // fills handler returns 2 rows, NUMERIC kept as string.
    let fills = rest_shim::get_fills(&pool, market, 0, None).await;
    let farr = fills.as_array().expect("fills is array");
    assert_eq!(farr.len(), 2, "two fills expected");
    assert!(farr[0]["price"].is_string(), "price kept as string");
    assert_eq!(farr[0]["maker"], "MakerPubkey");

    // owner filter keeps only that maker's fills.
    let mine = rest_shim::get_fills(&pool, market, 0, Some("MakerPubkey")).await;
    assert_eq!(mine.as_array().unwrap().len(), 2, "both fills are MakerPubkey's");
    let other = rest_shim::get_fills(&pool, market, 0, Some("SomeoneElse")).await;
    assert_eq!(other.as_array().unwrap().len(), 0, "no fills for a stranger");

    // since filter excludes everything when in the future.
    let none = rest_shim::get_fills(&pool, market, 9_999_999_999, None).await;
    assert_eq!(none.as_array().unwrap().len(), 0);

    // oi handler returns rows with string oi values.
    let oi = rest_shim::get_oi(&pool, market, 0).await;
    let oarr = oi.as_array().expect("oi is array");
    assert_eq!(oarr.len(), 2, "two oi rows expected");
    assert!(oarr[0]["oi_long"].is_string());

    // risk handler returns an object keyed by market with sub-objects.
    let risk = rest_shim::get_risk(&pool, market).await;
    assert!(risk.is_object(), "risk is object");
    assert_eq!(risk["market"], market);
    assert!(risk.get("oi").is_some());
    // oi sub-object populated from our snapshots.
    assert!(risk["oi"].is_object(), "risk.oi populated");

    // settlement is null (none inserted); must not error.
    let settle = rest_shim::get_settlement(&pool, market).await;
    assert!(settle.is_null());

    // iv_history empty but well-formed.
    let iv = rest_shim::get_iv_history(&pool, market, 0).await;
    assert!(iv.is_array());

    // cleanup.
    let _ = sqlx::query("DELETE FROM fills WHERE market = $1")
        .bind(market)
        .execute(&pool)
        .await;
    let _ = sqlx::query("DELETE FROM oi_snapshots WHERE market = $1")
        .bind(market)
        .execute(&pool)
        .await;
    let _ = sqlx::query("DELETE FROM markets WHERE market = $1")
        .bind(market)
        .execute(&pool)
        .await;
}
