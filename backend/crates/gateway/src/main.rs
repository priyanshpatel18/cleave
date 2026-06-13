//! CLEAVE gateway: fans out the live order book, ticker, and OI as binary wire
//! frames over WebSocket, and serves REST history from Postgres.

mod hub;
mod rest;
mod synth;
mod txfeed;

use std::collections::HashMap;
use std::net::SocketAddr;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;
use std::time::Duration;

use anyhow::Result;
use axum::{
    extract::ws::{Message, WebSocket, WebSocketUpgrade},
    extract::State,
    response::IntoResponse,
    routing::get,
    Json, Router,
};
use cleave_backend_core::{
    book::aggregate,
    config::{self, gateway_config},
    db,
    markets::{self, MarketEntry},
    rpc::{dual, DualRpc, Rpc},
    sdk::{
        accounts::{MarkState, OrderBook},
        types::OptionKind,
    },
    wire::{self, Channel, Oi, OrderbookSnapshot, Ticker},
};
use futures_util::{SinkExt, StreamExt};
use serde_json::json;
use solana_address::Address;
use tokio::sync::{mpsc, Mutex, RwLock};
use tower_http::cors::CorsLayer;

use hub::{handle_client_frame, ClientFrame, MarketBook, SubRegistry};

/// Shared, lock-protected gateway state.
struct Shared {
    books: Mutex<MarketBook>,
    registry: Mutex<SubRegistry>,
    /// client id -> outbound binary frame sender.
    senders: Mutex<HashMap<u64, mpsc::UnboundedSender<Vec<u8>>>>,
}

impl Shared {
    fn new() -> Self {
        Shared {
            books: Mutex::new(MarketBook::new()),
            registry: Mutex::new(SubRegistry::new()),
            senders: Mutex::new(HashMap::new()),
        }
    }

    /// Send a frame to all recipients of `(channel, idx)`.
    async fn fanout(&self, channel: u8, idx: u16, frame: Vec<u8>) {
        let ids = self.registry.lock().await.recipients(channel, idx);
        if ids.is_empty() {
            return;
        }
        let senders = self.senders.lock().await;
        for id in ids {
            if let Some(tx) = senders.get(&id) {
                let _ = tx.send(frame.clone());
            }
        }
    }
}

struct AppState {
    shared: Arc<Shared>,
    pool: db::PgPool,
    /// Markets this gateway streams; append-only so wire indices stay stable
    /// while the lister adds new series at runtime.
    entries: Arc<RwLock<Vec<MarketEntry>>>,
    /// Non-zero in CLEAVE_GATEWAY_SYNTH load-test mode (entries stays empty).
    synth_count: usize,
    next_client_id: AtomicU64,
    /// Realtime per-market transaction events (logsSubscribe on both layers).
    txfeed: Arc<txfeed::TxFeed>,
}

impl AppState {
    async fn market_count(&self) -> usize {
        if self.synth_count > 0 {
            self.synth_count
        } else {
            self.entries.read().await.len()
        }
    }
}

type SharedState = Arc<AppState>;

async fn decode_account<T: borsh::BorshDeserialize>(rpc: &Rpc, key: &Address) -> Option<T> {
    let acc = rpc.account(key).await.ok()??;
    T::deserialize(&mut acc.data.as_slice()).ok()
}

fn now_ts() -> i64 {
    use std::time::{SystemTime, UNIX_EPOCH};
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0)
}

/// Re-run discovery and APPEND unknown markets with the next free idx;
/// existing subscriptions keep their indices for the life of the process.
async fn discover_loop(entries: Arc<RwLock<Vec<MarketEntry>>>, every_ms: u64) {
    let rpc = dual();
    loop {
        tokio::time::sleep(Duration::from_millis(every_ms)).await;
        match markets::discover(&rpc.base).await {
            Ok(found) => {
                let mut list = entries.write().await;
                let known: std::collections::HashSet<Address> =
                    list.iter().map(|m| m.market).collect();
                for mut m in found {
                    if !known.contains(&m.market) {
                        m.idx = list.len() as u16;
                        tracing::info!(market = %m.market, idx = m.idx, "streaming new market");
                        list.push(m);
                    }
                }
            }
            Err(e) => tracing::warn!(err = %e, "re-discovery failed"),
        }
    }
}

/// Fold one `OrderBook` state into the shared aggregate and fan out
/// delta + OI frames. Idempotent: replaying an unchanged book emits nothing.
async fn publish_book(
    shared: &Shared,
    idx: u16,
    book: &OrderBook,
    depth: usize,
    last_oi: &mut HashMap<u16, (u64, u64)>,
) {
    let changes = {
        let mut books = shared.books.lock().await;
        let (_snapshot, changes) = books.update(idx, book, depth);
        changes
    };

    if !changes.is_empty() {
        let agg = aggregate(book, depth);
        let delta = wire::OrderbookDelta {
            market_idx: idx,
            seq: agg.seq,
            ts: now_ts(),
            changes,
        };
        shared
            .fanout(Channel::Orderbook as u8, idx, wire::encode_delta(&delta))
            .await;
    }

    let oi_pair = (book.open_interest_long, book.open_interest_short);
    if last_oi.get(&idx) != Some(&oi_pair) {
        last_oi.insert(idx, oi_pair);
        let oi = Oi {
            market_idx: idx,
            ts: now_ts(),
            open_interest_long: oi_pair.0,
            open_interest_short: oi_pair.1,
        };
        shared.fanout(Channel::Oi as u8, idx, wire::encode_oi(&oi)).await;
    }
}

async fn publish_mark(shared: &Shared, idx: u16, mark: &MarkState) {
    let ticker = Ticker {
        market_idx: idx,
        spot: mark.spot,
        mark_price: mark.mark_price,
        iv_bps: mark.iv_bps,
        delta: mark.delta,
        gamma: mark.gamma,
        vega: mark.vega,
        theta: mark.theta,
        slot: mark.last_update_slot,
    };
    shared
        .fanout(Channel::Ticker as u8, idx, wire::encode_ticker(&ticker))
        .await;
}

/// Realtime feed via `programSubscribe` on the ER websocket; the slow
/// reconciliation poll heals anything missed while disconnected.
async fn ws_feed_loop(shared: Arc<Shared>, entries: Arc<RwLock<Vec<MarketEntry>>>, depth: usize) {
    use solana_account::Account;
    use solana_commitment_config::CommitmentConfig;
    use solana_rpc_client_api::config::{RpcAccountInfoConfig, RpcProgramAccountsConfig};

    let ws_url = config::endpoints().er_ws;
    let program = config::program_id();
    let mut last_oi: HashMap<u16, (u64, u64)> = HashMap::new();
    // pubkey -> (idx, is_mark); rebuilt when the market set grows.
    let mut route: HashMap<Address, (u16, bool)> = HashMap::new();
    let mut routed_markets = 0usize;
    let mut last_route_rebuild = std::time::Instant::now();

    loop {
        let client = match solana_pubsub_client::nonblocking::pubsub_client::PubsubClient::new(
            &ws_url,
        )
        .await
        {
            Ok(c) => c,
            Err(e) => {
                tracing::warn!(err = %e, "ER ws connect failed; retrying");
                tokio::time::sleep(Duration::from_secs(3)).await;
                continue;
            }
        };
        let cfg = RpcProgramAccountsConfig {
            account_config: RpcAccountInfoConfig {
                encoding: Some(solana_account_decoder_client_types::UiAccountEncoding::Base64),
                commitment: Some(CommitmentConfig::processed()),
                ..Default::default()
            },
            ..Default::default()
        };
        let (mut stream, _unsub) = match client.program_subscribe(&program, Some(cfg)).await {
            Ok(s) => s,
            Err(e) => {
                tracing::warn!(err = %e, "program_subscribe failed; retrying");
                tokio::time::sleep(Duration::from_secs(3)).await;
                continue;
            }
        };
        tracing::info!(url = %ws_url, "ER realtime account stream connected");

        while let Some(update) = stream.next().await {
            let keyed = update.value;
            let Ok(key) = keyed.pubkey.parse::<Address>() else {
                continue;
            };
            {
                // Route LIVE series only: expired marks carry stale spots
                // that would flap the venue-wide price.
                let list = entries.read().await;
                let stale = last_route_rebuild.elapsed().as_secs() >= 30;
                if list.len() != routed_markets || stale {
                    let now = now_ts();
                    route = list
                        .iter()
                        .filter(|m| m.data.expiry_ts > now)
                        .flat_map(|m| {
                            [(m.pdas.book, (m.idx, false)), (m.pdas.mark, (m.idx, true))]
                        })
                        .collect();
                    routed_markets = list.len();
                    last_route_rebuild = std::time::Instant::now();
                }
            }
            let Some(&(idx, is_mark)) = route.get(&key) else {
                continue; // positions / schedulers etc. are not streamed
            };
            let Some(account) = keyed.account.decode::<Account>() else {
                continue;
            };
            if is_mark {
                if let Ok(mark) = MarkState::from_bytes(&account.data) {
                    publish_mark(&shared, idx, &mark).await;
                }
            } else if let Ok(book) = OrderBook::from_bytes(&account.data) {
                publish_book(&shared, idx, &book, depth, &mut last_oi).await;
            }
        }
        tracing::warn!("ER account stream closed; reconnecting");
        tokio::time::sleep(Duration::from_secs(1)).await;
    }
}

/// Poll the ER for each market and broadcast delta + ticker + OI frames.
async fn poll_loop(
    shared: Arc<Shared>,
    rpc: DualRpc,
    entries: Arc<RwLock<Vec<MarketEntry>>>,
    depth: usize,
    poll_ms: u64,
) {
    let mut last_oi: HashMap<u16, (u64, u64)> = HashMap::new();

    loop {
        let snapshot: Vec<MarketEntry> = entries.read().await.clone();
        for m in &snapshot {
            // Expired books are frozen and expired marks carry stale spots;
            // only live series are streamed.
            if m.data.expiry_ts <= now_ts() {
                continue;
            }
            let idx = m.idx;

            if let Some(book) = decode_account::<OrderBook>(&rpc.er, &m.pdas.book).await {
                publish_book(&shared, idx, &book, depth, &mut last_oi).await;
            }
            if let Some(mark) = decode_account::<MarkState>(&rpc.er, &m.pdas.mark).await {
                publish_mark(&shared, idx, &mark)
                    .await;
            }
        }

        tokio::time::sleep(Duration::from_millis(poll_ms)).await;
    }
}

/// Synthetic feed (load testing): churn N markets through the real fan-out path.
async fn synth_loop(shared: Arc<Shared>, n: u16, depth: usize, levels: u16, churn_ms: u64) {
    let mut markets: Vec<synth::SynthMarket> = (0..n)
        .map(|i| synth::SynthMarket::new(i, levels, 10_000))
        .collect();
    let mut last_oi: HashMap<u16, (u64, u64)> = HashMap::new();
    loop {
        for sm in markets.iter_mut() {
            let idx = sm.idx;
            let book = sm.step();
            let changes = {
                let mut books = shared.books.lock().await;
                books.update(idx, &book, depth).1
            };
            if !changes.is_empty() {
                let agg = aggregate(&book, depth);
                let delta = wire::OrderbookDelta { market_idx: idx, seq: agg.seq, ts: now_ts(), changes };
                shared.fanout(Channel::Orderbook as u8, idx, wire::encode_delta(&delta)).await;
            }
            let oi_pair = (book.open_interest_long, book.open_interest_short);
            if last_oi.get(&idx) != Some(&oi_pair) {
                last_oi.insert(idx, oi_pair);
                let oi = Oi { market_idx: idx, ts: now_ts(), open_interest_long: oi_pair.0, open_interest_short: oi_pair.1 };
                shared.fanout(Channel::Oi as u8, idx, wire::encode_oi(&oi)).await;
            }
            let mk = sm.mark();
            let ticker = Ticker {
                market_idx: idx, spot: mk.spot, mark_price: mk.mark_price, iv_bps: mk.iv_bps,
                delta: mk.delta, gamma: mk.gamma, vega: mk.vega, theta: mk.theta, slot: mk.last_update_slot,
            };
            shared.fanout(Channel::Ticker as u8, idx, wire::encode_ticker(&ticker)).await;
        }
        tokio::time::sleep(Duration::from_millis(churn_ms)).await;
    }
}

// ---- HTTP / WS handlers ----

async fn health(State(st): State<SharedState>) -> impl IntoResponse {
    let clients = st.shared.senders.lock().await.len();
    Json(json!({
        "ok": true,
        "markets": st.market_count().await,
        "clients": clients,
    }))
}

/// Authoritative wire mapping (market -> WS idx). The app reads this, not the
/// indexer's DB snapshot, so the registry and WS frames can never disagree.
async fn rest_indices(State(st): State<SharedState>) -> impl IntoResponse {
    let entries = st.entries.read().await;
    let rows: Vec<serde_json::Value> = entries
        .iter()
        .map(|m| {
            json!({
                "market": m.market.to_string(),
                "market_idx": m.idx,
                "underlying": m.data.underlying.to_string(),
                "strike": m.data.strike.to_string(),
                "expiry_ts": m.data.expiry_ts,
                "kind": match m.data.kind { OptionKind::Call => 0, OptionKind::Put => 1 },
                "fee_bps": m.data.fee_bps,
                "created_ts": m.data.created_ts,
            })
        })
        .collect();
    Json(json!(rows))
}

async fn rest_markets(State(st): State<SharedState>) -> impl IntoResponse {
    Json(rest::get_markets(&st.pool).await)
}

#[derive(serde::Deserialize)]
struct HistoryQuery {
    market: String,
    #[serde(default)]
    since: i64,
}

#[derive(serde::Deserialize)]
struct MarketQuery {
    market: String,
}

#[derive(serde::Deserialize)]
struct FillsQuery {
    market: String,
    #[serde(default)]
    since: i64,
    /// Optional base58 wallet: restricts to that trader's maker fills.
    #[serde(default)]
    owner: Option<String>,
}

async fn rest_fills(
    State(st): State<SharedState>,
    axum::extract::Query(q): axum::extract::Query<FillsQuery>,
) -> impl IntoResponse {
    Json(rest::get_fills(&st.pool, &q.market, q.since, q.owner.as_deref()).await)
}

async fn rest_oi(
    State(st): State<SharedState>,
    axum::extract::Query(q): axum::extract::Query<HistoryQuery>,
) -> impl IntoResponse {
    Json(rest::get_oi(&st.pool, &q.market, q.since).await)
}

async fn rest_iv(
    State(st): State<SharedState>,
    axum::extract::Query(q): axum::extract::Query<HistoryQuery>,
) -> impl IntoResponse {
    Json(rest::get_iv_history(&st.pool, &q.market, q.since).await)
}

async fn rest_settlement(
    State(st): State<SharedState>,
    axum::extract::Query(q): axum::extract::Query<MarketQuery>,
) -> impl IntoResponse {
    Json(rest::get_settlement(&st.pool, &q.market).await)
}

#[derive(serde::Deserialize)]
struct OptMarketQuery {
    market: Option<String>,
}

#[derive(serde::Deserialize)]
struct TxStreamQuery {
    market: Option<String>,
}

/// SSE tx stream: replays the in-memory ring as `snapshot`, then forwards live
/// `tx` events. `?market=` filters to one market.
async fn rest_admin_txs_stream(
    State(st): State<SharedState>,
    axum::extract::Query(q): axum::extract::Query<TxStreamQuery>,
) -> impl IntoResponse {
    use axum::response::sse::{Event, KeepAlive, Sse};
    use std::convert::Infallible;

    let filter = q.market;
    let snapshot = st.txfeed.snapshot(filter.as_deref()).await;
    let rx = st.txfeed.sender.subscribe();

    let init = futures_util::stream::once(async move {
        Ok::<_, Infallible>(
            Event::default()
                .event("snapshot")
                .data(serde_json::Value::Array(snapshot).to_string()),
        )
    });
    let live = futures_util::stream::unfold((rx, filter), |(mut rx, filter)| async move {
        loop {
            match rx.recv().await {
                Ok(v) => {
                    let pass = match &filter {
                        Some(m) => v.get("market").and_then(serde_json::Value::as_str)
                            == Some(m.as_str()),
                        None => true,
                    };
                    if pass {
                        let ev = Event::default().event("tx").data(v.to_string());
                        return Some((Ok::<_, Infallible>(ev), (rx, filter)));
                    }
                }
                Err(tokio::sync::broadcast::error::RecvError::Lagged(_)) => continue,
                Err(tokio::sync::broadcast::error::RecvError::Closed) => return None,
            }
        }
    });
    Sse::new(init.chain(live)).keep_alive(KeepAlive::default())
}

/// SSE admin feed: pushes the /admin/health payload (+ newest candle bucket)
/// every second.
async fn rest_admin_stream(State(st): State<SharedState>) -> impl IntoResponse {
    use axum::response::sse::{Event, KeepAlive, Sse};
    use std::convert::Infallible;

    let stream = futures_util::stream::unfold(
        (st.pool.clone(), true),
        |(pool, first)| async move {
            if !first {
                tokio::time::sleep(Duration::from_millis(1_000)).await;
            }
            let payload = rest::get_admin_stream_payload(&pool).await;
            let ev = Event::default().data(payload.to_string());
            Some((Ok::<_, Infallible>(ev), (pool, false)))
        },
    );
    Sse::new(stream).keep_alive(KeepAlive::default())
}

#[derive(serde::Deserialize)]
struct CandlesQuery {
    /// Bucket size in seconds (60, 300, 900, 3600, 14400, 86400).
    period_secs: i64,
    #[serde(default)]
    since: i64,
}

async fn rest_candles(
    State(st): State<SharedState>,
    axum::extract::Query(q): axum::extract::Query<CandlesQuery>,
) -> impl IntoResponse {
    Json(rest::get_candles(&st.pool, q.period_secs, q.since).await)
}

async fn rest_risk(
    State(st): State<SharedState>,
    axum::extract::Query(q): axum::extract::Query<OptMarketQuery>,
) -> impl IntoResponse {
    match q.market {
        Some(m) if !m.is_empty() => Json(rest::get_risk(&st.pool, &m).await),
        _ => Json(rest::get_risk_all(&st.pool).await),
    }
}

/// `/admin/health`: no params -> latest venue_health per market (the monitor's
/// dashboard view); `?market=&since=` -> time series for one market.
async fn rest_admin_health(
    State(st): State<SharedState>,
    axum::extract::Query(q): axum::extract::Query<AdminHealthQuery>,
) -> impl IntoResponse {
    match q.market {
        Some(m) if !m.is_empty() => {
            Json(rest::get_venue_health_history(&st.pool, &m, q.since).await)
        }
        _ => Json(rest::get_venue_health_latest(&st.pool).await),
    }
}

#[derive(serde::Deserialize)]
struct AdminHealthQuery {
    market: Option<String>,
    #[serde(default)]
    since: i64,
}

async fn ws_upgrade(State(st): State<SharedState>, ws: WebSocketUpgrade) -> impl IntoResponse {
    // DoS hardening: legitimate client frames are < 1 KB, so cap inbound
    // message/frame size instead of tungstenite's 64 MB default.
    ws.max_message_size(4 * 1024)
        .max_frame_size(4 * 1024)
        .on_upgrade(move |socket| ws_client(socket, st))
}

/// Per-client WS loop: register an mpsc sender, forward outbound frames, and
/// decode inbound client frames into subscription/ping actions.
async fn ws_client(socket: WebSocket, st: SharedState) {
    let id = st.next_client_id.fetch_add(1, Ordering::Relaxed);
    let (tx, mut rx) = mpsc::unbounded_channel::<Vec<u8>>();
    st.shared.senders.lock().await.insert(id, tx);

    let (mut sink, mut stream) = socket.split();

    // Forward task: drain mpsc -> ws binary frames.
    let forward = tokio::spawn(async move {
        while let Some(bytes) = rx.recv().await {
            if sink.send(Message::Binary(bytes)).await.is_err() {
                break;
            }
        }
    });

    // Recv loop.
    while let Some(Ok(msg)) = stream.next().await {
        let buf: Vec<u8> = match msg {
            Message::Binary(b) => b,
            Message::Text(t) => t.into_bytes(),
            Message::Ping(_) | Message::Pong(_) => continue,
            Message::Close(_) => break,
        };

        match handle_client_frame(&buf) {
            ClientFrame::Subscribe(sub) => {
                let markets = sub.markets.clone();
                let wants_book = sub.channels.contains(&(Channel::Orderbook as u8));
                st.shared
                    .registry
                    .lock()
                    .await
                    .subscribe(id, sub.channels, sub.markets);

                // Send a current snapshot for each requested market (or all
                // known markets on a wildcard subscription).
                if wants_book {
                    let count = st.market_count().await as u16;
                    let snapshots: Vec<OrderbookSnapshot> = {
                        let books = st.shared.books.lock().await;
                        if markets.is_empty() {
                            (0..count).filter_map(|i| books.snapshot(i)).collect()
                        } else {
                            markets.iter().filter_map(|i| books.snapshot(*i)).collect()
                        }
                    };
                    let senders = st.shared.senders.lock().await;
                    if let Some(out) = senders.get(&id) {
                        for snap in snapshots {
                            let _ = out.send(wire::encode_snapshot(&snap));
                        }
                    }
                }
            }
            ClientFrame::Ping(nonce) => {
                let senders = st.shared.senders.lock().await;
                if let Some(out) = senders.get(&id) {
                    let _ = out.send(wire::encode_pong(nonce));
                }
            }
            ClientFrame::Error(code, msg) => {
                let senders = st.shared.senders.lock().await;
                if let Some(out) = senders.get(&id) {
                    let _ = out.send(wire::encode_error(code, &msg));
                }
            }
        }
    }

    // Disconnect cleanup.
    forward.abort();
    st.shared.registry.lock().await.remove(id);
    st.shared.senders.lock().await.remove(&id);
}

#[tokio::main]
async fn main() -> Result<()> {
    cleave_backend_core::init_tracing("gateway");
    let cfg = gateway_config();
    let pool = db::connect().await?;

    let rpc = dual();
    let entries: Arc<RwLock<Vec<MarketEntry>>> =
        Arc::new(RwLock::new(markets::discover(&rpc.base).await?));
    tracing::info!(markets = entries.read().await.len(), "gateway discovered markets");

    let shared = Arc::new(Shared::new());

    // CLEAVE_GATEWAY_SYNTH=N: load-test mode, synthetic feed of N churning markets.
    let synth_n = config::env_num("CLEAVE_GATEWAY_SYNTH", 0.0) as u16;
    if synth_n > 0 {
        let shared = shared.clone();
        let depth = cfg.depth;
        let churn_ms = config::env_num("CLEAVE_GATEWAY_SYNTH_MS", 50.0) as u64;
        let levels = config::env_num("CLEAVE_GATEWAY_SYNTH_LEVELS", 20.0) as u16;
        tracing::warn!(markets = synth_n, churn_ms, "SYNTHETIC load-test feed enabled");
        tokio::spawn(async move {
            synth_loop(shared, synth_n, depth, levels, churn_ms).await;
        });
    } else {
        // Realtime by default: stream account writes off the ER websocket.
        // CLEAVE_GATEWAY_FEED=poll falls back to pure polling.
        let feed = std::env::var("CLEAVE_GATEWAY_FEED").unwrap_or_else(|_| "ws".into());
        let realtime = feed != "poll";
        if realtime {
            let shared = shared.clone();
            let entries = entries.clone();
            let depth = cfg.depth;
            tokio::spawn(async move {
                ws_feed_loop(shared, entries, depth).await;
            });
        }
        // Poller: the only feed in poll mode; in ws mode a slow reconciliation
        // pass that seeds snapshots and heals missed frames.
        let poll_ms = config::env_num(
            "CLEAVE_GATEWAY_POLL_MS",
            if realtime { 5_000.0 } else { 300.0 },
        ) as u64;
        {
            let shared = shared.clone();
            let rpc = dual();
            let entries = entries.clone();
            let depth = cfg.depth;
            tokio::spawn(async move {
                poll_loop(shared, rpc, entries, depth, poll_ms).await;
            });
        }
        // Append newly listed series at runtime; indices never reshuffle.
        {
            let entries = entries.clone();
            let rediscover_ms = config::env_num("CLEAVE_DISCOVERY_INTERVAL_MS", 60_000.0) as u64;
            tokio::spawn(async move {
                discover_loop(entries, rediscover_ms).await;
            });
        }
    }

    // Realtime tx feed: logsSubscribe per live market on both layers.
    let feed = txfeed::TxFeed::new();
    tokio::spawn(txfeed::run(feed.clone(), entries.clone()));

    let state: SharedState = Arc::new(AppState {
        shared,
        pool,
        entries,
        synth_count: synth_n as usize,
        next_client_id: AtomicU64::new(1),
        txfeed: feed,
    });

    let app = Router::new()
        .route("/health", get(health))
        .route("/markets", get(rest_markets))
        .route("/fills", get(rest_fills))
        .route("/oi", get(rest_oi))
        .route("/iv", get(rest_iv))
        .route("/settlement", get(rest_settlement))
        .route("/candles", get(rest_candles))
        .route("/risk", get(rest_risk))
        .route("/admin/health", get(rest_admin_health))
        .route("/admin/stream", get(rest_admin_stream))
        .route("/admin/txs/stream", get(rest_admin_txs_stream))
        .route("/indices", get(rest_indices))
        .route("/ws", get(ws_upgrade))
        // Read-only public data; the browser app runs on another origin.
        .layer(CorsLayer::permissive())
        .with_state(state);

    let addr: SocketAddr = format!("{}:{}", cfg.host, cfg.port).parse()?;
    tracing::info!(%addr, "gateway listening");
    let listener = tokio::net::TcpListener::bind(addr).await?;
    axum::serve(listener, app).await?;
    Ok(())
}

