use anchor_lang::prelude::*;

/// Per-market mark price + greeks, recomputed by the crank (base layer or ER).
/// Greeks are WAD (1e9); spot/mark are collateral base units (micro-USDC).
#[account]
pub struct MarkState {
    pub market: Pubkey,
    pub spot: u64,
    pub iv_bps: u32,
    pub mark_price: u64,
    pub delta: i128,
    pub gamma: i128,
    pub vega: i128,
    pub theta: i128,
    pub last_update_slot: u64,
    pub bump: u8,
}

impl MarkState {
    pub const SIZE: usize = 8 + 32 + 8 + 4 + 8 + 16 + 16 + 16 + 16 + 8 + 1;
}
