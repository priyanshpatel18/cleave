//! Liquidation risk checks, pure functions. On-chain `maintenance_margin` is
//! authoritative; an over-eager trigger here is harmless (it just bounces).

use cleave_sdk::accounts::{MarkState, Market, Position};

/// Equity backing a position: collateral minus premium already reserved by
/// resting buy orders.
pub fn equity(p: &Position) -> u64 {
    p.collateral.saturating_sub(p.premium_reserved)
}

/// Whether a position's margin short is underwater, plus the maintenance deficit.
/// Breach: locked margin OR equity below the `liq_shock_bps`-shocked short notional.
pub fn is_underwater(p: &Position, mark: &MarkState, market: &Market) -> (bool, u64) {
    // Gate: only margin shorts with live exposure can be liquidated.
    if !p.is_margin || p.short_size <= p.committed_short {
        return (false, 0);
    }

    let shocked_price =
        mark.mark_price as u128 * (10_000 + market.liq_shock_bps as u128) / 10_000;
    let maint_u128 = p.short_size as u128 * shocked_price;
    let maint = if maint_u128 > u64::MAX as u128 {
        u64::MAX
    } else {
        maint_u128 as u64
    };

    let locked = p.locked as u128;
    let eq = equity(p) as u128;
    let breached = locked < maint as u128 || eq < maint as u128;
    let backing = locked.min(eq);
    let deficit = (maint as u128).saturating_sub(backing);
    let deficit = if deficit > u64::MAX as u128 {
        u64::MAX
    } else {
        deficit as u64
    };
    (breached, deficit)
}

/// Filter to the positions that are currently liquidatable for this market.
pub fn liquidatable<'a>(
    ps: &'a [Position],
    mark: &MarkState,
    market: &Market,
) -> Vec<&'a Position> {
    ps.iter()
        .filter(|p| is_underwater(p, mark, market).0)
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use cleave_sdk::types::OptionKind;
    use solana_address::Address;

    fn zero_addr() -> Address {
        Address::new_from_array([0; 32])
    }

    fn position(
        collateral: u64,
        locked: u64,
        premium_reserved: u64,
        short_size: u64,
        committed_short: u64,
        is_margin: bool,
    ) -> Position {
        Position {
            discriminator: [0; 8],
            market: zero_addr(),
            owner: zero_addr(),
            collateral,
            locked,
            premium_reserved,
            resting_sell: 0,
            long_size: 0,
            short_size,
            committed_short,
            is_margin,
            bump: 0,
        }
    }

    fn mark(mark_price: u64) -> MarkState {
        MarkState {
            discriminator: [0; 8],
            market: zero_addr(),
            spot: 0,
            iv_bps: 0,
            mark_price,
            delta: 0,
            gamma: 0,
            vega: 0,
            theta: 0,
            last_update_slot: 0,
            bump: 0,
        }
    }

    fn market(liq_shock_bps: u16) -> Market {
        Market {
            discriminator: [0; 8],
            admin: zero_addr(),
            underlying: zero_addr(),
            collateral_mint: zero_addr(),
            oracle: zero_addr(),
            oracle_feed_id: [0; 32],
            strike: 0,
            expiry_ts: 0,
            kind: OptionKind::Call,
            paused: false,
            contract_size: 0,
            twap_window: 0,
            oracle_max_confidence_bps: 0,
            fee_bps: 0,
            liq_shock_bps,
            liq_fee_bps: 0,
            open_interest_long: 0,
            open_interest_short: 0,
            created_ts: 0,
            bump: 0,
        }
    }

    #[test]
    fn equity_subtracts_premium_reserved() {
        let p = position(1000, 0, 300, 0, 0, true);
        assert_eq!(equity(&p), 700);
        // saturating: premium exceeds collateral.
        let p = position(100, 0, 300, 0, 0, true);
        assert_eq!(equity(&p), 0);
    }

    #[test]
    fn gate_not_margin() {
        // Healthy short but not on margin => never liquidatable.
        let p = position(0, 0, 0, 10, 0, false);
        let (breached, deficit) = is_underwater(&p, &mark(100), &market(0));
        assert!(!breached);
        assert_eq!(deficit, 0);
    }

    #[test]
    fn gate_no_live_short() {
        // Margin, but entire short is committed (sold) => no live exposure.
        let p = position(0, 0, 0, 10, 10, true);
        assert!(!is_underwater(&p, &mark(100), &market(0)).0);
        // short_size below committed_short likewise gates off.
        let p = position(0, 0, 0, 5, 10, true);
        assert!(!is_underwater(&p, &mark(100), &market(0)).0);
    }

    #[test]
    fn breach_via_locked() {
        // maint = 10 * 100 = 1000. locked 500 < 1000 => breached.
        let p = position(5000, 500, 0, 10, 0, true);
        let (breached, deficit) = is_underwater(&p, &mark(100), &market(0));
        assert!(breached);
        // backing = min(locked 500, equity 5000) = 500; deficit = 500.
        assert_eq!(deficit, 500);
    }

    #[test]
    fn breach_via_equity() {
        // maint = 1000. locked 2000 ok, but equity 800 < 1000 => breached.
        let p = position(800, 2000, 0, 10, 0, true);
        let (breached, deficit) = is_underwater(&p, &mark(100), &market(0));
        assert!(breached);
        // backing = min(2000, 800) = 800; deficit = 200.
        assert_eq!(deficit, 200);
    }

    #[test]
    fn exactly_at_maint_is_safe() {
        // maint = 1000. locked == equity == 1000 => not breached (strict <).
        let p = position(1000, 1000, 0, 10, 0, true);
        let (breached, deficit) = is_underwater(&p, &mark(100), &market(0));
        assert!(!breached);
        assert_eq!(deficit, 0);
    }

    #[test]
    fn shock_raises_requirement() {
        // Without shock maint = 1000 (safe at locked/equity 1000).
        let p = position(1000, 1000, 0, 10, 0, true);
        assert!(!is_underwater(&p, &mark(100), &market(0)).0);
        // With 5000 bps shock, price 100 -> 150, maint = 1500 > 1000 => breached.
        assert!(is_underwater(&p, &mark(100), &market(5000)).0);
    }

    #[test]
    fn liquidatable_filters() {
        let safe = position(5000, 5000, 0, 10, 0, true);
        let underwater = position(100, 100, 0, 10, 0, true);
        let not_margin = position(0, 0, 0, 10, 0, false);
        let ps = vec![safe, underwater.clone(), not_margin];
        let hits = liquidatable(&ps, &mark(100), &market(0));
        assert_eq!(hits.len(), 1);
        assert_eq!(hits[0].locked, 100);
    }
}
