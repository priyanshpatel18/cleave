use anchor_lang::prelude::*;

use crate::constants::MAX_ORDERS_PER_SIDE;

#[derive(AnchorSerialize, AnchorDeserialize, Clone, Copy, PartialEq, Eq, Debug)]
pub enum Side {
    Buy,
    Sell,
}

#[derive(AnchorSerialize, AnchorDeserialize, Clone, Copy, PartialEq, Eq, Debug)]
pub enum OrderType {
    Limit,
    ImmediateOrCancel,
    PostOnly,
    /// Taker-only: crosses the book immediately via `place_market_order`,
    /// never rests. Rejected by `place_order` (which only takes resting types).
    Market,
}

#[derive(AnchorSerialize, AnchorDeserialize, Clone, Copy, Debug)]
pub struct Order {
    pub order_id: u64,
    pub client_order_id: u64,
    pub owner: Pubkey,
    pub price: u64,
    pub qty: u64,
    pub sequence: u64,
}

impl Order {
    pub const SIZE: usize = 8 + 8 + 32 + 8 + 8 + 8;
}

#[account]
pub struct OrderBook {
    pub market: Pubkey,
    /// Snapshot of `market.expiry_ts` so the ER hot path needs no Market read.
    pub expiry_ts: i64,
    /// Snapshot of `market.fee_bps`.
    pub fee_bps: u16,
    pub next_order_id: u64,
    pub next_sequence: u64,
    pub fills_since_last_commit: u32,
    pub last_commit_slot: u64,
    /// Wall-clock of the last commit, for the `commit_interval_secs` bound.
    pub last_commit_ts: i64,
    /// Traded notional (premium) since the last commit; on-chain proxy for the
    /// "PnL-change" checkpoint trigger.
    pub turnover_since_last_commit: u64,
    // ---- Commit cadence policy (0 on any field disables that bound) ----
    pub max_fills_before_commit: u32,
    pub commit_interval_secs: i64,
    pub max_turnover_before_commit: u64,
    pub open_interest_long: u64,
    pub open_interest_short: u64,
    pub protocol_fees: u64,
    pub bump: u8,
    pub bids: Vec<Order>,
    pub asks: Vec<Order>,
}

impl OrderBook {
    pub const SIDE_VEC: usize = 4 + MAX_ORDERS_PER_SIDE * Order::SIZE;
    pub const SIZE: usize =
        8 + 32 + 8 + 2 + 8 + 8 + 4 + 8 + 8 + 8 + 4 + 8 + 8 + 8 + 8 + 8 + 1 + Self::SIDE_VEC * 2;
}
