//! PDA derivation mirroring programs/cleave/src/constants.rs seeds. Uses
//! `Address::find_program_address` (curve25519 feature).

use cleave_sdk::types::OptionKind;
use solana_address::Address;

use crate::config::program_id;

fn pda(seeds: &[&[u8]]) -> Address {
    Address::find_program_address(seeds, &program_id()).0
}

pub fn market_pda(underlying: &Address, strike: u64, expiry_ts: i64, kind: OptionKind) -> Address {
    let strike_le = strike.to_le_bytes();
    let expiry_le = expiry_ts.to_le_bytes();
    let kind_byte = [match kind {
        OptionKind::Call => 0u8,
        OptionKind::Put => 1u8,
    }];
    pda(&[
        b"market",
        underlying.as_ref(),
        &strike_le,
        &expiry_le,
        &kind_byte,
    ])
}

pub fn vault_pda(market: &Address) -> Address {
    pda(&[b"vault", market.as_ref()])
}
pub fn position_pda(market: &Address, owner: &Address) -> Address {
    pda(&[b"position", market.as_ref(), owner.as_ref()])
}
pub fn book_pda(market: &Address) -> Address {
    pda(&[b"book", market.as_ref()])
}
pub fn settlement_pda(market: &Address) -> Address {
    pda(&[b"settlement", market.as_ref()])
}
pub fn oracle_pda(market: &Address) -> Address {
    pda(&[b"oracle", market.as_ref()])
}
pub fn mark_pda(market: &Address) -> Address {
    pda(&[b"mark", market.as_ref()])
}
pub fn scheduler_pda(market: &Address) -> Address {
    pda(&[b"scheduler", market.as_ref()])
}
pub fn insurance_pda(market: &Address) -> Address {
    pda(&[b"insurance", market.as_ref()])
}
pub fn portfolio_pda(owner: &Address, underlying: &Address) -> Address {
    pda(&[b"portfolio", owner.as_ref(), underlying.as_ref()])
}

/// MagicBlock delegation-program PDAs for one delegated account. The buffer
/// lives under the OWNER program; record + metadata under the delegation program.
#[derive(Debug, Clone, Copy)]
pub struct DelegationAccounts {
    pub buffer: Address,
    pub record: Address,
    pub metadata: Address,
}

pub fn delegation_accounts(delegated: &Address) -> DelegationAccounts {
    let deleg = crate::config::delegation_program_id();
    DelegationAccounts {
        buffer: Address::find_program_address(&[b"buffer", delegated.as_ref()], &program_id()).0,
        record: Address::find_program_address(&[b"delegation", delegated.as_ref()], &deleg).0,
        metadata: Address::find_program_address(
            &[b"delegation-metadata", delegated.as_ref()],
            &deleg,
        )
        .0,
    }
}

/// All child PDAs for a market, bundled for the services.
#[derive(Debug, Clone, Copy)]
pub struct MarketPdas {
    pub book: Address,
    pub mark: Address,
    pub settlement: Address,
    pub oracle: Address,
    pub scheduler: Address,
    pub vault: Address,
}

pub fn derive_pdas(market: &Address) -> MarketPdas {
    MarketPdas {
        book: book_pda(market),
        mark: mark_pda(market),
        settlement: settlement_pda(market),
        oracle: oracle_pda(market),
        scheduler: scheduler_pda(market),
        vault: vault_pda(market),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use solana_address::address;

    #[test]
    fn market_pda_deterministic_and_kind_sensitive() {
        let u = address!("So11111111111111111111111111111111111111112");
        let c = market_pda(&u, 150_000_000, 1_900_000_000, OptionKind::Call);
        let c2 = market_pda(&u, 150_000_000, 1_900_000_000, OptionKind::Call);
        let p = market_pda(&u, 150_000_000, 1_900_000_000, OptionKind::Put);
        assert_eq!(c, c2);
        assert_ne!(c, p);
    }

    #[test]
    fn child_pdas_distinct() {
        let m = market_pda(
            &address!("So11111111111111111111111111111111111111112"),
            1,
            2,
            OptionKind::Call,
        );
        assert_ne!(book_pda(&m), vault_pda(&m));
        assert_ne!(mark_pda(&m), settlement_pda(&m));
    }
}
