//! PDA derivation mirroring programs/cleave/src/constants.rs seeds. Uses
//! `Address::find_program_address` (curve25519 feature).

use cleave_sdk::types::OptionKind;
use solana_address::{address, Address};

use crate::config::program_id;

/// Classic SPL Token + Associated Token program ids. Collateral lives on the
/// classic token program (not Token-2022) across the venue and tooling.
const TOKEN_PROGRAM: Address = address!("TokenkegQfeZyiNwAJbNbGKPFXCWuBvf9Ss623VQ5DA");
const ASSOCIATED_TOKEN_PROGRAM: Address =
    address!("ATokenGPvbdGVxr1b2hvZbsiqW5xWH25efTNsLJA8knL");

fn pda(seeds: &[&[u8]]) -> Address {
    Address::find_program_address(seeds, &program_id()).0
}

/// The associated token account (ATA) for `owner` holding `mint` on the classic
/// SPL Token program. Mirrors spl-associated-token-account's derivation so
/// services derive their own collateral account instead of configuring it by
/// hand (which let a stale account hold the wrong mint).
pub fn associated_token_address(owner: &Address, mint: &Address) -> Address {
    Address::find_program_address(
        &[owner.as_ref(), TOKEN_PROGRAM.as_ref(), mint.as_ref()],
        &ASSOCIATED_TOKEN_PROGRAM,
    )
    .0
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

    #[test]
    fn ata_deterministic_and_seed_ordered() {
        let owner = address!("So11111111111111111111111111111111111111112");
        let mint = address!("EPjFWdd5AufqSSqeM2qN1xzybapC8G4wEGGkZwyTDt1v");
        assert_eq!(
            associated_token_address(&owner, &mint),
            associated_token_address(&owner, &mint)
        );
        // Owner and mint occupy distinct seed slots: swapping them must change
        // the address (guards against a seed-order regression).
        assert_ne!(
            associated_token_address(&owner, &mint),
            associated_token_address(&mint, &owner)
        );
    }
}
