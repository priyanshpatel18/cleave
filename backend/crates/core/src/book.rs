//! Order-book helpers: depth/deltas for the gateway, fill derivation for the
//! indexer (the program emits no Fill events; fills are diffed from snapshots).

use std::collections::BTreeMap;

use cleave_sdk::accounts::OrderBook;
use cleave_sdk::types::Order;

use crate::wire::{Level, LevelChange, Side};

#[derive(Debug, Clone)]
pub struct AggBook {
    pub seq: u64,
    pub bids: Vec<Level>, // descending price
    pub asks: Vec<Level>, // ascending price
}

/// Aggregate raw orders into price levels, sorted for display, capped at `depth`.
pub fn aggregate(book: &OrderBook, depth: usize) -> AggBook {
    AggBook {
        seq: book.next_sequence,
        bids: aggregate_side(&book.bids, depth, true),
        asks: aggregate_side(&book.asks, depth, false),
    }
}

fn aggregate_side(orders: &[Order], depth: usize, descending: bool) -> Vec<Level> {
    let mut by_price: BTreeMap<u64, u64> = BTreeMap::new();
    for o in orders {
        if o.qty == 0 {
            continue;
        }
        *by_price.entry(o.price).or_insert(0) =
            by_price.get(&o.price).copied().unwrap_or(0).saturating_add(o.qty);
    }
    let mut levels: Vec<Level> = by_price
        .into_iter()
        .map(|(price, qty)| Level { price, qty })
        .collect();
    if descending {
        levels.reverse(); // BTreeMap is ascending; reverse for bids
    }
    levels.truncate(depth);
    levels
}

/// Diff two aggregated sides into level changes (qty 0 = remove).
pub fn diff_levels(prev: &[Level], next: &[Level], side: Side) -> Vec<LevelChange> {
    let prev_map: BTreeMap<u64, u64> = prev.iter().map(|l| (l.price, l.qty)).collect();
    let next_map: BTreeMap<u64, u64> = next.iter().map(|l| (l.price, l.qty)).collect();
    let mut changes = Vec::new();
    for (price, qty) in &next_map {
        if prev_map.get(price) != Some(qty) {
            changes.push(LevelChange { side, price: *price, qty: *qty });
        }
    }
    for price in prev_map.keys() {
        if !next_map.contains_key(price) {
            changes.push(LevelChange { side, price: *price, qty: 0 });
        }
    }
    changes
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DerivedFill {
    pub price: u64,
    pub qty: u64,
    pub maker: String, // base58 owner
    pub taker_side: Side,
}

/// Derive fills between two book snapshots. The OI delta bounds matched volume,
/// so cancels (OI unchanged) never masquerade as fills.
pub fn derive_fills(prev: &OrderBook, next: &OrderBook) -> Vec<DerivedFill> {
    let matched = next.open_interest_long.saturating_sub(prev.open_interest_long);
    if matched == 0 {
        return Vec::new();
    }
    let mut remaining = matched;
    let mut fills = Vec::new();

    let next_qty: BTreeMap<u64, u64> = next
        .bids
        .iter()
        .chain(next.asks.iter())
        .map(|o| (o.order_id, o.qty))
        .collect();
    let prev_bid_ids: std::collections::BTreeSet<u64> =
        prev.bids.iter().map(|o| o.order_id).collect();

    // Makers: pre-existing orders that shrank or vanished.
    let mut shrunk: Vec<(&Order, u64, Side)> = Vec::new();
    for o in prev.bids.iter().chain(prev.asks.iter()) {
        let after = next_qty.get(&o.order_id).copied().unwrap_or(0);
        let consumed = o.qty.saturating_sub(after);
        if consumed > 0 {
            let side: Side = if prev_bid_ids.contains(&o.order_id) { 0 } else { 1 };
            shrunk.push((o, consumed, side));
        }
    }
    // Best price first.
    shrunk.sort_by(|a, b| b.0.price.cmp(&a.0.price));
    for (order, consumed, side) in shrunk {
        if remaining == 0 {
            break;
        }
        let qty = consumed.min(remaining);
        if qty == 0 {
            continue;
        }
        fills.push(DerivedFill {
            price: order.price,
            qty,
            maker: bs58::encode(order.owner.as_ref()).into_string(),
            // maker bid => taker sold (side 1); maker ask => taker bought (0)
            taker_side: if side == 0 { 1 } else { 0 },
        });
        remaining -= qty;
    }
    fills
}

#[cfg(test)]
mod tests {
    use super::*;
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
    fn aggregation_merges_and_sorts() {
        let agg = aggregate(
            &book(
                vec![ord(1, 100, 5, a()), ord(2, 100, 3, a()), ord(3, 99, 1, a())],
                vec![ord(4, 101, 2, a()), ord(5, 102, 4, a())],
                0,
                0,
            ),
            20,
        );
        assert_eq!(agg.bids[0], Level { price: 100, qty: 8 });
        assert_eq!(agg.bids[1].price, 99);
        assert_eq!(agg.asks[0].price, 101);
    }

    #[test]
    fn depth_cap() {
        let bids: Vec<Order> = (0..50).map(|i| ord(i, 1000 - i, 1, a())).collect();
        let agg = aggregate(&book(bids, vec![], 0, 0), 10);
        assert_eq!(agg.bids.len(), 10);
        assert_eq!(agg.bids[0].price, 1000);
    }

    #[test]
    fn diff_emits_changes_and_removals() {
        let prev = vec![Level { price: 100, qty: 5 }, Level { price: 99, qty: 2 }];
        let next = vec![Level { price: 100, qty: 3 }, Level { price: 98, qty: 1 }];
        let changes = diff_levels(&prev, &next, 0);
        assert!(changes.contains(&LevelChange { side: 0, price: 100, qty: 3 }));
        assert!(changes.contains(&LevelChange { side: 0, price: 98, qty: 1 }));
        assert!(changes.contains(&LevelChange { side: 0, price: 99, qty: 0 }));
    }

    #[test]
    fn ask_consumed_yields_fill() {
        let prev = book(vec![], vec![ord(10, 101, 5, a())], 0, 0);
        let next = book(vec![], vec![ord(10, 101, 2, a())], 3, 3);
        let fills = derive_fills(&prev, &next);
        assert_eq!(fills.len(), 1);
        assert_eq!(fills[0].price, 101);
        assert_eq!(fills[0].qty, 3);
        assert_eq!(fills[0].taker_side, 0);
    }

    #[test]
    fn pure_cancel_is_not_a_fill() {
        let prev = book(vec![], vec![ord(10, 101, 5, a())], 0, 0);
        let next = book(vec![], vec![], 0, 0);
        assert!(derive_fills(&prev, &next).is_empty());
    }

    #[test]
    fn oi_backwards_yields_no_fills() {
        let prev = book(vec![], vec![ord(1, 100, 10, a())], 50, 50);
        let next = book(vec![], vec![ord(1, 100, 2, a())], 40, 40);
        assert!(derive_fills(&prev, &next).is_empty());
    }

    #[test]
    fn attributed_volume_bounded_by_oi_delta() {
        let prev = book(
            vec![],
            vec![ord(1, 100, 5, a()), ord(2, 101, 5, a())],
            0,
            0,
        );
        let next = book(vec![], vec![ord(2, 101, 3, a())], 4, 4); // shrink 7, OI says 4
        let total: u64 = derive_fills(&prev, &next).iter().map(|f| f.qty).sum();
        assert_eq!(total, 4);
    }
}
