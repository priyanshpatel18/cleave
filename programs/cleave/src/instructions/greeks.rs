use anchor_lang::prelude::*;

use crate::bs::{black_scholes, iv_bps_to_wad, micro_to_wad, wad_to_micro, years_wad};
use crate::constants::*;
use crate::errors::CleaveError;
use crate::state::{MarkState, Market};

#[derive(Accounts)]
pub struct InitializeMark<'info> {
    #[account(mut)]
    pub admin: Signer<'info>,
    #[account(has_one = admin @ CleaveError::Unauthorized)]
    pub market: Account<'info, Market>,
    #[account(
        init,
        payer = admin,
        space = MarkState::SIZE,
        seeds = [MARK_SEED, market.key().as_ref()],
        bump,
    )]
    pub mark: Account<'info, MarkState>,
    pub system_program: Program<'info, System>,
}

pub fn initialize_mark(ctx: Context<InitializeMark>) -> Result<()> {
    let m = &mut ctx.accounts.mark;
    m.market = ctx.accounts.market.key();
    m.spot = 0;
    m.iv_bps = 0;
    m.mark_price = 0;
    m.delta = 0;
    m.gamma = 0;
    m.vega = 0;
    m.theta = 0;
    m.last_update_slot = 0;
    m.bump = ctx.bumps.mark;
    Ok(())
}

#[derive(Accounts)]
pub struct UpdateGreeks<'info> {
    pub cranker: Signer<'info>,
    pub market: Account<'info, Market>,
    #[account(
        mut,
        has_one = market @ CleaveError::PositionMismatch,
        seeds = [MARK_SEED, market.key().as_ref()],
        bump = mark.bump,
    )]
    pub mark: Account<'info, MarkState>,
}

/// Recompute Black-Scholes mark + greeks into `mark` from a spot and IV.
/// Self-contained (no external reads) so it runs on the ER.
pub(crate) fn recompute_mark(
    market: &Market,
    mark: &mut MarkState,
    spot: u64,
    iv_bps: u32,
    slot: u64,
    now: i64,
) -> Result<()> {
    require!(spot > 0, CleaveError::ZeroAmount);
    let t = years_wad(market.expiry_ts - now);
    let g = black_scholes(
        micro_to_wad(spot),
        micro_to_wad(market.strike),
        t,
        iv_bps_to_wad(iv_bps),
        market.kind,
    );
    mark.spot = spot;
    mark.iv_bps = iv_bps;
    mark.mark_price = wad_to_micro(g.price);
    mark.delta = g.delta;
    mark.gamma = g.gamma;
    mark.vega = g.vega;
    mark.theta = g.theta;
    mark.last_update_slot = slot;
    Ok(())
}

/// Recompute Black-Scholes mark + greeks from a crank-supplied spot and IV.
pub fn update_greeks(ctx: Context<UpdateGreeks>, spot: u64, iv_bps: u32) -> Result<()> {
    let clock = Clock::get()?;
    recompute_mark(
        &ctx.accounts.market,
        &mut ctx.accounts.mark,
        spot,
        iv_bps,
        clock.slot,
        clock.unix_timestamp,
    )
}
