use anchor_lang::prelude::*;

use crate::constants::{COLLATERAL_DECIMALS, PYTH_RECEIVER_PROGRAM_ID};
use crate::errors::CleaveError;

#[derive(AnchorDeserialize, Clone)]
pub enum VerificationLevel {
    Partial { num_signatures: u8 },
    Full,
}

#[derive(AnchorDeserialize, Clone)]
pub struct PriceFeedMessage {
    pub feed_id: [u8; 32],
    pub price: i64,
    pub conf: u64,
    pub exponent: i32,
    pub publish_time: i64,
    pub prev_publish_time: i64,
    pub ema_price: i64,
    pub ema_conf: u64,
}

#[derive(AnchorDeserialize, Clone)]
pub struct PriceUpdateV2 {
    pub write_authority: Pubkey,
    pub verification_level: VerificationLevel,
    pub price_message: PriceFeedMessage,
    pub posted_slot: u64,
}

fn scale_to_micro(value: i64, exponent: i32) -> Result<u64> {
    let v = value as i128;
    let target = COLLATERAL_DECIMALS + exponent;
    let out = if target >= 0 {
        v.checked_mul(10i128.pow(target as u32))
            .ok_or(CleaveError::MathOverflow)?
    } else {
        v / 10i128.pow((-target) as u32)
    };
    u64::try_from(out).map_err(|_| CleaveError::MathOverflow.into())
}

/// A Pyth pull observation in collateral base units (micro-USDC).
pub struct OraclePrice {
    pub price: u64,
    pub conf: u64,
    pub publish_time: i64,
}

/// Reads + validates the Pyth pull `PriceUpdateV2` (owner, feed, positive
/// price), scaled to micro-USDC. Freshness/window checks are the caller's job.
pub fn read_price(oracle_ai: &AccountInfo, expected_feed: &[u8; 32]) -> Result<OraclePrice> {
    require_keys_eq!(
        *oracle_ai.owner,
        PYTH_RECEIVER_PROGRAM_ID,
        CleaveError::InvalidOracleOwner
    );
    let data = oracle_ai.try_borrow_data()?;
    require!(data.len() > 8, CleaveError::OracleTooStale);
    let update = PriceUpdateV2::deserialize(&mut &data[8..])
        .map_err(|_| error!(CleaveError::OracleTooStale))?;
    let msg = update.price_message;
    require!(&msg.feed_id == expected_feed, CleaveError::WrongOracleFeed);
    require!(msg.price > 0, CleaveError::OracleTooStale);
    Ok(OraclePrice {
        price: scale_to_micro(msg.price, msg.exponent)?,
        conf: scale_to_micro(msg.conf as i64, msg.exponent)?,
        publish_time: msg.publish_time,
    })
}
