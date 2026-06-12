use anchor_lang::prelude::*;
use anchor_spl::token_interface::{Mint, TokenAccount, TokenInterface};

use crate::constants::*;
use crate::errors::CleaveError;
use crate::instructions::transfer_from_vault;
use crate::state::{Market, OptionKind, OracleObservations, OrderBook, Position, Settlement};

fn intrinsic(kind: OptionKind, strike: u64, mark: u64) -> u64 {
    let raw = match kind {
        OptionKind::Call => mark.saturating_sub(strike),
        OptionKind::Put => strike.saturating_sub(mark),
    };
    raw.min(strike)
}

#[derive(Accounts)]
pub struct SettleExpiry<'info> {
    pub caller: Signer<'info>,
    #[account(mut)]
    pub market: Account<'info, Market>,
    #[account(
        mut,
        has_one = market @ CleaveError::PositionMismatch,
        seeds = [SETTLEMENT_SEED, market.key().as_ref()],
        bump = settlement.bump,
    )]
    pub settlement: Account<'info, Settlement>,
    #[account(
        has_one = market @ CleaveError::PositionMismatch,
        seeds = [ORDER_BOOK_SEED, market.key().as_ref()],
        bump = order_book.bump,
    )]
    pub order_book: Account<'info, OrderBook>,
    #[account(
        has_one = market @ CleaveError::PositionMismatch,
        seeds = [ORACLE_SEED, market.key().as_ref()],
        bump = observations.bump,
    )]
    pub observations: Account<'info, OracleObservations>,
}

pub fn settle_expiry(ctx: Context<SettleExpiry>) -> Result<()> {
    let now = Clock::get()?.unix_timestamp;
    let market = &mut ctx.accounts.market;
    require!(market.is_expired(now), CleaveError::MarketNotExpired);
    require!(!ctx.accounts.settlement.settled, CleaveError::AlreadySettled);

    // TWAP over recorded samples in [expiry - twap_window, expiry], dropping
    // any whose confidence is wider than oracle_max_confidence_bps of price.
    let lo = market.expiry_ts - market.twap_window;
    let hi = market.expiry_ts;
    let max_conf = market.oracle_max_confidence_bps as u128;
    let mut sum: u128 = 0;
    let mut n: u32 = 0;
    for s in ctx.accounts.observations.samples.iter() {
        if s.publish_time < lo || s.publish_time > hi {
            continue;
        }
        if (s.conf as u128) * 10_000u128 > (s.price as u128) * max_conf {
            continue;
        }
        sum += s.price as u128;
        n += 1;
    }
    require!(n >= MIN_TWAP_SAMPLES, CleaveError::OracleTooStale);
    let final_mark = (sum / n as u128) as u64;

    apply_settlement(
        market,
        &ctx.accounts.order_book,
        &mut ctx.accounts.settlement,
        final_mark,
        n as u16,
        now,
    )
}

/// Shared settle bookkeeping: derive the payout, snapshot the book's open
/// interest onto the market, and mark the settlement final.
fn apply_settlement(
    market: &mut Market,
    order_book: &OrderBook,
    settlement: &mut Settlement,
    final_mark: u64,
    twap_sample_count: u16,
    now: i64,
) -> Result<()> {
    let intr = intrinsic(market.kind, market.strike, final_mark);
    let payout_per_long = ((intr as u128)
        .checked_mul(market.contract_size as u128)
        .ok_or(CleaveError::MathOverflow)?
        / SCALE_UNIT as u128) as u64;

    market.open_interest_long = order_book.open_interest_long;
    market.open_interest_short = order_book.open_interest_short;

    settlement.final_mark = final_mark;
    settlement.payout_per_long = payout_per_long;
    settlement.twap_sample_count = twap_sample_count;
    settlement.settled = true;
    settlement.settled_ts = now;
    Ok(())
}

#[derive(Accounts)]
pub struct ForceSettle<'info> {
    pub admin: Signer<'info>,
    #[account(mut, has_one = admin @ CleaveError::Unauthorized)]
    pub market: Account<'info, Market>,
    #[account(
        mut,
        has_one = market @ CleaveError::PositionMismatch,
        seeds = [SETTLEMENT_SEED, market.key().as_ref()],
        bump = settlement.bump,
    )]
    pub settlement: Account<'info, Settlement>,
    #[account(
        has_one = market @ CleaveError::PositionMismatch,
        seeds = [ORDER_BOOK_SEED, market.key().as_ref()],
        bump = order_book.bump,
    )]
    pub order_book: Account<'info, OrderBook>,
}

/// Admin escape hatch: settle at an explicit price, bypassing the TWAP gate.
/// An unexpired market must be paused first; admin-trust (admin picks the price).
pub fn force_settle(ctx: Context<ForceSettle>, final_mark: u64) -> Result<()> {
    let now = Clock::get()?.unix_timestamp;
    let market = &mut ctx.accounts.market;
    require!(
        market.is_expired(now) || market.paused,
        CleaveError::MarketNotExpired
    );
    require!(!ctx.accounts.settlement.settled, CleaveError::AlreadySettled);
    require!(final_mark > 0, CleaveError::ZeroPrice);

    apply_settlement(
        market,
        &ctx.accounts.order_book,
        &mut ctx.accounts.settlement,
        final_mark,
        0,
        now,
    )
}

#[derive(Accounts)]
pub struct ExerciseLong<'info> {
    pub owner: Signer<'info>,
    #[account(mut)]
    pub market: Account<'info, Market>,
    #[account(
        mut,
        has_one = market @ CleaveError::PositionMismatch,
        seeds = [ORDER_BOOK_SEED, market.key().as_ref()],
        bump = order_book.bump,
    )]
    pub order_book: Box<Account<'info, OrderBook>>,
    #[account(
        has_one = market @ CleaveError::PositionMismatch,
        seeds = [SETTLEMENT_SEED, market.key().as_ref()],
        bump = settlement.bump,
        constraint = settlement.settled @ CleaveError::NotSettled,
    )]
    pub settlement: Box<Account<'info, Settlement>>,
    #[account(
        mut,
        has_one = owner @ CleaveError::Unauthorized,
        has_one = market @ CleaveError::PositionMismatch,
        seeds = [POSITION_SEED, market.key().as_ref(), owner.key().as_ref()],
        bump = position.bump,
    )]
    pub position: Box<Account<'info, Position>>,
    #[account(address = market.collateral_mint @ CleaveError::WrongCollateralMint)]
    pub collateral_mint: Box<InterfaceAccount<'info, Mint>>,
    #[account(
        mut,
        constraint = owner_token.mint == market.collateral_mint @ CleaveError::WrongCollateralMint,
    )]
    pub owner_token: Box<InterfaceAccount<'info, TokenAccount>>,
    #[account(
        mut,
        seeds = [VAULT_SEED, market.key().as_ref()],
        bump,
        constraint = vault.mint == market.collateral_mint @ CleaveError::WrongCollateralMint,
    )]
    pub vault: Box<InterfaceAccount<'info, TokenAccount>>,
    pub token_program: Interface<'info, TokenInterface>,
}

pub fn exercise_long<'info>(ctx: Context<'_, '_, '_, 'info, ExerciseLong<'info>>) -> Result<()> {
    let long = ctx.accounts.position.long_size;
    if long == 0 {
        return Ok(());
    }
    let payout = long
        .checked_mul(ctx.accounts.settlement.payout_per_long)
        .ok_or(CleaveError::MathOverflow)?;
    if payout > 0 {
        transfer_from_vault(
            &ctx.accounts.market,
            &ctx.accounts.collateral_mint,
            &ctx.accounts.vault,
            &ctx.accounts.owner_token,
            &ctx.accounts.token_program,
            payout,
            ctx.remaining_accounts,
        )?;
    }
    ctx.accounts.position.long_size = 0;

    // Retire this long's share of OI so book/market can become closable.
    // Saturating: pre-accounting positions may exceed what the counters carry.
    let b = &mut ctx.accounts.order_book;
    b.open_interest_long = b.open_interest_long.saturating_sub(long);
    let m = &mut ctx.accounts.market;
    m.open_interest_long = m.open_interest_long.saturating_sub(long);
    Ok(())
}

#[derive(Accounts)]
pub struct ReleaseCollateral<'info> {
    pub owner: Signer<'info>,
    #[account(mut)]
    pub market: Account<'info, Market>,
    #[account(
        mut,
        has_one = market @ CleaveError::PositionMismatch,
        seeds = [ORDER_BOOK_SEED, market.key().as_ref()],
        bump = order_book.bump,
    )]
    pub order_book: Box<Account<'info, OrderBook>>,
    #[account(
        has_one = market @ CleaveError::PositionMismatch,
        seeds = [SETTLEMENT_SEED, market.key().as_ref()],
        bump = settlement.bump,
        constraint = settlement.settled @ CleaveError::NotSettled,
    )]
    pub settlement: Box<Account<'info, Settlement>>,
    #[account(
        mut,
        has_one = owner @ CleaveError::Unauthorized,
        has_one = market @ CleaveError::PositionMismatch,
        seeds = [POSITION_SEED, market.key().as_ref(), owner.key().as_ref()],
        bump = position.bump,
    )]
    pub position: Box<Account<'info, Position>>,
    #[account(address = market.collateral_mint @ CleaveError::WrongCollateralMint)]
    pub collateral_mint: Box<InterfaceAccount<'info, Mint>>,
    #[account(
        mut,
        constraint = owner_token.mint == market.collateral_mint @ CleaveError::WrongCollateralMint,
    )]
    pub owner_token: Box<InterfaceAccount<'info, TokenAccount>>,
    #[account(
        mut,
        seeds = [VAULT_SEED, market.key().as_ref()],
        bump,
        constraint = vault.mint == market.collateral_mint @ CleaveError::WrongCollateralMint,
    )]
    pub vault: Box<InterfaceAccount<'info, TokenAccount>>,
    pub token_program: Interface<'info, TokenInterface>,
}

pub fn release_collateral<'info>(ctx: Context<'_, '_, '_, 'info, ReleaseCollateral<'info>>) -> Result<()> {
    let p = &ctx.accounts.position;
    require!(p.short_size > 0, CleaveError::ZeroAmount);
    let liability = p
        .committed_short
        .checked_mul(ctx.accounts.settlement.payout_per_long)
        .ok_or(CleaveError::MathOverflow)?;
    let to_writer = p
        .collateral
        .checked_sub(liability)
        .ok_or(CleaveError::MathOverflow)?;
    if to_writer > 0 {
        transfer_from_vault(
            &ctx.accounts.market,
            &ctx.accounts.collateral_mint,
            &ctx.accounts.vault,
            &ctx.accounts.owner_token,
            &ctx.accounts.token_program,
            to_writer,
            ctx.remaining_accounts,
        )?;
    }
    let p = &mut ctx.accounts.position;
    // OI counts MATCHED contracts (incremented per fill), so the writer's
    // share is committed_short, not their total written short_size.
    let committed = p.committed_short;
    p.collateral = 0;
    p.locked = 0;
    p.short_size = 0;
    p.committed_short = 0;

    // Retire this writer's share of the aggregate open interest (see
    // exercise_long for why this is saturating).
    let b = &mut ctx.accounts.order_book;
    b.open_interest_short = b.open_interest_short.saturating_sub(committed);
    let m = &mut ctx.accounts.market;
    m.open_interest_short = m.open_interest_short.saturating_sub(committed);
    Ok(())
}
