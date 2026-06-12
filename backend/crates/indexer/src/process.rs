//! Pure indexing logic: track the last committed `OrderBook` per market and
//! derive fills across consecutive snapshots (the program emits no Fill events).

use std::collections::HashMap;

use cleave_backend_core::book::{derive_fills, DerivedFill};
use cleave_backend_core::sdk::accounts::OrderBook;

/// Result of folding one fresh snapshot into the tracker.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BookUpdate {
    pub fills: Vec<DerivedFill>,
    pub oi_long: u64,
    pub oi_short: u64,
}

/// Holds the last seen `OrderBook` snapshot per market (keyed by base58).
#[derive(Default)]
pub struct BookTracker {
    last: HashMap<String, OrderBook>,
}

impl BookTracker {
    pub fn new() -> Self {
        Self::default()
    }

    /// Fold a fresh snapshot for `market`: derive fills against the stored
    /// previous book (none on first snapshot), then replace it with `next`.
    pub fn on_book(&mut self, market: &str, next: &OrderBook) -> BookUpdate {
        let fills = match self.last.get(market) {
            Some(prev) => derive_fills(prev, next),
            None => Vec::new(),
        };
        let update = BookUpdate {
            fills,
            oi_long: next.open_interest_long,
            oi_short: next.open_interest_short,
        };
        self.last.insert(market.to_string(), next.clone());
        update
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use cleave_backend_core::sdk::types::Order;
    use solana_address::{address, Address};

    fn ord(id: u64, price: u64, qty: u64, owner: Address) -> Order {
        Order { order_id: id, client_order_id: id, owner, price, qty, sequence: id }
    }

    fn book(bids: Vec<Order>, asks: Vec<Order>, oi_l: u64, oi_s: u64) -> OrderBook {
        OrderBook {
            discriminator: [0; 8],
            market: Address::new_from_array([0; 32]),
            expiry_ts: 0,
            fee_bps: 0,
            next_order_id: 0,
            next_sequence: 0,
            fills_since_last_commit: 0,
            last_commit_slot: 0,
            last_commit_ts: 0,
            turnover_since_last_commit: 0,
            max_fills_before_commit: 0,
            commit_interval_secs: 0,
            max_turnover_before_commit: 0,
            open_interest_long: oi_l,
            open_interest_short: oi_s,
            protocol_fees: 0,
            bump: 0,
            bids,
            asks,
        }
    }

    fn a() -> Address {
        address!("So11111111111111111111111111111111111111112")
    }

    #[test]
    fn first_snapshot_has_no_fills_but_reports_oi() {
        let mut t = BookTracker::new();
        let b = book(vec![], vec![ord(1, 100, 5, a())], 7, 3);
        let u = t.on_book("MKT", &b);
        assert!(u.fills.is_empty());
        assert_eq!(u.oi_long, 7);
        assert_eq!(u.oi_short, 3);
    }

    #[test]
    fn shrinking_ask_yields_a_fill() {
        let mut t = BookTracker::new();
        let prev = book(vec![], vec![ord(10, 101, 5, a())], 0, 0);
        let next = book(vec![], vec![ord(10, 101, 2, a())], 3, 3);
        assert!(t.on_book("MKT", &prev).fills.is_empty());
        let u = t.on_book("MKT", &next);
        assert_eq!(u.fills.len(), 1);
        assert_eq!(u.fills[0].price, 101);
        assert_eq!(u.fills[0].qty, 3);
        assert_eq!(u.fills[0].taker_side, 0);
        assert_eq!(u.oi_long, 3);
    }

    #[test]
    fn pure_cancel_is_not_a_fill() {
        let mut t = BookTracker::new();
        let prev = book(vec![], vec![ord(10, 101, 5, a())], 0, 0);
        let next = book(vec![], vec![], 0, 0); // order vanished, OI unchanged
        t.on_book("MKT", &prev);
        let u = t.on_book("MKT", &next);
        assert!(u.fills.is_empty());
    }

    #[test]
    fn markets_tracked_independently() {
        let mut t = BookTracker::new();
        // First snapshot of each market establishes baselines (no fills).
        t.on_book("A", &book(vec![], vec![ord(1, 100, 5, a())], 0, 0));
        t.on_book("B", &book(vec![], vec![ord(2, 200, 5, a())], 0, 0));

        // Market A trades; market B sees a pure cancel.
        let ua = t.on_book("A", &book(vec![], vec![ord(1, 100, 1, a())], 4, 4));
        let ub = t.on_book("B", &book(vec![], vec![], 0, 0));

        assert_eq!(ua.fills.len(), 1);
        assert_eq!(ua.fills[0].qty, 4);
        assert!(ub.fills.is_empty());
    }
}
