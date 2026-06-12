//! Integration test for the indexer's Postgres writers.
//! Skips when Postgres is unreachable so `cargo test` stays green without a DB.

use cleave_backend_core::book::DerivedFill;
use cleave_backend_core::db;

fn db_url() -> String {
    std::env::var("CLEAVE_DATABASE_URL")
        .unwrap_or_else(|_| "postgres://cleave:cleave@localhost:5433/cleave".to_string())
}

#[path = "../src/persist.rs"]
mod persist;

#[tokio::test]
async fn writers_are_idempotent() {
    let pool = match db::connect_url(&db_url()).await {
        Ok(p) => p,
        Err(e) => {
            eprintln!("skipping persist_it: cannot connect to Postgres: {e}");
            return;
        }
    };

    db::migrate(&pool).await.expect("migrate");

    // Use a unique market key + slot so the test is self-contained and repeatable.
    let market = format!("IT_MARKET_{}", std::process::id());
    let slot: i64 = 999_000 + (std::process::id() as i64 % 1000);

    // Clean up any leftovers from a prior run.
    for table in ["fills", "oi_snapshots"] {
        let q = format!("DELETE FROM {table} WHERE market = $1");
        sqlx::query(&q).bind(&market).execute(&pool).await.expect("cleanup");
    }

    let fills = vec![
        DerivedFill { price: 101, qty: 3, maker: "MakerA".into(), taker_side: 0 },
        DerivedFill { price: 102, qty: 1, maker: "MakerB".into(), taker_side: 1 },
    ];

    // Insert the same batch twice; idempotent via ON CONFLICT DO NOTHING.
    persist::insert_fills(&pool, &market, slot, &fills, 1_700_000_000)
        .await
        .expect("insert fills 1");
    persist::insert_fills(&pool, &market, slot, &fills, 1_700_000_000)
        .await
        .expect("insert fills 2");

    let count: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM fills WHERE market = $1 AND slot = $2")
        .bind(&market)
        .bind(slot)
        .fetch_one(&pool)
        .await
        .expect("count fills");
    assert_eq!(count, fills.len() as i64, "fills insert must be idempotent");

    // OI: insert and read back.
    persist::insert_oi(&pool, &market, slot, 42, 7, 1_700_000_000)
        .await
        .expect("insert oi");

    let (oi_long, oi_short): (String, String) =
        sqlx::query_as("SELECT oi_long::text, oi_short::text FROM oi_snapshots WHERE market = $1 AND slot = $2")
            .bind(&market)
            .bind(slot)
            .fetch_one(&pool)
            .await
            .expect("read oi");
    assert_eq!(oi_long, "42");
    assert_eq!(oi_short, "7");

    // Cleanup.
    for table in ["fills", "oi_snapshots"] {
        let q = format!("DELETE FROM {table} WHERE market = $1");
        sqlx::query(&q).bind(&market).execute(&pool).await.expect("cleanup");
    }
}
