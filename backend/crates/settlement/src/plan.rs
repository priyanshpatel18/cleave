//! Settlement sequencing - pure functions, unit-tested. After a market expires
//! the book must first be undelegated off the ER, then `settle_expiry` runs on
//! the base layer. The on-chain program is authoritative; this just picks the
//! next step to attempt.

use cleave_sdk::accounts::{Market, Settlement};
use cleave_sdk::types::OptionKind;

/// The next action the settlement loop should take for a market.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Action {
    /// Not yet expired - nothing to do.
    Wait,
    /// Expired but the book is still delegated to the ER - undelegate first.
    Undelegate,
    /// Expired and book undelegated - run settle_expiry on the base layer.
    Settle,
    /// Settlement already recorded - done.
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

/// Collateral scaling: `payout_per_long = intrinsic * contract_size / SCALE_UNIT`,
/// matching the on-chain `apply_settlement`.
const SCALE_UNIT: u128 = 1_000_000;

/// Explicit post-settlement solvency invariant. The venue is fully collateralised
/// at strike, so vault + insurance should always cover the total amount owed to
/// longs; this makes that guarantee checkable instead of trusting saturating math.
/// It also surfaces the on-chain `intrinsic().min(strike)` cap, under which a
/// deep-ITM long is paid less than its true intrinsic value.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Solvency {
    /// Total owed to all longs at settlement (micro-collateral).
    pub total_payout: u128,
    /// Vault + insurance balance available (micro-collateral).
    pub available: u128,
    /// Amount by which `available` falls short of `total_payout` (0 = solvent).
    pub shortfall: u128,
    /// Per-contract intrinsic lost to the `min(strike)` cap (0 = cap not binding).
    pub capped_loss_per_long: u64,
}

impl Solvency {
    pub fn is_solvent(&self) -> bool {
        self.shortfall == 0
    }
    pub fn cap_binding(&self) -> bool {
        self.capped_loss_per_long > 0
    }
}

/// Build the solvency report for a settled market. `payout_per_long` is the
/// on-chain (already capped + scaled) value from the Settlement account.
#[allow(clippy::too_many_arguments)]
pub fn solvency_report(
    oi_long: u64,
    payout_per_long: u64,
    vault_balance: u64,
    insurance_balance: u64,
    strike: u64,
    contract_size: u64,
    final_mark: u64,
    kind: OptionKind,
) -> Solvency {
    let total_payout = (oi_long as u128) * (payout_per_long as u128);
    let available = vault_balance as u128 + insurance_balance as u128;
    let shortfall = total_payout.saturating_sub(available);

    // Per-unit intrinsic ABOVE the strike cap, scaled like payout_per_long.
    let raw = match kind {
        OptionKind::Call => final_mark.saturating_sub(strike),
        OptionKind::Put => strike.saturating_sub(final_mark),
    };
    let over_cap = raw.saturating_sub(strike);
    let capped_loss_per_long = ((over_cap as u128) * (contract_size as u128) / SCALE_UNIT) as u64;

    Solvency { total_payout, available, shortfall, capped_loss_per_long }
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
    fn solvency_ok_when_vault_covers_payout() {
        // 10 longs * 50 payout = 500 owed; vault 400 + insurance 100 = 500.
        let r = solvency_report(10, 50, 400, 100, 100, 1_000_000, 150, OptionKind::Call);
        assert_eq!(r.total_payout, 500);
        assert_eq!(r.available, 500);
        assert!(r.is_solvent());
        assert_eq!(r.shortfall, 0);
        assert!(!r.cap_binding()); // mark 150 <= 2*strike, cap not binding
    }

    #[test]
    fn solvency_flags_shortfall() {
        // 10 longs * 50 = 500 owed; only 300 available => 200 short.
        let r = solvency_report(10, 50, 200, 100, 100, 1_000_000, 150, OptionKind::Call);
        assert!(!r.is_solvent());
        assert_eq!(r.shortfall, 200);
    }

    #[test]
    fn solvency_flags_strike_cap_on_deep_itm_call() {
        // final_mark 350, strike 100 => raw intrinsic 250, capped at 100.
        // payout_per_long passed in is the on-chain capped value (100).
        let r = solvency_report(1, 100, 100, 0, 100, 1_000_000, 350, OptionKind::Call);
        assert!(r.cap_binding());
        // lost per long = (250 - 100) * contract_size/SCALE = 150.
        assert_eq!(r.capped_loss_per_long, 150);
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
