use anchor_lang::prelude::*;

use crate::constants::SCALE_UNIT;
use crate::errors::CleaveError;

#[derive(AnchorSerialize, AnchorDeserialize, Clone, Copy, PartialEq, Eq, Debug)]
pub enum OptionKind {
    Call,
    Put,
}

impl OptionKind {
    pub fn as_byte(&self) -> u8 {
        match self {
            OptionKind::Call => 0,
            OptionKind::Put => 1,
        }
    }
}

pub type MarketSeedParts = ([u8; 8], [u8; 8], [u8; 1], [u8; 1]);

#[account]
pub struct Market {
    pub admin: Pubkey,
    pub underlying: Pubkey,
    pub collateral_mint: Pubkey,
    pub oracle: Pubkey,
    pub oracle_feed_id: [u8; 32],
    pub strike: u64,
    pub expiry_ts: i64,
    pub kind: OptionKind,
    pub paused: bool,
    pub contract_size: u64,
    pub twap_window: i64,
    pub oracle_max_confidence_bps: u16,
    pub fee_bps: u16,
    /// Spot shock (bps) applied both ways for SPAN-lite maintenance margin.
    pub liq_shock_bps: u16,
    /// Keeper reward (bps of restored collateral) on liquidation.
    pub liq_fee_bps: u16,
    pub open_interest_long: u64,
    pub open_interest_short: u64,
    pub created_ts: i64,
    pub bump: u8,
}

impl Market {
    pub const SIZE: usize =
        8 + 32 + 32 + 32 + 32 + 32 + 8 + 8 + 1 + 1 + 8 + 8 + 2 + 2 + 2 + 2 + 8 + 8 + 8 + 1;

    pub fn is_expired(&self, now: i64) -> bool {
        now >= self.expiry_ts
    }

    /// Collateral locked to write `amount` contracts. v1 is fully collateralized
    /// at the strike ceiling, so liability never exceeds locked collateral.
    pub fn collateral_for(&self, amount: u64) -> Result<u64> {
        let per = self
            .strike
            .checked_mul(self.contract_size)
            .ok_or(CleaveError::MathOverflow)?
            .checked_div(SCALE_UNIT)
            .ok_or(CleaveError::MathOverflow)?;
        per.checked_mul(amount).ok_or(CleaveError::MathOverflow.into())
    }

    /// Owned byte components of the market PDA seeds, for building a signer.
    pub fn seed_parts(&self) -> MarketSeedParts {
        (
            self.strike.to_le_bytes(),
            self.expiry_ts.to_le_bytes(),
            [self.kind.as_byte()],
            [self.bump],
        )
    }
}
