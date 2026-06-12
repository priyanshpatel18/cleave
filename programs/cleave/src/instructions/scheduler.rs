use anchor_lang::prelude::*;

use crate::constants::*;
use crate::errors::CleaveError;
use crate::instructions::greeks::recompute_mark;
use crate::oracle::read_price;
use crate::state::{MarkState, Market, Obs, OracleObservations, Scheduler};

#[derive(Accounts)]
pub struct InitializeScheduler<'info> {
    #[account(mut)]
    pub admin: Signer<'info>,
    #[account(has_one = admin @ CleaveError::Unauthorized)]
    pub market: Account<'info, Market>,
    #[account(
        init,
        payer = admin,
        space = Scheduler::SIZE,
        seeds = [SCHEDULER_SEED, market.key().as_ref()],
        bump,
    )]
    pub scheduler: Account<'info, Scheduler>,
    pub system_program: Program<'info, System>,
}

pub fn initialize_scheduler(ctx: Context<InitializeScheduler>) -> Result<()> {
    let s = &mut ctx.accounts.scheduler;
    s.market = ctx.accounts.market.key();
    s.oracle_interval_secs = 0;
    s.greeks_interval_secs = 0;
    s.last_oracle_ts = 0;
    s.last_greeks_ts = 0;
    s.bump = ctx.bumps.scheduler;
    Ok(())
}

#[derive(Accounts)]
pub struct SetSchedule<'info> {
    pub admin: Signer<'info>,
    #[account(has_one = admin @ CleaveError::Unauthorized)]
    pub market: Account<'info, Market>,
    #[account(
        mut,
        has_one = market @ CleaveError::PositionMismatch,
        seeds = [SCHEDULER_SEED, market.key().as_ref()],
        bump = scheduler.bump,
    )]
    pub scheduler: Account<'info, Scheduler>,
}

pub fn set_schedule(
    ctx: Context<SetSchedule>,
    oracle_interval_secs: i64,
    greeks_interval_secs: i64,
) -> Result<()> {
    require!(oracle_interval_secs >= 0, CleaveError::InvalidExpiry);
    require!(greeks_interval_secs >= 0, CleaveError::InvalidExpiry);
    let s = &mut ctx.accounts.scheduler;
    s.oracle_interval_secs = oracle_interval_secs;
    s.greeks_interval_secs = greeks_interval_secs;
    Ok(())
}

#[derive(Accounts)]
pub struct CrankTick<'info> {
    /// Permissionless: anyone (a keeper or the ER auto-cranker) may tick.
    pub cranker: Signer<'info>,
    pub market: Account<'info, Market>,
    #[account(
        mut,
        has_one = market @ CleaveError::PositionMismatch,
        seeds = [SCHEDULER_SEED, market.key().as_ref()],
        bump = scheduler.bump,
    )]
    pub scheduler: Account<'info, Scheduler>,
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
    #[account(
        mut,
        has_one = market @ CleaveError::PositionMismatch,
        seeds = [MARK_SEED, market.key().as_ref()],
        bump = mark.bump,
    )]
    pub mark: Account<'info, MarkState>,
}

/// Run whichever scheduled tasks are due. Spot is read on-chain; IV must come
/// from the caller (off-chain surface). Reverts `NothingDue` when idle.
pub fn crank_tick(ctx: Context<CrankTick>, iv_bps: u32) -> Result<()> {
    let clock = Clock::get()?;
    let now = clock.unix_timestamp;

    let oracle_interval = ctx.accounts.scheduler.oracle_interval_secs;
    let greeks_interval = ctx.accounts.scheduler.greeks_interval_secs;
    let oracle_due = oracle_interval > 0
        && now.saturating_sub(ctx.accounts.scheduler.last_oracle_ts) >= oracle_interval;
    let greeks_due = greeks_interval > 0
        && now.saturating_sub(ctx.accounts.scheduler.last_greeks_ts) >= greeks_interval;
    require!(oracle_due || greeks_due, CleaveError::NothingDue);

    let price = read_price(
        &ctx.accounts.oracle.to_account_info(),
        &ctx.accounts.market.oracle_feed_id,
    )?;

    if oracle_due {
        let o = &mut ctx.accounts.observations;
        // Dedupe: only record strictly newer publish times (same as the manual crank).
        if price.publish_time > o.last_publish_time {
            o.record(Obs {
                price: price.price,
                conf: price.conf,
                publish_time: price.publish_time,
            });
        }
        ctx.accounts.scheduler.last_oracle_ts = now;
    }

    if greeks_due {
        require!(iv_bps > 0, CleaveError::ZeroAmount);
        recompute_mark(
            &ctx.accounts.market,
            &mut ctx.accounts.mark,
            price.price,
            iv_bps,
            clock.slot,
            now,
        )?;
        ctx.accounts.scheduler.last_greeks_ts = now;
    }

    Ok(())
}
