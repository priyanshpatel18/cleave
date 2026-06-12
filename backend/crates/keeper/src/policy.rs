//! Crank cadence decisions, pure functions. The keeper acts proactively (`>=`)
//! before the program's reject path trips; on-chain checks remain authoritative.

use cleave_sdk::accounts::{MarkState, OrderBook, Scheduler};

/// Hard slot-lag ceiling mirrored from the program (MAX_COMMIT_LAG_SLOTS).
pub const MAX_COMMIT_LAG_SLOTS: u64 = 1500;

pub fn oracle_sample_due(s: &Scheduler, now_ts: i64) -> bool {
    s.oracle_interval_secs > 0 && now_ts - s.last_oracle_ts >= s.oracle_interval_secs
}

pub fn greeks_refresh_due(s: &Scheduler, now_ts: i64) -> bool {
    s.greeks_interval_secs > 0 && now_ts - s.last_greeks_ts >= s.greeks_interval_secs
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CommitDecision {
    pub due: bool,
    pub reason: &'static str,
}

/// Whether the delegated book should be committed back to the base layer. Bounds
/// match the program's commit cadence policy; the first tripped bound wins.
pub fn commit_due(book: &OrderBook, now_slot: u64, now_ts: i64) -> CommitDecision {
    // Only meaningful once the book is in ER mode (has committed at least once).
    if book.last_commit_slot == 0 {
        return CommitDecision { due: false, reason: "not-in-er" };
    }
    if book.max_fills_before_commit > 0
        && book.fills_since_last_commit >= book.max_fills_before_commit
    {
        return CommitDecision { due: true, reason: "fills" };
    }
    if book.commit_interval_secs > 0 && now_ts - book.last_commit_ts >= book.commit_interval_secs {
        return CommitDecision { due: true, reason: "interval" };
    }
    if book.max_turnover_before_commit > 0
        && book.turnover_since_last_commit >= book.max_turnover_before_commit
    {
        return CommitDecision { due: true, reason: "turnover" };
    }
    if now_slot.saturating_sub(book.last_commit_slot) >= MAX_COMMIT_LAG_SLOTS {
        return CommitDecision { due: true, reason: "slot-lag" };
    }
    CommitDecision { due: false, reason: "fresh" }
}

/// Pick the IV to push: the on-chain mark's IV if set, else a fallback.
pub fn next_iv_bps(mark: Option<&MarkState>, fallback: u32) -> u32 {
    match mark {
        Some(m) if m.iv_bps > 0 => m.iv_bps,
        _ => fallback,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use solana_address::Address;

    fn scheduler(oi: i64, gi: i64, lo: i64, lg: i64) -> Scheduler {
        Scheduler {
            discriminator: [0; 8],
            market: Address::new_from_array([0; 32]),
            oracle_interval_secs: oi,
            greeks_interval_secs: gi,
            last_oracle_ts: lo,
            last_greeks_ts: lg,
            bump: 0,
        }
    }

    fn book(
        last_commit_slot: u64,
        fills: u32,
        max_fills: u32,
        interval: i64,
        last_commit_ts: i64,
        turnover: u64,
        max_turnover: u64,
    ) -> OrderBook {
        OrderBook {
            discriminator: [0; 8],
            market: Address::new_from_array([0; 32]),
            expiry_ts: 0,
            fee_bps: 0,
            next_order_id: 0,
            next_sequence: 0,
            fills_since_last_commit: fills,
            last_commit_slot,
            last_commit_ts,
            turnover_since_last_commit: turnover,
            max_fills_before_commit: max_fills,
            commit_interval_secs: interval,
            max_turnover_before_commit: max_turnover,
            open_interest_long: 0,
            open_interest_short: 0,
            protocol_fees: 0,
            bump: 0,
            bids: vec![],
            asks: vec![],
        }
    }

    #[test]
    fn oracle_and_greeks_due_boundaries() {
        let s = scheduler(60, 30, 1000, 1000);
        assert!(!oracle_sample_due(&s, 1059));
        assert!(oracle_sample_due(&s, 1060));
        assert!(greeks_refresh_due(&s, 1030));
        assert!(!greeks_refresh_due(&s, 1029));
        // disabled (interval 0) never due
        let off = scheduler(0, 0, 0, 0);
        assert!(!oracle_sample_due(&off, 1_000_000));
        assert!(!greeks_refresh_due(&off, 1_000_000));
    }

    #[test]
    fn commit_reason_precedence() {
        // base layer (last_commit_slot 0) never due
        assert_eq!(commit_due(&book(0, 999, 1, 0, 0, 0, 0), 9999, 9999).reason, "not-in-er");
        // fills first
        assert_eq!(commit_due(&book(10, 64, 64, 60, 0, 0, 0), 11, 1000).reason, "fills");
        // interval next
        assert_eq!(commit_due(&book(10, 0, 64, 60, 100, 0, 0), 11, 160).reason, "interval");
        // turnover next
        assert_eq!(commit_due(&book(10, 0, 64, 0, 0, 1000, 1000), 11, 0).reason, "turnover");
        // hard slot lag
        assert_eq!(commit_due(&book(10, 0, 0, 0, 0, 0, 0), 10 + 1500, 0).reason, "slot-lag");
        // fresh
        assert!(!commit_due(&book(10, 1, 64, 60, 100, 1, 1000), 11, 120).due);
    }

    #[test]
    fn iv_selection() {
        assert_eq!(next_iv_bps(None, 5000), 5000);
        let mut m = MarkState {
            discriminator: [0; 8],
            market: Address::new_from_array([0; 32]),
            spot: 0,
            iv_bps: 0,
            mark_price: 0,
            delta: 0,
            gamma: 0,
            vega: 0,
            theta: 0,
            last_update_slot: 0,
            bump: 0,
        };
        assert_eq!(next_iv_bps(Some(&m), 5000), 5000);
        m.iv_bps = 6500;
        assert_eq!(next_iv_bps(Some(&m), 5000), 6500);
    }
}
