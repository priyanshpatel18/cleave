//! CLEAVE delta hedger: computes the book's net option delta and serves the
//! offsetting perp hedge target over HTTP. Read-only on CLEAVE (pubkey, never a keypair).

use std::sync::Arc;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use anyhow::Result;
use axum::{extract::State, response::IntoResponse, routing::get, Json, Router};
use borsh::BorshDeserialize;
use cleave_backend_core::{
    config, init_tracing, markets, pda,
    rpc::{dual, DualRpc, Rpc},
    sdk::accounts::{MarkState, Position},
};
use serde_json::{json, Value};
use solana_address::Address;
use tokio::sync::Mutex;
use tower_http::cors::CorsLayer;

fn now_ts() -> i64 {
    SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_secs() as i64
}

async fn decode_account<T: BorshDeserialize>(rpc: &Rpc, key: &Address) -> Option<T> {
    let acc = rpc.account(key).await.ok()??;
    T::deserialize(&mut acc.data.as_slice()).ok()
}

struct HedgerState {
    /// Latest computed CLEAVE-side exposure.
    status: Value,
    /// Latest report from the Flash executor (None until it phones home).
    flash: Option<Value>,
}

impl Default for HedgerState {
    fn default() -> Self {
        // /status must always be an object; clients key off `warming_up`/`error`.
        Self { status: json!({ "warming_up": true }), flash: None }
    }
}

type Shared = Arc<Mutex<HedgerState>>;

/// One pass: net delta across every live market for the MM key.
async fn compute(rpc: &DualRpc, mm: &Address) -> Value {
    let now = now_ts();
    let entries = match markets::discover(&rpc.base).await {
        Ok(e) => e,
        Err(e) => {
            return json!({ "ts": now, "error": format!("discovery failed: {e}") });
        }
    };

    let mut per_market = Vec::new();
    let mut net_delta_sol = 0f64;
    let mut spot_usd = 0f64;

    for m in entries.iter().filter(|m| m.data.expiry_ts > now) {
        let position = pda::position_pda(&m.market, mm);
        let Some(p) = decode_account::<Position>(&rpc.er, &position).await else {
            continue; // MM has no position on this market (yet)
        };
        let Some(mark) = decode_account::<MarkState>(&rpc.er, &m.pdas.mark).await else {
            continue;
        };
        // Sizes are WHOLE contracts (one contract = one SOL of underlying);
        // greeks are micro-scaled.
        let contracts = p.long_size as f64 - p.short_size as f64;
        let delta = mark.delta as f64 / 1e6;
        let market_delta_sol = contracts * delta;
        net_delta_sol += market_delta_sol;
        if mark.spot > 0 {
            spot_usd = mark.spot as f64 / 1e6;
        }
        per_market.push(json!({
            "market": m.market.to_string(),
            "expiry_ts": m.data.expiry_ts,
            "contracts_net": contracts,
            "option_delta": delta,
            "delta_sol": market_delta_sol,
        }));
    }

    let min_hedge = config::env_num("CLEAVE_HEDGE_MIN_DELTA_SOL", 0.05);
    json!({
        "ts": now,
        "mm": mm.to_string(),
        "markets": per_market,
        "net_delta_sol": net_delta_sol,
        // The hedge OFFSETS the book: long options delta -> short perps.
        "target_hedge_sol": -net_delta_sol,
        "min_hedge_sol": min_hedge,
        "spot_usd": spot_usd,
        "hedge_venue": "flash-trade",
    })
}

async fn get_status(State(st): State<Shared>) -> impl IntoResponse {
    let s = st.lock().await;
    let mut v = s.status.clone();
    if let Value::Object(map) = &mut v {
        map.insert("flash".into(), s.flash.clone().unwrap_or(Value::Null));
        map.insert(
            "mode".into(),
            json!(s
                .flash
                .as_ref()
                .and_then(|f| f.get("live"))
                .and_then(Value::as_bool)
                .map_or("paper", |l| if l { "live" } else { "paper" })),
        );
    }
    Json(v)
}

/// The Flash executor reports its side (position size, venue price, live flag).
async fn post_flash_state(
    State(st): State<Shared>,
    axum::extract::Json(mut body): axum::extract::Json<Value>,
) -> impl IntoResponse {
    if let Value::Object(map) = &mut body {
        map.insert("updated_ts".into(), json!(now_ts()));
    }
    st.lock().await.flash = Some(body);
    Json(json!({ "ok": true }))
}

#[tokio::main]
async fn main() -> Result<()> {
    init_tracing("hedger");
    let rpc = dual();

    // MM pubkey (falls back to cranker pubkey). Empty values count as unset,
    // since .env templates ship `CLEAVE_MM_PUBKEY=`.
    let mm: Address = ["CLEAVE_MM_PUBKEY", "CLEAVE_CRANKER_PUBKEY"]
        .iter()
        .find_map(|k| std::env::var(k).ok().filter(|v| !v.trim().is_empty()))
        .ok_or_else(|| anyhow::anyhow!("set CLEAVE_MM_PUBKEY or CLEAVE_CRANKER_PUBKEY"))?
        .trim()
        .parse()
        .map_err(|_| anyhow::anyhow!("bad CLEAVE_MM_PUBKEY"))?;

    let interval = config::env_num("CLEAVE_HEDGER_INTERVAL_MS", 2_000.0) as u64;
    let port = config::env_num("CLEAVE_HEDGER_PORT", 8790.0) as u16;

    let state: Shared = Arc::new(Mutex::new(HedgerState::default()));

    {
        let state = state.clone();
        tokio::spawn(async move {
            loop {
                let status = compute(&rpc, &mm).await;
                if let Some(d) = status.get("net_delta_sol").and_then(Value::as_f64) {
                    tracing::debug!(net_delta_sol = d, "exposure computed");
                }
                state.lock().await.status = status;
                tokio::time::sleep(Duration::from_millis(interval)).await;
            }
        });
    }

    let app = Router::new()
        .route("/status", get(get_status))
        .route("/flash-state", axum::routing::post(post_flash_state))
        .layer(CorsLayer::permissive())
        .with_state(state);

    let addr = format!("0.0.0.0:{port}");
    tracing::info!(%addr, %mm, "hedger listening");
    let listener = tokio::net::TcpListener::bind(&addr).await?;
    axum::serve(listener, app).await?;
    Ok(())
}
