//! Postgres access via sqlx; schema applied by every service on boot.
//! NUMERIC columns hold u64/i128 values as their decimal text.

use anyhow::Result;
use sqlx::postgres::PgPoolOptions;
pub use sqlx::PgPool;

use crate::config::database_url;

pub const SCHEMA: &str = r#"
CREATE TABLE IF NOT EXISTS markets (
  market        TEXT PRIMARY KEY,
  underlying    TEXT NOT NULL,
  strike        NUMERIC NOT NULL,
  expiry_ts     BIGINT NOT NULL,
  kind          SMALLINT NOT NULL,
  fee_bps       INT NOT NULL,
  market_idx    INT,
  created_ts    BIGINT NOT NULL,
  updated_at    TIMESTAMPTZ NOT NULL DEFAULT now()
);

CREATE TABLE IF NOT EXISTS fills (
  market        TEXT NOT NULL,
  slot          BIGINT NOT NULL,
  seq           BIGINT NOT NULL,
  price         NUMERIC NOT NULL,
  qty           NUMERIC NOT NULL,
  maker         TEXT NOT NULL,
  taker_side    SMALLINT NOT NULL,
  ts            BIGINT NOT NULL,
  PRIMARY KEY (market, slot, seq)
);
CREATE INDEX IF NOT EXISTS fills_market_ts ON fills (market, ts DESC);

CREATE TABLE IF NOT EXISTS oi_snapshots (
  market        TEXT NOT NULL,
  slot          BIGINT NOT NULL,
  oi_long       NUMERIC NOT NULL,
  oi_short      NUMERIC NOT NULL,
  ts            BIGINT NOT NULL,
  PRIMARY KEY (market, slot)
);

CREATE TABLE IF NOT EXISTS iv_history (
  market        TEXT NOT NULL,
  slot          BIGINT NOT NULL,
  spot          NUMERIC NOT NULL,
  mark_price    NUMERIC NOT NULL,
  iv_bps        INT NOT NULL,
  delta         NUMERIC,
  gamma         NUMERIC,
  vega          NUMERIC,
  theta         NUMERIC,
  ts            BIGINT NOT NULL,
  PRIMARY KEY (market, slot)
);
CREATE INDEX IF NOT EXISTS iv_market_ts ON iv_history (market, ts DESC);

CREATE TABLE IF NOT EXISTS settlement_events (
  market        TEXT PRIMARY KEY,
  final_mark    NUMERIC NOT NULL,
  payout_per_long NUMERIC NOT NULL,
  twap_sample_count INT NOT NULL,
  settled_ts    BIGINT NOT NULL,
  slot          BIGINT NOT NULL
);

CREATE TABLE IF NOT EXISTS position_snapshots (
  market        TEXT NOT NULL,
  owner         TEXT NOT NULL,
  collateral    NUMERIC NOT NULL,
  locked        NUMERIC NOT NULL,
  long_size     NUMERIC NOT NULL,
  short_size    NUMERIC NOT NULL,
  committed_short NUMERIC NOT NULL,
  is_margin     BOOLEAN NOT NULL,
  slot          BIGINT NOT NULL,
  ts            BIGINT NOT NULL,
  PRIMARY KEY (market, owner)
);

CREATE TABLE IF NOT EXISTS commit_health (
  market        TEXT NOT NULL,
  slot          BIGINT NOT NULL,
  last_commit_slot BIGINT NOT NULL,
  fills_since_commit INT NOT NULL,
  delegated     BOOLEAN NOT NULL,
  ts            BIGINT NOT NULL,
  PRIMARY KEY (market, slot)
);

CREATE TABLE IF NOT EXISTS venue_health (
  market        TEXT NOT NULL,
  ts            BIGINT NOT NULL,
  expiry_ts     BIGINT NOT NULL,
  base_slot     BIGINT NOT NULL,
  er_slot       BIGINT NOT NULL,
  delegated     BOOLEAN NOT NULL,
  last_commit_slot BIGINT,
  commit_lag_slots BIGINT,
  fills_since_commit INT,
  oracle_last_publish BIGINT,
  oracle_age_secs BIGINT,
  oracle_samples_window INT,
  spot          NUMERIC,
  mark_price    NUMERIC,
  iv_bps        INT,
  oi_long       NUMERIC,
  oi_short      NUMERIC,
  settled       BOOLEAN NOT NULL,
  cranker_lamports BIGINT,
  PRIMARY KEY (market, ts)
);
CREATE INDEX IF NOT EXISTS venue_health_market_ts ON venue_health (market, ts DESC);

CREATE TABLE IF NOT EXISTS service_status (
  service       TEXT PRIMARY KEY,
  ok            BOOLEAN NOT NULL,
  detail        TEXT NOT NULL,
  ts            BIGINT NOT NULL
);

-- Markets whose per-second tick rows were downsampled to 1/min after expiry.
CREATE TABLE IF NOT EXISTS compacted_markets (
  market        TEXT PRIMARY KEY,
  compacted_ts  BIGINT NOT NULL,
  rows_removed  BIGINT NOT NULL
);

-- Spot OHLC candles for the underlying (micro-USD), upserted tick-by-tick.
CREATE TABLE IF NOT EXISTS spot_candles (
  period_secs   INT NOT NULL,
  period_start  BIGINT NOT NULL,
  open          NUMERIC NOT NULL,
  high          NUMERIC NOT NULL,
  low           NUMERIC NOT NULL,
  close         NUMERIC NOT NULL,
  PRIMARY KEY (period_secs, period_start)
);
CREATE INDEX IF NOT EXISTS spot_candles_period ON spot_candles (period_secs, period_start DESC);
"#;

pub async fn connect() -> Result<PgPool> {
    connect_url(&database_url()).await
}

pub async fn connect_url(url: &str) -> Result<PgPool> {
    let pool = PgPoolOptions::new()
        .max_connections(
            std::env::var("CLEAVE_DB_POOL")
                .ok()
                .and_then(|s| s.parse().ok())
                .unwrap_or(10),
        )
        .connect(url)
        .await?;
    Ok(pool)
}

pub async fn migrate(pool: &PgPool) -> Result<()> {
    sqlx::raw_sql(SCHEMA).execute(pool).await?;
    tracing::info!("schema applied");
    Ok(())
}
