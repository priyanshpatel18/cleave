use anchor_lang::prelude::*;

/// Cross-series portfolio margin, one per (owner, underlying): a keeper nets
/// greek exposure into one requirement. Greeks are WAD, contract-scaled.
#[account]
pub struct Portfolio {
    pub owner: Pubkey,
    pub underlying: Pubkey,
    pub net_delta: i128,
    pub net_gamma: i128,
    pub net_vega: i128,
    /// Portfolio maintenance requirement in collateral base units (micro-USDC).
    pub maintenance: u64,
    /// Number of series legs folded into the last recompute.
    pub legs: u32,
    pub last_update_slot: u64,
    pub bump: u8,
}

impl Portfolio {
    pub const SIZE: usize = 8 + 32 + 32 + 16 + 16 + 16 + 8 + 4 + 8 + 1;
}
