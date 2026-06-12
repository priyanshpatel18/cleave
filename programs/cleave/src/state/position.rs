use anchor_lang::prelude::*;

#[account]
pub struct Position {
    pub market: Pubkey,
    pub owner: Pubkey,
    /// Total vault claim attributable to this trader (deposits ± premiums).
    pub collateral: u64,
    /// Portion of `collateral` locked as short margin.
    pub locked: u64,
    /// Premium reserved by resting buy orders.
    pub premium_reserved: u64,
    /// Short capacity reserved by resting sell orders.
    pub resting_sell: u64,
    pub long_size: u64,
    pub short_size: u64,
    /// Short that has been matched against longs (sold).
    pub committed_short: u64,
    /// True if any short was written on SPAN-lite margin (partial collateral).
    pub is_margin: bool,
    pub bump: u8,
}

impl Position {
    pub const SIZE: usize = 8 + 32 + 32 + 8 + 8 + 8 + 8 + 8 + 8 + 8 + 1 + 1;

    pub fn free(&self) -> u64 {
        self.collateral
            .saturating_sub(self.locked)
            .saturating_sub(self.premium_reserved)
    }

    pub fn uncommitted_short(&self) -> u64 {
        self.short_size.saturating_sub(self.committed_short)
    }

    pub fn sellable_short(&self) -> u64 {
        self.uncommitted_short().saturating_sub(self.resting_sell)
    }
}
