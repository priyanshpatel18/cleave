use anchor_lang::prelude::*;

#[account]
pub struct Settlement {
    pub market: Pubkey,
    pub final_mark: u64,
    pub payout_per_long: u64,
    pub twap_sample_count: u16,
    pub settled: bool,
    pub settled_ts: i64,
    pub bump: u8,
}

impl Settlement {
    pub const SIZE: usize = 8 + 32 + 8 + 8 + 2 + 1 + 8 + 1;
}
