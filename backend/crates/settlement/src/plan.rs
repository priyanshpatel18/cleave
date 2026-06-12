//! Settlement sequencing — pure functions, unit-tested. After a market expires
//! the book must first be undelegated off the ER, then `settle_expiry` runs on
//! the base layer. The on-chain program is authoritative; this just picks the
//! next step to attempt.

use cleave_sdk::accounts::{Market, Settlement};
use cleave_sdk::types::OptionKind;

/// The next action the settlement loop should take for a market.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Action {
    /// Not yet expired — nothing to do.
    Wait,
    /// Expired but the book is still delegated to the ER — undelegate first.
    Undelegate,
    /// Expired and book undelegated — run settle_expiry on the base layer.
    Settle,
    /// Settlement already recorded — done.
    Done,
}

/// Decide the next settlement step. Precedence: already-settled wins, then the
/// expiry gate, then undelegate-before-settle.
pub fn settlement_action(
    market: &Market,
    book_delegated: bool,
    settlement: Option<&Settlement>,
    now_ts: i64,
) -> Action {
    if settlement.map_or(false, |s| s.settled) {
        Action::Done
    } else if now_ts < market.expiry_ts {
        Action::Wait
    } else if book_delegated {
        Action::Undelegate
    } else {
        Action::Settle
    }
}

/// Intrinsic value per long contract at settlement (ITM amount; 0 if OTM/ATM).
pub fn payout_per_long(final_mark: u64, strike: u64, kind: OptionKind) -> u64 {
    match kind {
        OptionKind::Call => final_mark.saturating_sub(strike),
        OptionKind::Put => strike.saturating_sub(final_mark),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use solana_address::Address;

    fn zero_addr() -> Address {
        Address::new_from_array([0; 32])
    }

    fn market(expiry_ts: i64, kind: OptionKind) -> Market {
        Market {
            discriminator: [0; 8],
            admin: zero_addr(),
            underlying: zero_addr(),
            collateral_mint: zero_addr(),
            oracle: zero_addr(),
            oracle_feed_id: [0; 32],
            strike: 0,
            expiry_ts,
            kind,
            paused: false,
            contract_size: 0,
            twap_window: 0,
            oracle_max_confidence_bps: 0,
            fee_bps: 0,
            liq_shock_bps: 0,
            liq_fee_bps: 0,
            open_interest_long: 0,
            open_interest_short: 0,
            created_ts: 0,
            bump: 0,
        }
    }

    fn settlement(settled: bool) -> Settlement {
        Settlement {
            discriminator: [0; 8],
            market: zero_addr(),
            final_mark: 0,
            payout_per_long: 0,
            twap_sample_count: 0,
            settled,
            settled_ts: 0,
            bump: 0,
        }
    }

    #[test]
    fn done_when_settled() {
        let m = market(1000, OptionKind::Call);
        let s = settlement(true);
        // Settled wins even before expiry.
        assert_eq!(settlement_action(&m, true, Some(&s), 0), Action::Done);
        assert_eq!(settlement_action(&m, false, Some(&s), 5000), Action::Done);
    }

    #[test]
    fn wait_before_expiry() {
        let m = market(1000, OptionKind::Call);
        assert_eq!(settlement_action(&m, false, None, 999), Action::Wait);
        // Unsettled settlement account present, still before expiry.
        let s = settlement(false);
        assert_eq!(settlement_action(&m, true, Some(&s), 999), Action::Wait);
    }

    #[test]
    fn expiry_boundary_is_actionable() {
        // now_ts == expiry_ts is NOT before expiry => act.
        let m = market(1000, OptionKind::Call);
        assert_eq!(settlement_action(&m, true, None, 1000), Action::Undelegate);
        assert_eq!(settlement_action(&m, false, None, 1000), Action::Settle);
    }

    #[test]
    fn undelegate_then_settle_after_expiry() {
        let m = market(1000, OptionKind::Put);
        // Null settlement account => not settled.
        assert_eq!(settlement_action(&m, true, None, 2000), Action::Undelegate);
        assert_eq!(settlement_action(&m, false, None, 2000), Action::Settle);
        // Unsettled settlement present behaves the same.
        let s = settlement(false);
        assert_eq!(settlement_action(&m, true, Some(&s), 2000), Action::Undelegate);
        assert_eq!(settlement_action(&m, false, Some(&s), 2000), Action::Settle);
    }

    #[test]
    fn payout_call() {
        // ITM: mark above strike.
        assert_eq!(payout_per_long(150, 100, OptionKind::Call), 50);
        // OTM: mark below strike => 0.
        assert_eq!(payout_per_long(80, 100, OptionKind::Call), 0);
        // ATM => 0.
        assert_eq!(payout_per_long(100, 100, OptionKind::Call), 0);
    }

    #[test]
    fn payout_put() {
        // ITM: mark below strike.
        assert_eq!(payout_per_long(60, 100, OptionKind::Put), 40);
        // OTM: mark above strike => 0.
        assert_eq!(payout_per_long(120, 100, OptionKind::Put), 0);
        // ATM => 0.
        assert_eq!(payout_per_long(100, 100, OptionKind::Put), 0);
    }
}
