use anchor_lang::prelude::*;

/// On-chain crank schedule for a market: holds the cadence so the decision of
/// what is due lives on-chain, not in the `crank_tick` caller.
#[account]
pub struct Scheduler {
    pub market: Pubkey,
    /// Seconds between oracle TWAP samples (0 disables).
    pub oracle_interval_secs: i64,
    /// Seconds between Black-Scholes mark/greeks refreshes (0 disables).
    pub greeks_interval_secs: i64,
    pub last_oracle_ts: i64,
    pub last_greeks_ts: i64,
    pub bump: u8,
}

impl Scheduler {
    pub const SIZE: usize = 8 + 32 + 8 + 8 + 8 + 8 + 1;
}
