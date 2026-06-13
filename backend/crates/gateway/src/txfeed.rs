//! Realtime transaction feed: `logsSubscribe(mentions=[market])` on both layers,
//! fanned out to `/admin/txs/stream` SSE clients with an in-memory ring for replay.

use std::collections::{HashSet, VecDeque};
use std::sync::Arc;
use std::time::Duration;

use cleave_backend_core::{config, markets::MarketEntry};
use serde_json::{json, Value};
use solana_address::Address;
use tokio::sync::{broadcast, Mutex, RwLock};

const RING_CAP: usize = 512;
/// Keep streaming this long past expiry (settlement + undelegation traffic).
const POST_EXPIRY_SECS: i64 = 900;

fn now_ts() -> i64 {
    use std::time::{SystemTime, UNIX_EPOCH};
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0)
}

pub struct TxFeed {
    ring: Mutex<VecDeque<Value>>,
    pub sender: broadcast::Sender<Value>,
}

impl TxFeed {
    pub fn new() -> Arc<Self> {
        let (sender, _) = broadcast::channel(1024);
        Arc::new(TxFeed { ring: Mutex::new(VecDeque::with_capacity(RING_CAP)), sender })
    }

    async fn publish(&self, event: Value) {
        {
            let mut ring = self.ring.lock().await;
            if ring.len() == RING_CAP {
                ring.pop_front();
            }
            ring.push_back(event.clone());
        }
        let _ = self.sender.send(event); // no receivers is fine
    }

    /// Ring contents, oldest first, optionally filtered to one market.
    pub async fn snapshot(&self, market: Option<&str>) -> Vec<Value> {
        let ring = self.ring.lock().await;
        ring.iter()
            .filter(|v| match market {
                Some(m) => v.get("market").and_then(Value::as_str) == Some(m),
                None => true,
            })
            .cloned()
            .collect()
    }
}

/// Manager: watch the market set and keep one logs subscription per
/// (live market, layer). Each subscription task retires after expiry.
pub async fn run(feed: Arc<TxFeed>, entries: Arc<RwLock<Vec<MarketEntry>>>) {
    let eps = config::endpoints();
    let mut seen: HashSet<Address> = HashSet::new();
    loop {
        let list = entries.read().await.clone();
        let now = now_ts();
        for m in &list {
            if m.data.expiry_ts + POST_EXPIRY_SECS <= now || seen.contains(&m.market) {
                continue;
            }
            seen.insert(m.market);
            tracing::info!(market = %m.market, "tx feed: subscribing on both layers");
            tokio::spawn(subscribe_logs(
                feed.clone(),
                m.market,
                eps.er_ws.clone(),
                "ER",
                m.data.expiry_ts,
            ));
            tokio::spawn(subscribe_logs(
                feed.clone(),
                m.market,
                eps.base_ws.clone(),
                "base",
                m.data.expiry_ts,
            ));
        }
        tokio::time::sleep(Duration::from_secs(15)).await;
    }
}

async fn subscribe_logs(
    feed: Arc<TxFeed>,
    market: Address,
    ws_url: String,
    layer: &'static str,
    expiry_ts: i64,
) {
    use futures_util::StreamExt;
    use solana_commitment_config::CommitmentConfig;
    use solana_rpc_client_api::config::{RpcTransactionLogsConfig, RpcTransactionLogsFilter};

    let retire_ts = expiry_ts + POST_EXPIRY_SECS;
    while now_ts() < retire_ts {
        let client =
            match solana_pubsub_client::nonblocking::pubsub_client::PubsubClient::new(&ws_url)
                .await
            {
                Ok(c) => c,
                Err(e) => {
                    tracing::info!(layer, err = %e, "tx feed ws connect failed; retrying");
                    tokio::time::sleep(Duration::from_secs(10)).await;
                    continue;
                }
            };
        let (mut stream, _unsub) = match client
            .logs_subscribe(
                RpcTransactionLogsFilter::Mentions(vec![market.to_string()]),
                RpcTransactionLogsConfig {
                    commitment: Some(if layer == "ER" {
                        CommitmentConfig::processed()
                    } else {
                        CommitmentConfig::confirmed()
                    }),
                },
            )
            .await
        {
            Ok(s) => s,
            Err(e) => {
                tracing::info!(layer, err = %e, "logs_subscribe failed; retrying");
                tokio::time::sleep(Duration::from_secs(10)).await;
                continue;
            }
        };
        tracing::info!(layer, %market, "tx feed connected");

        while let Some(resp) = stream.next().await {
            feed.publish(json!({
                "signature": resp.value.signature,
                "slot": resp.context.slot,
                "failed": resp.value.err.is_some(),
                "layer": layer,
                "market": market.to_string(),
                "ts": now_ts(),
            }))
            .await;
            if now_ts() >= retire_ts {
                break;
            }
        }
        tracing::info!(layer, %market, "tx feed stream closed; reconnecting");
        tokio::time::sleep(Duration::from_secs(2)).await;
    }
    tracing::info!(layer, %market, "tx feed retired (market closed)");
}
