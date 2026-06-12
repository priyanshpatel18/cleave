//! Quoting logic — pure, unit-tested. Produces a symmetric ladder of bids and
//! asks around a mark price, with a clamped linear inventory skew that leans the
//! mid toward unwinding the book's net position. All prices are micro-USDC.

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
}

impl Quoter {
    /// Build `levels` bids and `levels` asks around `mark_micro`. Returns empty
    /// if `mark_micro == 0`. Inventory > 0 (net long) lowers the mid to lean to
    /// sell; inventory < 0 (net short) raises it.
    pub fn quotes(&self, mark_micro: u64, inventory: i128) -> Vec<Quote> {
        if mark_micro == 0 {
            return Vec::new();
        }
        let mark = mark_micro as i128;

        // Clamped linear inventory skew in bps.
        let skew_bps: i128 = if self.size_micro == 0 {
            0
        } else {
            (inventory / self.size_micro as i128 * self.inv_skew_bps as i128)
                .clamp(-(self.spread_bps as i128), self.spread_bps as i128)
        };

        let half_spread = self.spread_bps as i128 / 2;
        let mut out = Vec::with_capacity(2 * self.levels as usize);

        for i in 0..self.levels as i128 {
            let step = half_spread + i * self.tick_bps as i128;
            // bid: mark down by (step + skew); ask: mark up by (step - skew).
            let bid_off = step + skew_bps;
            let ask_off = step - skew_bps;
            let bid = apply_bps(mark, -bid_off);
            let ask = apply_bps(mark, ask_off);
            out.push(Quote { side: 0, price_micro: bid, qty_micro: self.size_micro });
            out.push(Quote { side: 1, price_micro: ask, qty_micro: self.size_micro });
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
        Quoter { spread_bps: 40, size_micro: 1_000_000, levels: 3, tick_bps: 10, inv_skew_bps: 5 }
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
    fn never_zero_price() {
        // tiny mark + huge spread/levels would underflow without the clamp.
        let q = Quoter { spread_bps: 20_000, size_micro: 1, levels: 5, tick_bps: 5000, inv_skew_bps: 0 };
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
