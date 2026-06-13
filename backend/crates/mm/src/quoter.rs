//! Quoting logic - pure, unit-tested. Produces a ladder of bids and asks around
//! a mark price that a real market maker would post: it captures the spread on
//! two-way flow, and actively manages inventory so a one-sided run doesn't blow
//! the book up. Three inventory responses, all clamped and linear:
//!   * price skew  - lean the mid toward unwinding (long => quote lower).
//!   * spread widen - charge more per unit of inventory (risk / adverse
//!     selection): the more you're holding, the worse a price you offer to add.
//!   * size skew   - shrink the side that grows |inventory|, grow the side that
//!     reduces it, so the book bleeds back to flat instead of accumulating.
//! At flat inventory it is exactly the old symmetric fixed-size ladder.
//! All prices are micro-USDC; sizes are whole contracts.

/// 0 = bid, 1 = ask.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Quote {
    pub side: u8,
    pub price_micro: u64,
    pub qty_micro: u64,
}

#[derive(Debug, Clone, Copy)]
pub struct Quoter {
    pub spread_bps: u64,
    pub size_micro: u64,
    pub levels: u64,
    pub tick_bps: u64,
    pub inv_skew_bps: u64,
    /// Extra spread (bps) added per lot of |inventory| - risk pricing.
    pub risk_bps: u64,
    /// Cap on total spread after widening (0 => 4x the base spread).
    pub max_spread_bps: u64,
    /// Size shift (% of base size) per lot of inventory - asymmetric sizing.
    pub size_skew_pct: u64,
}

impl Quoter {
    /// Build up to `levels` bids and `levels` asks around `mark_micro`. Empty if
    /// `mark_micro == 0`. `inventory` is net contracts (long positive); it leans
    /// the mid, widens the spread, and skews per-side size toward going flat.
    pub fn quotes(&self, mark_micro: u64, inventory: i128) -> Vec<Quote> {
        if mark_micro == 0 || self.size_micro == 0 {
            return Vec::new();
        }
        let mark = mark_micro as i128;
        let size = self.size_micro as i128;
        let spread = self.spread_bps as i128;
        // Signed inventory in lots (one lot = base size).
        let inv_lots = inventory / size;

        // Price skew: long lowers the mid (lean to sell), short raises it.
        let skew_bps = (inv_lots * self.inv_skew_bps as i128).clamp(-spread, spread);

        // Spread widening: wider quotes the more inventory we carry, capped.
        let cap = if self.max_spread_bps == 0 { spread * 4 } else { self.max_spread_bps as i128 };
        let widen = (inv_lots.abs() * self.risk_bps as i128).min((cap - spread).max(0));
        let half_spread = (spread + widen) / 2;

        // Size skew: lean > 0 (long) => smaller bids, bigger asks (sell down).
        // Clamped to [-100, 100]% so a side can shrink to 0 but never go negative.
        let lean = (inv_lots * self.size_skew_pct as i128).clamp(-100, 100);
        let bid_qty = (size * (100 - lean) / 100).max(0) as u64;
        let ask_qty = (size * (100 + lean) / 100).max(0) as u64;

        let mut out = Vec::with_capacity(2 * self.levels as usize);
        for i in 0..self.levels as i128 {
            let step = half_spread + i * self.tick_bps as i128;
            // bid: mark down by (step + skew); ask: mark up by (step - skew).
            let bid = apply_bps(mark, -(step + skew_bps));
            let ask = apply_bps(mark, step - skew_bps);
            if bid_qty > 0 {
                out.push(Quote { side: 0, price_micro: bid, qty_micro: bid_qty });
            }
            if ask_qty > 0 {
                out.push(Quote { side: 1, price_micro: ask, qty_micro: ask_qty });
            }
        }
        out
    }
}

/// Apply a signed bps offset to a micro price, clamping the result to >= 1.
fn apply_bps(mark: i128, off_bps: i128) -> u64 {
    let adjusted = mark * (10_000 + off_bps) / 10_000;
    adjusted.max(1) as u64
}

/// Pack `(side, level, epoch)` into a client order id: `epoch<<8 | side<<4 | level`.
pub fn client_order_id(side: u8, level: u64, epoch: u64) -> u64 {
    (epoch << 8) | ((side as u64) << 4) | level
}

/// Inverse of [`client_order_id`] -> `(side, level, epoch)`.
pub fn decode_client_order_id(id: u64) -> (u8, u64, u64) {
    let level = id & 0xF;
    let side = ((id >> 4) & 0xF) as u8;
    let epoch = id >> 8;
    (side, level, epoch)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn quoter() -> Quoter {
        // Inventory-response features off so the base symmetric-ladder tests
        // exercise exactly the old behavior; dedicated tests below turn them on.
        Quoter {
            spread_bps: 40,
            size_micro: 1_000_000,
            levels: 3,
            tick_bps: 10,
            inv_skew_bps: 5,
            risk_bps: 0,
            max_spread_bps: 0,
            size_skew_pct: 0,
        }
    }

    #[test]
    fn empty_on_zero_mark() {
        assert!(quoter().quotes(0, 0).is_empty());
    }

    #[test]
    fn count_is_two_levels() {
        let q = quoter().quotes(1_000_000, 0);
        assert_eq!(q.len(), 2 * 3);
        assert_eq!(q.iter().filter(|x| x.side == 0).count(), 3);
        assert_eq!(q.iter().filter(|x| x.side == 1).count(), 3);
        assert!(q.iter().all(|x| x.qty_micro == 1_000_000));
    }

    #[test]
    fn symmetric_at_zero_inventory() {
        let mark = 1_000_000i128;
        let q = quoter().quotes(mark as u64, 0);
        let bids: Vec<u64> = q.iter().filter(|x| x.side == 0).map(|x| x.price_micro).collect();
        let asks: Vec<u64> = q.iter().filter(|x| x.side == 1).map(|x| x.price_micro).collect();
        // each bid mirrors its ask around the mark
        for (b, a) in bids.iter().zip(asks.iter()) {
            let below = mark - *b as i128;
            let above = *a as i128 - mark;
            assert_eq!(below, above, "asymmetric: bid {b} ask {a}");
        }
    }

    #[test]
    fn bids_below_mark_asks_above() {
        let mark = 1_000_000u64;
        let q = quoter().quotes(mark, 0);
        for x in &q {
            if x.side == 0 {
                assert!(x.price_micro < mark, "bid {} !< {}", x.price_micro, mark);
            } else {
                assert!(x.price_micro > mark, "ask {} !> {}", x.price_micro, mark);
            }
        }
    }

    #[test]
    fn long_lowers_mid_short_raises() {
        let mark = 1_000_000u64;
        let flat = quoter().quotes(mark, 0);
        let long = quoter().quotes(mark, 5_000_000); // 5 lots long
        let short = quoter().quotes(mark, -5_000_000); // 5 lots short

        let mid = |qs: &[Quote]| -> i128 {
            let best_bid = qs.iter().filter(|x| x.side == 0).map(|x| x.price_micro).max().unwrap() as i128;
            let best_ask = qs.iter().filter(|x| x.side == 1).map(|x| x.price_micro).min().unwrap() as i128;
            best_bid + best_ask
        };
        assert!(mid(&long) < mid(&flat), "long should lower mid");
        assert!(mid(&short) > mid(&flat), "short should raise mid");
    }

    #[test]
    fn risk_widens_spread_with_inventory() {
        let q = Quoter { risk_bps: 8, ..quoter() };
        let mark = 1_000_000u64;
        let spread = |inv: i128| -> i128 {
            let qs = q.quotes(mark, inv);
            let bb = qs.iter().filter(|x| x.side == 0).map(|x| x.price_micro).max().unwrap() as i128;
            let ba = qs.iter().filter(|x| x.side == 1).map(|x| x.price_micro).min().unwrap() as i128;
            ba - bb
        };
        // Net long widens the quoted top-of-book spread vs flat.
        assert!(spread(10_000_000) > spread(0), "risk pricing should widen spread when loaded");
    }

    #[test]
    fn spread_widening_is_capped() {
        let q = Quoter { risk_bps: 100, max_spread_bps: 80, ..quoter() };
        let mark = 1_000_000i128;
        // Huge inventory, but the half-spread offset must respect the 80bps cap.
        let qs = q.quotes(mark as u64, 1_000 * 1_000_000);
        let ba = qs.iter().filter(|x| x.side == 1).map(|x| x.price_micro).min().unwrap() as i128;
        // best ask = mark * (1 + half_spread/1e4); half_spread <= 40 (=80/2).
        let max_ask = mark * (10_000 + 40) / 10_000;
        assert!(ba <= max_ask, "ask {ba} exceeds capped half-spread max {max_ask}");
    }

    #[test]
    fn size_skew_shrinks_accumulating_side() {
        let q = Quoter { size_skew_pct: 20, ..quoter() };
        let mark = 1_000_000u64;
        // 3 lots long: bids (grow long) shrink, asks (sell down) grow.
        let qs = q.quotes(mark, 3_000_000);
        let bid_qty = qs.iter().find(|x| x.side == 0).map(|x| x.qty_micro).unwrap();
        let ask_qty = qs.iter().find(|x| x.side == 1).map(|x| x.qty_micro).unwrap();
        assert!(bid_qty < 1_000_000, "long should shrink bids");
        assert!(ask_qty > 1_000_000, "long should grow asks");
    }

    #[test]
    fn size_skew_can_drop_a_side_at_the_cap() {
        let q = Quoter { size_skew_pct: 40, ..quoter() };
        // 3 lots long * 40% = 120% -> clamped to 100% -> no bids at all.
        let qs = q.quotes(1_000_000, 3_000_000);
        assert!(qs.iter().all(|x| x.side == 1), "fully loaded long should stop bidding");
    }

    #[test]
    fn never_zero_price() {
        // tiny mark + huge spread/levels would underflow without the clamp.
        let q = Quoter {
            spread_bps: 20_000,
            size_micro: 1,
            levels: 5,
            tick_bps: 5000,
            inv_skew_bps: 0,
            risk_bps: 0,
            max_spread_bps: 0,
            size_skew_pct: 0,
        };
        let quotes = q.quotes(1, 0);
        assert!(quotes.iter().all(|x| x.price_micro >= 1));
    }

    #[test]
    fn client_order_id_round_trip_and_unique() {
        let mut seen = std::collections::HashSet::new();
        for epoch in 0..3u64 {
            for side in 0..2u8 {
                for level in 0..5u64 {
                    let id = client_order_id(side, level, epoch);
                    assert!(seen.insert(id), "collision at {side}/{level}/{epoch}");
                    assert_eq!(decode_client_order_id(id), (side, level, epoch));
                }
            }
        }
    }
}
