//! Program-wide error codes.
//! One flat enum keeps the IDL (and the generated SDK error map) simple.

use anchor_lang::prelude::*;

#[error_code]
pub enum CleaveError {
    #[msg("Signer is not the authorized party")]
    Unauthorized,
    #[msg("Market is paused")]
    MarketPaused,
    #[msg("Market has expired")]
    MarketExpired,
    #[msg("Market has not expired yet")]
    MarketNotExpired,
    #[msg("Market is already settled")]
    AlreadySettled,
    #[msg("Market is not settled")]
    NotSettled,
    #[msg("Insufficient free collateral")]
    InsufficientCollateral,
    #[msg("Operation exceeds a configured cap")]
    CapExceeded,
    #[msg("Order book is delegated to the ephemeral rollup")]
    OrderBookDelegated,
    #[msg("Order book is not delegated")]
    OrderBookNotDelegated,
    #[msg("Oracle price is too stale for the settlement window")]
    OracleTooStale,
    #[msg("Oracle confidence interval is too wide")]
    OracleConfidenceTooLow,
    #[msg("Token account mint does not match the market collateral mint")]
    WrongCollateralMint,
    #[msg("Amount must be non-zero")]
    ZeroAmount,
    #[msg("Price must be non-zero")]
    ZeroPrice,
    #[msg("Strike must be greater than zero")]
    InvalidStrike,
    #[msg("Contract size must be greater than zero")]
    InvalidContractSize,
    #[msg("Expiry is too soon or in the past")]
    InvalidExpiry,
    #[msg("Order book side is full")]
    BookFull,
    #[msg("Order not found")]
    OrderNotFound,
    #[msg("Caller does not own this order")]
    NotOrderOwner,
    #[msg("Not enough uncommitted short capacity to cover the sell")]
    InsufficientShortCapacity,
    #[msg("Cannot close a short that has already been matched against a long")]
    ShortCommitted,
    #[msg("Arithmetic overflow")]
    MathOverflow,
    #[msg("Oracle account is not owned by the Pyth receiver program")]
    InvalidOracleOwner,
    #[msg("Oracle feed id does not match the market configuration")]
    WrongOracleFeed,
    #[msg("Account passed for a position does not match its (market, owner)")]
    PositionMismatch,
    #[msg("Fee basis points out of range (max 10000)")]
    InvalidFeeBps,
    #[msg("Position is above maintenance margin; not liquidatable")]
    NotLiquidatable,
    #[msg("Order book commit is too stale; commit to the base layer first")]
    CommitLagExceeded,
    #[msg("No resting liquidity to fill the market order")]
    NoLiquidity,
    #[msg("Fill price is worse than the market order's slippage bound")]
    SlippageExceeded,
    #[msg("A resting order's maker position account was not supplied")]
    MissingMakerAccount,
    #[msg("Market order would match against the taker's own resting order")]
    SelfTrade,
    #[msg("Order type is not valid for this instruction")]
    InvalidOrderType,
    #[msg("No scheduled crank task is due yet")]
    NothingDue,
}
