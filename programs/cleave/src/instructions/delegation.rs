use anchor_lang::prelude::*;
use ephemeral_rollups_sdk::anchor::{commit, delegate};
use ephemeral_rollups_sdk::cpi::DelegateConfig;
use ephemeral_rollups_sdk::ephem::{commit_accounts, commit_and_undelegate_accounts};

use crate::constants::{MARK_SEED, ORDER_BOOK_SEED, POSITION_SEED};
use crate::errors::CleaveError;
use crate::state::{MarkState, Market, OrderBook, Position};

#[delegate]
#[derive(Accounts)]
pub struct DelegateBook<'info> {
    #[account(mut)]
    pub admin: Signer<'info>,
    #[account(has_one = admin @ CleaveError::Unauthorized)]
    pub market: Account<'info, Market>,
    /// CHECK: order book PDA delegated to the ER.
    #[account(mut, del, seeds = [ORDER_BOOK_SEED, market.key().as_ref()], bump)]
    pub order_book: AccountInfo<'info>,
}

pub fn delegate_book(ctx: Context<DelegateBook>) -> Result<()> {
    let market_key = ctx.accounts.market.key();
    ctx.accounts.delegate_order_book(
        &ctx.accounts.admin,
        &[ORDER_BOOK_SEED, market_key.as_ref()],
        DelegateConfig::default(),
    )?;
    Ok(())
}

#[delegate]
#[derive(Accounts)]
pub struct DelegatePosition<'info> {
    #[account(mut)]
    pub owner: Signer<'info>,
    pub market: Account<'info, Market>,
    /// CHECK: position PDA delegated to the ER.
    #[account(mut, del, seeds = [POSITION_SEED, market.key().as_ref(), owner.key().as_ref()], bump)]
    pub position: AccountInfo<'info>,
}

pub fn delegate_position(ctx: Context<DelegatePosition>) -> Result<()> {
    let market_key = ctx.accounts.market.key();
    let owner_key = ctx.accounts.owner.key();
    ctx.accounts.delegate_position(
        &ctx.accounts.owner,
        &[POSITION_SEED, market_key.as_ref(), owner_key.as_ref()],
        DelegateConfig::default(),
    )?;
    Ok(())
}

#[delegate]
#[derive(Accounts)]
pub struct DelegateMark<'info> {
    #[account(mut)]
    pub admin: Signer<'info>,
    #[account(has_one = admin @ CleaveError::Unauthorized)]
    pub market: Account<'info, Market>,
    /// CHECK: mark state PDA delegated to the ER.
    #[account(mut, del, seeds = [MARK_SEED, market.key().as_ref()], bump)]
    pub mark: AccountInfo<'info>,
}

pub fn delegate_mark(ctx: Context<DelegateMark>) -> Result<()> {
    let market_key = ctx.accounts.market.key();
    ctx.accounts.delegate_mark(
        &ctx.accounts.admin,
        &[MARK_SEED, market_key.as_ref()],
        DelegateConfig::default(),
    )?;
    Ok(())
}

#[commit]
#[derive(Accounts)]
pub struct CommitMark<'info> {
    #[account(mut)]
    pub payer: Signer<'info>,
    #[account(mut, seeds = [MARK_SEED, mark.market.as_ref()], bump = mark.bump)]
    pub mark: Account<'info, MarkState>,
}

/// Checkpoint the ER-recomputed mark + greeks back to the base layer without
/// undelegating, keeping the hot path live for base-layer readers.
pub fn commit_mark(ctx: Context<CommitMark>) -> Result<()> {
    commit_accounts(
        &ctx.accounts.payer,
        vec![&ctx.accounts.mark.to_account_info()],
        &ctx.accounts.magic_context,
        &ctx.accounts.magic_program,
    )?;
    Ok(())
}

#[commit]
#[derive(Accounts)]
pub struct UndelegateMark<'info> {
    #[account(mut)]
    pub payer: Signer<'info>,
    #[account(mut, seeds = [MARK_SEED, mark.market.as_ref()], bump = mark.bump)]
    pub mark: Account<'info, MarkState>,
}

pub fn undelegate_mark(ctx: Context<UndelegateMark>) -> Result<()> {
    commit_and_undelegate_accounts(
        &ctx.accounts.payer,
        vec![&ctx.accounts.mark.to_account_info()],
        &ctx.accounts.magic_context,
        &ctx.accounts.magic_program,
    )?;
    Ok(())
}

#[commit]
#[derive(Accounts)]
pub struct CommitBook<'info> {
    #[account(mut)]
    pub payer: Signer<'info>,
    #[account(mut, seeds = [ORDER_BOOK_SEED, order_book.market.as_ref()], bump = order_book.bump)]
    pub order_book: Account<'info, OrderBook>,
}

pub fn commit_book(ctx: Context<CommitBook>) -> Result<()> {
    {
        let clock = Clock::get()?;
        let book = &mut ctx.accounts.order_book;
        book.last_commit_slot = clock.slot;
        book.last_commit_ts = clock.unix_timestamp;
        book.fills_since_last_commit = 0;
        book.turnover_since_last_commit = 0;
    }
    commit_accounts(
        &ctx.accounts.payer,
        vec![&ctx.accounts.order_book.to_account_info()],
        &ctx.accounts.magic_context,
        &ctx.accounts.magic_program,
    )?;
    Ok(())
}

#[commit]
#[derive(Accounts)]
pub struct UndelegateBook<'info> {
    #[account(mut)]
    pub payer: Signer<'info>,
    #[account(mut, seeds = [ORDER_BOOK_SEED, order_book.market.as_ref()], bump = order_book.bump)]
    pub order_book: Account<'info, OrderBook>,
}

pub fn undelegate_book(ctx: Context<UndelegateBook>) -> Result<()> {
    commit_and_undelegate_accounts(
        &ctx.accounts.payer,
        vec![&ctx.accounts.order_book.to_account_info()],
        &ctx.accounts.magic_context,
        &ctx.accounts.magic_program,
    )?;
    Ok(())
}

#[commit]
#[derive(Accounts)]
pub struct CommitPosition<'info> {
    #[account(mut)]
    pub payer: Signer<'info>,
    #[account(mut)]
    pub position: Account<'info, Position>,
}

pub fn commit_position(ctx: Context<CommitPosition>) -> Result<()> {
    commit_accounts(
        &ctx.accounts.payer,
        vec![&ctx.accounts.position.to_account_info()],
        &ctx.accounts.magic_context,
        &ctx.accounts.magic_program,
    )?;
    Ok(())
}

#[commit]
#[derive(Accounts)]
pub struct UndelegatePosition<'info> {
    #[account(mut)]
    pub payer: Signer<'info>,
    #[account(mut)]
    pub position: Account<'info, Position>,
}

pub fn undelegate_position(ctx: Context<UndelegatePosition>) -> Result<()> {
    commit_and_undelegate_accounts(
        &ctx.accounts.payer,
        vec![&ctx.accounts.position.to_account_info()],
        &ctx.accounts.magic_context,
        &ctx.accounts.magic_program,
    )?;
    Ok(())
}
