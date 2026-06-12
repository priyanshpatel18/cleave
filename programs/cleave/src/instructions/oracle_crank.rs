use anchor_lang::prelude::*;

use crate::constants::*;
use crate::errors::CleaveError;
use crate::oracle::read_price;
use crate::state::{Market, Obs, OracleObservations};

#[derive(Accounts)]
pub struct InitializeOracle<'info> {
    #[account(mut)]
    pub admin: Signer<'info>,
    #[account(has_one = admin @ CleaveError::Unauthorized)]
    pub market: Account<'info, Market>,
    #[account(
        init,
        payer = admin,
        space = OracleObservations::SIZE,
        seeds = [ORACLE_SEED, market.key().as_ref()],
        bump,
    )]
    pub observations: Account<'info, OracleObservations>,
    pub system_program: Program<'info, System>,
}

pub fn initialize_oracle(ctx: Context<InitializeOracle>) -> Result<()> {
    let o = &mut ctx.accounts.observations;
    o.market = ctx.accounts.market.key();
    o.head = 0;
    o.last_publish_time = 0;
    o.bump = ctx.bumps.observations;
    o.samples = Vec::new();
    Ok(())
}

#[derive(Accounts)]
pub struct RecordOracleSample<'info> {
    pub cranker: Signer<'info>,
    pub market: Account<'info, Market>,
    /// CHECK: validated by `read_price` (owner/feed) and the address constraint.
    #[account(address = market.oracle @ CleaveError::WrongOracleFeed)]
    pub oracle: UncheckedAccount<'info>,
    #[account(
        mut,
        has_one = market @ CleaveError::PositionMismatch,
        seeds = [ORACLE_SEED, market.key().as_ref()],
        bump = observations.bump,
    )]
    pub observations: Account<'info, OracleObservations>,
}

pub fn record_oracle_sample(ctx: Context<RecordOracleSample>) -> Result<()> {
    let p = read_price(
        &ctx.accounts.oracle.to_account_info(),
        &ctx.accounts.market.oracle_feed_id,
    )?;
    let o = &mut ctx.accounts.observations;
    // Dedupe: only record strictly newer publish times. Cranking faster than
    // Pyth updates is a harmless no-op.
    if p.publish_time > o.last_publish_time {
        o.record(Obs {
            price: p.price,
            conf: p.conf,
            publish_time: p.publish_time,
        });
    }
    Ok(())
}
