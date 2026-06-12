//! Pure, network-free hub logic for the gateway: book state + deltas,
//! subscription registry, and a panic-free decoder for inbound client frames.

use std::collections::HashMap;

use cleave_backend_core::book::{aggregate, diff_levels, AggBook};
use cleave_backend_core::sdk::accounts::OrderBook;
use cleave_backend_core::wire::{
    self, read_header, LevelChange, MsgType, OrderbookSnapshot, SubscribeMsg, WireError,
};

// ---- MarketBook ----

/// Holds the last `AggBook` per `market_idx` and computes level deltas between
/// successive polls.
#[derive(Debug, Default)]
pub struct MarketBook {
    last: HashMap<u16, AggBook>,
}

impl MarketBook {
    pub fn new() -> Self {
        Self::default()
    }

    /// Aggregate `book`, store it for `idx`, and return a snapshot plus deltas
    /// vs. the previous state (empty change list on first update).
    pub fn update(
        &mut self,
        idx: u16,
        book: &OrderBook,
        depth: usize,
    ) -> (OrderbookSnapshot, Vec<LevelChange>) {
        let agg = aggregate(book, depth);

        let changes = match self.last.get(&idx) {
            Some(prev) => {
                let mut c = diff_levels(&prev.bids, &agg.bids, 0);
                c.extend(diff_levels(&prev.asks, &agg.asks, 1));
                c
            }
            None => Vec::new(),
        };

        let snapshot = OrderbookSnapshot {
            market_idx: idx,
            seq: agg.seq,
            ts: now_ts(),
            bids: agg.bids.clone(),
            asks: agg.asks.clone(),
        };

        self.last.insert(idx, agg);
        (snapshot, changes)
    }

    /// Build a snapshot frame from the current stored state for `idx`, if any.
    pub fn snapshot(&self, idx: u16) -> Option<OrderbookSnapshot> {
        self.last.get(&idx).map(|agg| OrderbookSnapshot {
            market_idx: idx,
            seq: agg.seq,
            ts: now_ts(),
            bids: agg.bids.clone(),
            asks: agg.asks.clone(),
        })
    }
}

fn now_ts() -> i64 {
    use std::time::{SystemTime, UNIX_EPOCH};
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0)
}

// ---- SubRegistry ----

#[derive(Debug, Clone, Default)]
struct Sub {
    channels: Vec<u8>,
    markets: Vec<u16>,
}

/// Maps client id -> its subscription (set of channels, set of markets). An
/// empty markets set means "all markets" (wildcard).
#[derive(Debug, Default)]
pub struct SubRegistry {
    subs: HashMap<u64, Sub>,
}

impl SubRegistry {
    pub fn new() -> Self {
        Self::default()
    }

    /// Register/replace the subscription for `id`.
    pub fn subscribe(&mut self, id: u64, channels: Vec<u8>, markets: Vec<u16>) {
        self.subs.insert(id, Sub { channels, markets });
    }

    /// Drop the subscription for `id` (alias of `remove`).
    #[allow(dead_code)] // part of the public SubRegistry API
    pub fn unsubscribe(&mut self, id: u64) {
        self.remove(id);
    }

    /// Remove a client entirely (on disconnect).
    pub fn remove(&mut self, id: u64) {
        self.subs.remove(&id);
    }

    /// Client ids that should receive a frame on `channel` for market `idx`.
    /// An empty markets set matches every market.
    pub fn recipients(&self, channel: u8, idx: u16) -> Vec<u64> {
        self.subs
            .iter()
            .filter(|(_, s)| {
                s.channels.contains(&channel)
                    && (s.markets.is_empty() || s.markets.contains(&idx))
            })
            .map(|(id, _)| *id)
            .collect()
    }

    #[allow(dead_code)] // part of the public SubRegistry API
    pub fn len(&self) -> usize {
        self.subs.len()
    }

    #[allow(dead_code)] // used in tests; companion to len()
    pub fn is_empty(&self) -> bool {
        self.subs.is_empty()
    }
}

// ---- Inbound client frame parsing ----

/// A decoded inbound frame from a WS client.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ClientFrame {
    Subscribe(SubscribeMsg),
    Ping(u64),
    Error(u16, String),
}

/// Parse a raw client frame. Malformed/garbage buffers yield `ClientFrame::Error`,
/// never a panic, so a hostile client cannot crash the gateway.
pub fn handle_client_frame(buf: &[u8]) -> ClientFrame {
    let header = match read_header(buf) {
        Ok(h) => h,
        Err(e) => return wire_error(e),
    };

    match MsgType::from_u8(header.msg_type) {
        Some(MsgType::Subscribe) => match wire::decode_subscribe(buf) {
            Ok(s) => ClientFrame::Subscribe(s),
            Err(e) => wire_error(e),
        },
        Some(MsgType::Unsubscribe) => {
            // Treat an unsubscribe as an empty subscription (drops everything).
            ClientFrame::Subscribe(SubscribeMsg {
                channels: Vec::new(),
                markets: Vec::new(),
            })
        }
        Some(MsgType::Ping) => match wire::decode_ping_pong(buf) {
            Ok(nonce) => ClientFrame::Ping(nonce),
            Err(e) => wire_error(e),
        },
        _ => ClientFrame::Error(1, "unsupported message type".into()),
    }
}

fn wire_error(e: WireError) -> ClientFrame {
    ClientFrame::Error(2, e.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
    use cleave_backend_core::wire::{decode_snapshot, encode_subscribe, Level};
    use cleave_sdk::accounts::OrderBook;
    use cleave_sdk::types::Order;
    use solana_address::{address, Address};

    fn ord(id: u64, price: u64, qty: u64) -> Order {
        Order {
            order_id: id,
            client_order_id: id,
            owner: address!("So11111111111111111111111111111111111111112"),
            price,
            qty,
            sequence: id,
        }
    }

    fn book(bids: Vec<Order>, asks: Vec<Order>, seq: u64) -> OrderBook {
        OrderBook {
            discriminator: [0; 8],
            market: Address::new_from_array([0; 32]),
            expiry_ts: 0,
            fee_bps: 0,
            next_order_id: 0,
            next_sequence: seq,
            fills_since_last_commit: 0,
            last_commit_slot: 0,
            last_commit_ts: 0,
            turnover_since_last_commit: 0,
            max_fills_before_commit: 0,
            commit_interval_secs: 0,
            max_turnover_before_commit: 0,
            open_interest_long: 0,
            open_interest_short: 0,
            protocol_fees: 0,
            bump: 0,
            bids,
            asks,
        }
    }

    #[test]
    fn first_update_has_no_changes_but_full_snapshot() {
        let mut mb = MarketBook::new();
        let b = book(vec![ord(1, 100, 5)], vec![ord(2, 101, 3)], 7);
        let (snap, changes) = mb.update(0, &b, 20);
        assert!(changes.is_empty(), "first update emits no deltas");
        assert_eq!(snap.seq, 7);
        assert_eq!(snap.bids, vec![Level { price: 100, qty: 5 }]);
        assert_eq!(snap.asks, vec![Level { price: 101, qty: 3 }]);

        // Snapshot round-trips through the wire codec.
        let buf = wire::encode_snapshot(&snap);
        let decoded = decode_snapshot(&buf).unwrap();
        assert_eq!(decoded, snap);
    }

    #[test]
    fn second_update_emits_bid_and_ask_deltas() {
        let mut mb = MarketBook::new();
        let first = book(
            vec![ord(1, 100, 5), ord(2, 99, 2)],
            vec![ord(3, 101, 4)],
            1,
        );
        mb.update(3, &first, 20);

        // bid@100 shrinks to 3, bid@99 removed, ask@101 grows to 6, new ask@102.
        let second = book(
            vec![ord(1, 100, 3)],
            vec![ord(3, 101, 6), ord(4, 102, 1)],
            2,
        );
        let (_, changes) = mb.update(3, &second, 20);

        assert!(changes.contains(&LevelChange { side: 0, price: 100, qty: 3 }));
        assert!(changes.contains(&LevelChange { side: 0, price: 99, qty: 0 }));
        assert!(changes.contains(&LevelChange { side: 1, price: 101, qty: 6 }));
        assert!(changes.contains(&LevelChange { side: 1, price: 102, qty: 1 }));
    }

    #[test]
    fn snapshot_returns_stored_state() {
        let mut mb = MarketBook::new();
        assert!(mb.snapshot(5).is_none());
        mb.update(5, &book(vec![ord(1, 100, 5)], vec![], 9), 20);
        let s = mb.snapshot(5).unwrap();
        assert_eq!(s.market_idx, 5);
        assert_eq!(s.seq, 9);
        assert_eq!(s.bids, vec![Level { price: 100, qty: 5 }]);
    }

    #[test]
    fn registry_routes_by_channel_and_market() {
        let mut r = SubRegistry::new();
        r.subscribe(1, vec![1, 3], vec![0, 5]); // book+ticker on markets 0,5
        r.subscribe(2, vec![1], vec![]); // book on ALL markets (wildcard)
        r.subscribe(3, vec![4], vec![0]); // oi on market 0

        // Orderbook (chan 1), market 0: clients 1 and 2.
        let mut got = r.recipients(1, 0);
        got.sort();
        assert_eq!(got, vec![1, 2]);

        // Orderbook (chan 1), market 9: only wildcard client 2.
        assert_eq!(r.recipients(1, 9), vec![2]);

        // Ticker (chan 3), market 5: only client 1.
        assert_eq!(r.recipients(3, 5), vec![1]);

        // Ticker (chan 3), market 0: client 1 subscribed market 0 too.
        assert_eq!(r.recipients(3, 0), vec![1]);

        // OI (chan 4), market 0: only client 3.
        assert_eq!(r.recipients(4, 0), vec![3]);

        // No-one on channel 2.
        assert!(r.recipients(2, 0).is_empty());
    }

    #[test]
    fn registry_remove_drops_client() {
        let mut r = SubRegistry::new();
        r.subscribe(1, vec![1], vec![]);
        assert_eq!(r.recipients(1, 0), vec![1]);
        r.remove(1);
        assert!(r.recipients(1, 0).is_empty());
        assert!(r.is_empty());
    }

    #[test]
    fn handle_valid_subscribe_round_trips() {
        let msg = SubscribeMsg {
            channels: vec![1, 3],
            markets: vec![0, 5, 65535],
        };
        let buf = encode_subscribe(&msg);
        match handle_client_frame(&buf) {
            ClientFrame::Subscribe(s) => assert_eq!(s, msg),
            other => panic!("expected Subscribe, got {other:?}"),
        }
    }

    #[test]
    fn handle_valid_ping() {
        let buf = wire::encode_ping(0xdead_beef);
        assert_eq!(handle_client_frame(&buf), ClientFrame::Ping(0xdead_beef));
    }

    #[test]
    fn handle_truncated_and_garbage_never_panics() {
        // Empty buffer -> Error (truncated header).
        assert!(matches!(handle_client_frame(&[]), ClientFrame::Error(..)));

        // Truncated subscribe: valid header, claims channels but no body.
        let mut sub = encode_subscribe(&SubscribeMsg {
            channels: vec![1, 2, 3],
            markets: vec![1, 2, 3],
        });
        sub.truncate(5);
        assert!(matches!(handle_client_frame(&sub), ClientFrame::Error(..)));

        // Random garbage of various lengths must never panic.
        for len in 0..40usize {
            let buf: Vec<u8> = (0..len).map(|i| (i as u8).wrapping_mul(37)).collect();
            let _ = handle_client_frame(&buf);
        }

        // Unknown message type -> Error, not panic.
        let unknown = [0xAAu8, 0x00, 0x00, 0x00];
        assert!(matches!(
            handle_client_frame(&unknown),
            ClientFrame::Error(..)
        ));
    }
}
