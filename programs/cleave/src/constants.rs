use anchor_lang::prelude::*;

pub const MARKET_SEED: &[u8] = b"market";
pub const VAULT_SEED: &[u8] = b"vault";
pub const POSITION_SEED: &[u8] = b"position";
pub const ORDER_BOOK_SEED: &[u8] = b"book";
pub const SETTLEMENT_SEED: &[u8] = b"settlement";
pub const ORACLE_SEED: &[u8] = b"oracle";
pub const MARK_SEED: &[u8] = b"mark";
pub const INSURANCE_SEED: &[u8] = b"insurance";
pub const SCHEDULER_SEED: &[u8] = b"scheduler";
pub const PORTFOLIO_SEED: &[u8] = b"portfolio";

/// Portfolio-margin shocks applied to the netted greek buckets.
pub const PORTFOLIO_SPOT_SHOCK_BPS: i128 = 2_000; // ±20% spot
pub const PORTFOLIO_VOL_SHOCK_BPS: i128 = 2_000; // ±20% vol (absolute, in WAD terms below)

/// Ring-buffer capacity for oracle TWAP samples.
pub const MAX_OBS: usize = 96;
/// Minimum in-window samples required for a valid settlement TWAP.
pub const MIN_TWAP_SAMPLES: u32 = 3;

/// Collateral / quote token decimals assumed for price math (USDC = 6).
pub const COLLATERAL_DECIMALS: i32 = 6;

/// Minimum seconds between `now` and `expiry_ts` at creation. Small so live
/// integration tests can create a market that expires within a single run.
pub const MIN_EXPIRY_HORIZON: i64 = 5;

pub const MAX_FEE_BPS: u16 = 10_000;
pub const MAX_ORDERS_PER_SIDE: usize = 32;

/// Max ER slots the book may go without a commit before the hot path rejects.
/// Only enforced once a commit has happened (last_commit_slot > 0, ER mode).
pub const MAX_COMMIT_LAG_SLOTS: u64 = 1500;

/// `contract_size == SCALE_UNIT` means one contract equals one unit of
/// underlying; payout/collateral math divides by it to stay in base units.
pub const SCALE_UNIT: u64 = 1_000_000;

pub const PYTH_RECEIVER_PROGRAM_ID: Pubkey =
    Pubkey::from_str_const("rec5EKMGg6MxZYaMdyBfgwp4d5rB9T1VQH5pJv5LtFJ");
