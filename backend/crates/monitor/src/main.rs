//! CLEAVE monitor - the admin's eyes. On a fixed cadence it reads every
//! market's chain state from both layers (delegation status, commit lag,
//! oracle sample freshness, mark/greeks, OI, settlement, cranker balance) and
//! appends one `venue_health` row per market to Postgres. The gateway serves
//! these rows at `/admin/health`; the app renders them at `/admin`. Read-only:
//! the monitor signs nothing.

mod health;

use std::collections::HashSet;
use std::time::{Instant, SystemTime, UNIX_EPOCH};

use anyhow::Result;
use cleave_backend_core::{
    config, db, init_tracing,
    markets::{self, MarketEntry},
    rpc::{self, dual, DualRpc, Rpc},
    sdk::accounts::{MarkState, OracleObservations, OrderBook, Settlement},
};
use solana_address::Address;
use sqlx::PgPool;

fn now_ts() -> i64 {
    SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_secs() as i64
}

async fn decode_account<T: borsh::BorshDeserialize>(rpc: &Rpc, key: &Address) -> Option<T> {
    let acc = rpc.account(key).await.ok()??;
    T::deserialize(&mut acc.data.as_slice()).ok()
}

#[derive(Debug, Default)]
struct HealthRow {
    expiry_ts: i64,
    delegated: bool,
    last_commit_slot: Option<i64>,
    commit_lag_slots: Option<i64>,
    fills_since_commit: Option<i32>,
    oracle_last_publish: Option<i64>,
    oracle_age_secs: Option<i64>,
    oracle_samples_window: Option<i32>,
    spot: Option<String>,
    mark_price: Option<String>,
    iv_bps: Option<i32>,
    oi_long: Option<String>,
    oi_short: Option<String>,
    settled: bool,
}

async fn sample_market(
    rpc: &DualRpc,
    m: &MarketEntry,
    er_slot: u64,
    now: i64,
) -> Result<HealthRow> {
    let mut row = HealthRow {
        expiry_ts: m.data.expiry_ts,
        ..Default::default()
    };

    // Delegation status comes from the base-layer owner of the book account.
    let book_acc = rpc.base.account(&m.pdas.book).await?;
    row.delegated = book_acc
        .as_ref()
        .map_or(false, |a| rpc::is_delegated(&a.owner));

    // Book state lives on the ER while delegated, base otherwise.
    let book_rpc = if row.delegated { &rpc.er } else { &rpc.base };
    if let Some(book) = decode_account::<OrderBook>(book_rpc, &m.pdas.book).await {
        row.last_commit_slot = Some(book.last_commit_slot as i64);
        row.commit_lag_slots =
            health::commit_lag(er_slot, book.last_commit_slot).map(|l| l as i64);
        row.fills_since_commit = Some(book.fills_since_last_commit as i32);
        row.oi_long = Some(book.open_interest_long.to_string());
        row.oi_short = Some(book.open_interest_short.to_string());
    }

    // Oracle observations + settlement stay on base.
    if let Some(obs) = decode_account::<OracleObservations>(&rpc.base, &m.pdas.oracle).await {
        if obs.last_publish_time > 0 {
            row.oracle_last_publish = Some(obs.last_publish_time);
            row.oracle_age_secs = Some(now.saturating_sub(obs.last_publish_time));
        }
        row.oracle_samples_window =
            Some(health::samples_in_window(&obs.samples, now, m.data.twap_window) as i32);
    }
    if let Some(s) = decode_account::<Settlement>(&rpc.base, &m.pdas.settlement).await {
        row.settled = s.settled;
    }

    // Mark follows the book's side.
    let mark_rpc = if row.delegated { &rpc.er } else { &rpc.base };
    if let Some(mark) = decode_account::<MarkState>(mark_rpc, &m.pdas.mark).await {
        row.spot = Some(mark.spot.to_string());
        row.mark_price = Some(mark.mark_price.to_string());
        row.iv_bps = Some(mark.iv_bps as i32);
    }

    Ok(row)
}

#[allow(clippy::too_many_arguments)]
async fn insert_row(
    pool: &PgPool,
    market: &str,
    ts: i64,
    base_slot: i64,
    er_slot: i64,
    cranker_lamports: Option<i64>,
    r: &HealthRow,
) -> Result<()> {
    sqlx::query(
        r#"INSERT INTO venue_health
             (market, ts, expiry_ts, base_slot, er_slot, delegated, last_commit_slot,
              commit_lag_slots, fills_since_commit, oracle_last_publish, oracle_age_secs,
              oracle_samples_window, spot, mark_price, iv_bps, oi_long, oi_short,
              settled, cranker_lamports)
           VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10, $11, $12,
                   $13::numeric, $14::numeric, $15, $16::numeric, $17::numeric, $18, $19)
           ON CONFLICT (market, ts) DO NOTHING"#,
    )
    .bind(market)
    .bind(ts)
    .bind(r.expiry_ts)
    .bind(base_slot)
    .bind(er_slot)
    .bind(r.delegated)
    .bind(r.last_commit_slot)
    .bind(r.commit_lag_slots)
    .bind(r.fills_since_commit)
    .bind(r.oracle_last_publish)
    .bind(r.oracle_age_secs)
    .bind(r.oracle_samples_window)
    .bind(r.spot.as_deref())
    .bind(r.mark_price.as_deref())
    .bind(r.iv_bps)
    .bind(r.oi_long.as_deref())
    .bind(r.oi_short.as_deref())
    .bind(r.settled)
    .bind(cranker_lamports)
    .execute(pool)
    .await?;
    Ok(())
}

#[tokio::main]
async fn main() -> Result<()> {
    init_tracing("monitor");
    let pool = db::connect().await?;
    db::migrate(&pool).await?;

    let rpc = dual();
    // Read-only service - it must never hold key material. To watch the cranker
    // wallet's SOL balance, set CLEAVE_CRANKER_PUBKEY (an address, not a key).
    let cranker: Option<Address> = std::env::var("CLEAVE_CRANKER_PUBKEY")
        .ok()
        .filter(|s| !s.is_empty())
        .and_then(|s| match s.parse() {
            Ok(a) => Some(a),
            Err(e) => {
                tracing::warn!(err = %e, "bad CLEAVE_CRANKER_PUBKEY; balance watch disabled");
                None
            }
        });
    let interval = config::env_num("CLEAVE_MONITOR_INTERVAL_MS", 5_000.0) as u64;
    let rediscover_ms = config::env_num("CLEAVE_DISCOVERY_INTERVAL_MS", 60_000.0) as u64;

    let mut entries = markets::discover(&rpc.base).await?;
    let mut last_discover = Instant::now();
    // Settled series stop changing; one final row an hour past expiry is
    // enough - without this the sample set grows by every series ever listed.
    let mut retired: HashSet<Address> = HashSet::new();
    tracing::info!(markets = entries.len(), "monitor started");

    loop {
        if last_discover.elapsed().as_millis() as u64 >= rediscover_ms {
            match markets::discover(&rpc.base).await {
                Ok(e) => entries = e,
                Err(e) => tracing::warn!(err = %e, "re-discovery failed"),
            }
            last_discover = Instant::now();
        }

        let now = now_ts();
        let base_slot = rpc.base.slot().await.unwrap_or(0);
        let er_slot = rpc.er.slot().await.unwrap_or(0);
        let cranker_lamports = match cranker {
            Some(pk) => rpc.base.balance(&pk).await.ok().map(|l| l as i64),
            None => None,
        };

        let mut agg = ServiceAgg::default();
        for m in &entries {
            if retired.contains(&m.market) {
                continue;
            }
            match sample_market(&rpc, m, er_slot, now).await {
                Ok(row) => {
                    if row.settled && now > m.data.expiry_ts + 3_600 {
                        retired.insert(m.market);
                    }
                    agg.fold(&row, m.data.expiry_ts, now);
                    let market = m.market.to_string();
                    if let Err(e) = insert_row(
                        &pool,
                        &market,
                        now,
                        base_slot as i64,
                        er_slot as i64,
                        cranker_lamports,
                        &row,
                    )
                    .await
                    {
                        tracing::warn!(market = %m.market, err = %e, "insert failed");
                    }
                }
                Err(e) => tracing::warn!(market = %m.market, err = %e, "sample failed"),
            }
        }
        agg.max_expiry = agg
            .max_expiry
            .max(entries.iter().map(|m| m.data.expiry_ts).max().unwrap_or(0));
        if let Err(e) = write_service_status(&pool, &agg, now).await {
            tracing::warn!(err = %e, "service_status write failed");
        }
        tokio::time::sleep(std::time::Duration::from_millis(interval)).await;
    }
}

/// Service liveness derived from what each crank OBSERVABLY produces - no
/// heartbeat plumbing in the cranks themselves.
#[derive(Default)]
struct ServiceAgg {
    live_markets: u32,
    /// Freshest oracle sample across live markets (keeper output).
    min_oracle_age: Option<i64>,
    /// Any live market with a positive spot in its mark (pricing output).
    priced: bool,
    /// Expired < 2h, not settled, not provably-unsettleable (settlement debt).
    settle_backlog: u32,
    /// Newest listed expiry (lister output).
    max_expiry: i64,
}

impl ServiceAgg {
    fn fold(&mut self, row: &HealthRow, expiry_ts: i64, now: i64) {
        if expiry_ts > now {
            self.live_markets += 1;
            if let Some(age) = row.oracle_age_secs {
                self.min_oracle_age =
                    Some(self.min_oracle_age.map_or(age, |m| m.min(age)));
            }
            if row.spot.as_deref().is_some_and(|s| s != "0") {
                self.priced = true;
            }
        } else if !row.settled
            && now - expiry_ts < 7_200
            && row.oracle_samples_window.unwrap_or(0) > 0
        {
            self.settle_backlog += 1;
        }
        self.max_expiry = self.max_expiry.max(expiry_ts);
    }
}

async fn write_service_status(pool: &PgPool, a: &ServiceAgg, now: i64) -> Result<()> {
    let keeper_ok = a.live_markets == 0 || a.min_oracle_age.is_some_and(|x| x < 180);
    let rows: [(&str, bool, String); 5] = [
        (
            "keeper",
            keeper_ok,
            match a.min_oracle_age {
                Some(age) => format!("freshest oracle sample {age}s ago"),
                None => "no oracle samples on live markets".into(),
            },
        ),
        (
            "pricing",
            a.live_markets == 0 || a.priced,
            if a.priced { "marks carry live spot".into() } else { "no live spot in marks".into() },
        ),
        (
            "settlement",
            a.settle_backlog == 0,
            format!("{} settleable series past expiry", a.settle_backlog),
        ),
        (
            "lister",
            a.max_expiry > now,
            format!("next expiry in {}s", (a.max_expiry - now).max(0)),
        ),
        ("monitor", true, format!("{} live markets sampled", a.live_markets)),
    ];
    // Indexer liveness from its own output: freshest commit_health row.
    let indexer_age: Option<i64> = sqlx::query_scalar::<_, Option<i64>>(
        "SELECT MAX(ts) FROM commit_health",
    )
    .fetch_one(pool)
    .await
    .ok()
    .flatten()
    .map(|t| now - t);
    let indexer = (
        "indexer",
        a.live_markets == 0 || indexer_age.is_some_and(|x| x < 60),
        match indexer_age {
            Some(age) => format!("last row {age}s ago"),
            None => "no rows yet".to_string(),
        },
    );
    for (service, ok, detail) in rows.into_iter().chain([indexer]) {
        sqlx::query(
            r#"INSERT INTO service_status (service, ok, detail, ts)
               VALUES ($1, $2, $3, $4)
               ON CONFLICT (service) DO UPDATE SET
                 ok = EXCLUDED.ok, detail = EXCLUDED.detail, ts = EXCLUDED.ts"#,
        )
        .bind(service)
        .bind(ok)
        .bind(detail)
        .bind(now)
        .execute(pool)
        .await?;
    }
    Ok(())
}
