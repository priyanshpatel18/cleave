//! Synthetic market feed, LOAD TESTING ONLY (gated by `CLEAVE_GATEWAY_SYNTH`).
//! Churning books + marks pushed through the real fan-out path; never enabled in prod.

use cleave_sdk::accounts::{MarkState, OrderBook};
use cleave_sdk::types::Order;
use solana_address::Address;

/// Deterministic per-market generator with a random-walking mid and churning
/// levels, so successive `step()` calls produce realistic deltas.
pub struct SynthMarket {
    pub idx: u16,
    seed: u64,
    mid: i64,    // micro-USDC premium mid
    spot: u64,   // micro-USDC spot
    oi: u64,     // open interest, grows as synthetic fills land
    levels: u16, // price levels per side
    tick: u64,   // micro between levels
    seq: u64,
    owner: Address,
}

impl SynthMarket {
    pub fn new(idx: u16, levels: u16, tick: u64) -> Self {
        SynthMarket {
            idx,
            seed: 0x9E37_79B9_7F4A_7C15 ^ (idx as u64).wrapping_mul(0x1000_0001),
            mid: 7_400_000,
            spot: 150_000_000,
            oi: 0,
            levels,
            tick,
            seq: 0,
            owner: Address::new_from_array([7u8; 32]),
        }
    }

    fn rng(&mut self) -> u64 {
        // xorshift64*
        let mut x = self.seed;
        x ^= x >> 12;
        x ^= x << 25;
        x ^= x >> 27;
        self.seed = x;
        x.wrapping_mul(0x2545_F491_4F6C_DD1D)
    }

    fn jitter(&mut self, span: i64) -> i64 {
        (self.rng() % (2 * span as u64 + 1)) as i64 - span
    }

    /// Advance one tick and return the new synthetic order book.
    pub fn step(&mut self) -> OrderBook {
        // Random-walk the mid and spot.
        self.mid = (self.mid + self.jitter(self.tick as i64)).max(self.tick as i64 * 2);
        self.spot = (self.spot as i64 + self.jitter(200_000)).max(1) as u64;
        // Some synthetic fills land each step (drives OI + trade-like churn).
        self.oi = self.oi.wrapping_add(self.rng() % 5);
        self.seq += 1;

        let mut bids = Vec::with_capacity(self.levels as usize);
        let mut asks = Vec::with_capacity(self.levels as usize);
        let half = self.tick / 2;
        for i in 0..self.levels as u64 {
            let qty = 1_000_000 + (self.rng() % 5_000_000);
            let bid_px = (self.mid as u64).saturating_sub(half + i * self.tick).max(1);
            let ask_px = (self.mid as u64).saturating_add(half + i * self.tick);
            let id = self.seq * 1000 + i;
            bids.push(self.order(id, bid_px, qty));
            asks.push(self.order(id + 500, ask_px, qty));
        }

        OrderBook {
            discriminator: [0; 8],
            market: self.owner,
            expiry_ts: 0,
            fee_bps: 10,
            next_order_id: self.seq * 1000 + 1000,
            next_sequence: self.seq,
            fills_since_last_commit: (self.oi % 64) as u32,
            last_commit_slot: self.seq,
            last_commit_ts: 0,
            turnover_since_last_commit: 0,
            max_fills_before_commit: 64,
            commit_interval_secs: 0,
            max_turnover_before_commit: 0,
            open_interest_long: self.oi,
            open_interest_short: self.oi,
            protocol_fees: 0,
            bump: 0,
            bids,
            asks,
        }
    }

    pub fn mark(&self) -> MarkState {
        MarkState {
            discriminator: [0; 8],
            market: self.owner,
            spot: self.spot,
            iv_bps: 6000 + (self.seed % 2000) as u32,
            mark_price: self.mid as u64,
            delta: 500_000_000,
            gamma: 1_000_000,
            vega: 250_000_000,
            theta: -50_000_000,
            last_update_slot: self.seq,
            bump: 0,
        }
    }

    fn order(&self, id: u64, price: u64, qty: u64) -> Order {
        Order {
            order_id: id,
            client_order_id: id,
            owner: self.owner,
            price,
            qty,
            sequence: id,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn step_produces_full_two_sided_book() {
        let mut m = SynthMarket::new(0, 8, 10_000);
        let b = m.step();
        assert_eq!(b.bids.len(), 8);
        assert_eq!(b.asks.len(), 8);
        // bids strictly below asks
        let best_bid = b.bids.iter().map(|o| o.price).max().unwrap();
        let best_ask = b.asks.iter().map(|o| o.price).min().unwrap();
        assert!(best_bid < best_ask, "bid {best_bid} ask {best_ask}");
        // no zero prices/qtys
        assert!(b.bids.iter().all(|o| o.price > 0 && o.qty > 0));
    }

    #[test]
    fn oi_is_monotonic_nondecreasing_and_book_churns() {
        let mut m = SynthMarket::new(3, 5, 5_000);
        let a = m.step();
        let b = m.step();
        assert!(b.open_interest_long >= a.open_interest_long);
        assert!(b.next_sequence > a.next_sequence);
    }

    #[test]
    fn distinct_markets_diverge() {
        let mut m0 = SynthMarket::new(0, 4, 1000);
        let mut m1 = SynthMarket::new(1, 4, 1000);
        for _ in 0..10 {
            m0.step();
            m1.step();
        }
        // Different seeds => different mids after a walk.
        assert_ne!(m0.mark().mark_price, m1.mark().mark_price);
    }
}
