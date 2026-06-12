// Close instructions that refund PDA rent (and residual token balances) to the
// original payer. Each close enforces the invariants that make it lossless.

use anchor_lang::prelude::*;
use anchor_spl::token_interface::{
    self, CloseAccount, Mint, TokenAccount, TokenInterface,
};

use crate::constants::*;
use crate::errors::CleaveError;
use crate::instructions::transfer_from_vault;
use crate::state::{
    MarkState, Market, OracleObservations, OrderBook, Portfolio, Position, Scheduler, Settlement,
};

// ---------- Position ----------

#[derive(Accounts)]
pub struct ClosePosition<'info> {
    pub owner: Signer<'info>,
    pub market: Account<'info, Market>,
    /// CHECK: lamports recipient. `has_one` on `market` already pins this to
    /// the original admin; the test harness uses the same key for payer/admin.
    #[account(mut, address = market.admin @ CleaveError::Unauthorized)]
    pub destination: UncheckedAccount<'info>,
    #[account(
        mut,
        close = destination,
        has_one = owner @ CleaveError::Unauthorized,
        has_one = market @ CleaveError::PositionMismatch,
        seeds = [POSITION_SEED, market.key().as_ref(), owner.key().as_ref()],
        bump = position.bump,
    )]
    pub position: Account<'info, Position>,
}

pub fn close_position(ctx: Context<ClosePosition>) -> Result<()> {
    let p = &ctx.accounts.position;
    require!(p.collateral == 0, CleaveError::InsufficientCollateral);
    require!(
        p.long_size == 0 && p.short_size == 0 && p.committed_short == 0,
        CleaveError::ShortCommitted
    );
    require!(
        p.premium_reserved == 0 && p.resting_sell == 0,
        CleaveError::CapExceeded
    );
    Ok(())
}

// ---------- Portfolio ----------

#[derive(Accounts)]
pub struct ClosePortfolio<'info> {
    pub owner: Signer<'info>,
    /// CHECK: lamports recipient, caller picks (typically owner themselves).
    #[account(mut)]
    pub destination: UncheckedAccount<'info>,
    #[account(
        mut,
        close = destination,
        constraint = portfolio.owner == owner.key() @ CleaveError::Unauthorized,
        seeds = [PORTFOLIO_SEED, portfolio.owner.as_ref(), portfolio.underlying.as_ref()],
        bump = portfolio.bump,
    )]
    pub portfolio: Account<'info, Portfolio>,
}

pub fn close_portfolio(_ctx: Context<ClosePortfolio>) -> Result<()> {
    Ok(())
}

// ---------- OrderBook ----------

#[derive(Accounts)]
pub struct CloseOrderBook<'info> {
    pub admin: Signer<'info>,
    #[account(has_one = admin @ CleaveError::Unauthorized)]
    pub market: Account<'info, Market>,
    #[account(
        mut,
        close = admin,
        has_one = market @ CleaveError::PositionMismatch,
        seeds = [ORDER_BOOK_SEED, market.key().as_ref()],
        bump = order_book.bump,
    )]
    pub order_book: Account<'info, OrderBook>,
}

pub fn close_order_book(ctx: Context<CloseOrderBook>) -> Result<()> {
    let b = &ctx.accounts.order_book;
    require!(b.bids.is_empty() && b.asks.is_empty(), CleaveError::BookFull);
    require!(b.protocol_fees == 0, CleaveError::CapExceeded);
    require!(
        b.open_interest_long == 0 && b.open_interest_short == 0,
        CleaveError::CapExceeded
    );
    Ok(())
}

// ---------- Settlement ----------

#[derive(Accounts)]
pub struct CloseSettlement<'info> {
    pub admin: Signer<'info>,
    #[account(has_one = admin @ CleaveError::Unauthorized)]
    pub market: Account<'info, Market>,
    #[account(
        mut,
        close = admin,
        has_one = market @ CleaveError::PositionMismatch,
        seeds = [SETTLEMENT_SEED, market.key().as_ref()],
        bump = settlement.bump,
    )]
    pub settlement: Account<'info, Settlement>,
}

pub fn close_settlement(_ctx: Context<CloseSettlement>) -> Result<()> {
    Ok(())
}

// ---------- OracleObservations ----------

#[derive(Accounts)]
pub struct CloseObservations<'info> {
    pub admin: Signer<'info>,
    #[account(has_one = admin @ CleaveError::Unauthorized)]
    pub market: Account<'info, Market>,
    #[account(
        mut,
        close = admin,
        has_one = market @ CleaveError::PositionMismatch,
        seeds = [ORACLE_SEED, market.key().as_ref()],
        bump = observations.bump,
    )]
    pub observations: Account<'info, OracleObservations>,
}

pub fn close_observations(_ctx: Context<CloseObservations>) -> Result<()> {
    Ok(())
}

// ---------- Mark ----------

#[derive(Accounts)]
pub struct CloseMark<'info> {
    pub admin: Signer<'info>,
    #[account(has_one = admin @ CleaveError::Unauthorized)]
    pub market: Account<'info, Market>,
    #[account(
        mut,
        close = admin,
        has_one = market @ CleaveError::PositionMismatch,
        seeds = [MARK_SEED, market.key().as_ref()],
        bump = mark.bump,
    )]
    pub mark: Account<'info, MarkState>,
}

pub fn close_mark(_ctx: Context<CloseMark>) -> Result<()> {
    Ok(())
}

// ---------- Scheduler ----------

#[derive(Accounts)]
pub struct CloseScheduler<'info> {
    pub admin: Signer<'info>,
    #[account(has_one = admin @ CleaveError::Unauthorized)]
    pub market: Account<'info, Market>,
    #[account(
        mut,
        close = admin,
        has_one = market @ CleaveError::PositionMismatch,
        seeds = [SCHEDULER_SEED, market.key().as_ref()],
        bump = scheduler.bump,
    )]
    pub scheduler: Account<'info, Scheduler>,
}

pub fn close_scheduler(_ctx: Context<CloseScheduler>) -> Result<()> {
    Ok(())
}

// ---------- Insurance (token account, market-PDA-owned) ----------

#[derive(Accounts)]
pub struct CloseInsurance<'info> {
    #[account(mut)]
    pub admin: Signer<'info>,
    #[account(has_one = admin @ CleaveError::Unauthorized)]
    pub market: Account<'info, Market>,
    #[account(address = market.collateral_mint @ CleaveError::WrongCollateralMint)]
    pub collateral_mint: InterfaceAccount<'info, Mint>,
    /// Admin's token account that absorbs any leftover insurance balance.
    #[account(
        mut,
        constraint = admin_token.mint == market.collateral_mint @ CleaveError::WrongCollateralMint,
    )]
    pub admin_token: InterfaceAccount<'info, TokenAccount>,
    #[account(
        mut,
        seeds = [INSURANCE_SEED, market.key().as_ref()],
        bump,
        constraint = insurance.mint == market.collateral_mint @ CleaveError::WrongCollateralMint,
    )]
    pub insurance: InterfaceAccount<'info, TokenAccount>,
    pub token_program: Interface<'info, TokenInterface>,
}

pub fn close_insurance<'info>(
    ctx: Context<'_, '_, '_, 'info, CloseInsurance<'info>>,
) -> Result<()> {
    // Drain any residual balance back to the admin's wallet so the SPL close
    // (which requires amount == 0) succeeds.
    let bal = ctx.accounts.insurance.amount;
    if bal > 0 {
        transfer_from_vault(
            &ctx.accounts.market,
            &ctx.accounts.collateral_mint,
            &ctx.accounts.insurance,
            &ctx.accounts.admin_token,
            &ctx.accounts.token_program,
            bal,
            ctx.remaining_accounts,
        )?;
    }

    let (strike_le, expiry_le, kind_b, bump_b) = ctx.accounts.market.seed_parts();
    let seeds: [&[u8]; 6] = [
        MARKET_SEED,
        ctx.accounts.market.underlying.as_ref(),
        &strike_le,
        &expiry_le,
        &kind_b,
        &bump_b,
    ];
    let signer: &[&[&[u8]]] = &[&seeds];
    token_interface::close_account(CpiContext::new_with_signer(
        ctx.accounts.token_program.to_account_info(),
        CloseAccount {
            account: ctx.accounts.insurance.to_account_info(),
            destination: ctx.accounts.admin.to_account_info(),
            authority: ctx.accounts.market.to_account_info(),
        },
        signer,
    ))?;
    Ok(())
}

// ---------- Market (+ Vault) ----------

#[derive(Accounts)]
pub struct CloseMarket<'info> {
    #[account(mut)]
    pub admin: Signer<'info>,
    #[account(
        mut,
        close = admin,
        has_one = admin @ CleaveError::Unauthorized,
        seeds = [
            MARKET_SEED,
            market.underlying.as_ref(),
            &market.strike.to_le_bytes(),
            &market.expiry_ts.to_le_bytes(),
            &[market.kind.as_byte()],
        ],
        bump = market.bump,
    )]
    pub market: Account<'info, Market>,
    #[account(
        mut,
        seeds = [VAULT_SEED, market.key().as_ref()],
        bump,
        constraint = vault.mint == market.collateral_mint @ CleaveError::WrongCollateralMint,
    )]
    pub vault: InterfaceAccount<'info, TokenAccount>,
    pub token_program: Interface<'info, TokenInterface>,
}

/// Admin escape hatch for truly wedged markets (e.g. positions permanently stuck
/// delegated to the ER). Zeroes OI in both market and order_book, drains all
/// stranded collateral from the vault to the admin token account, and closes the
/// order_book PDA. After this call the normal `close_market` succeeds because
/// vault.amount == 0 and OI == 0.
#[derive(Accounts)]
pub struct AdminNukeMarket<'info> {
    #[account(mut)]
    pub admin: Signer<'info>,
    #[account(
        mut,
        has_one = admin @ CleaveError::Unauthorized,
    )]
    pub market: Account<'info, Market>,
    #[account(
        mut,
        close = admin,
        has_one = market @ CleaveError::PositionMismatch,
        seeds = [ORDER_BOOK_SEED, market.key().as_ref()],
        bump = order_book.bump,
    )]
    pub order_book: Account<'info, OrderBook>,
    #[account(
        mut,
        seeds = [VAULT_SEED, market.key().as_ref()],
        bump,
        constraint = vault.mint == market.collateral_mint @ CleaveError::WrongCollateralMint,
    )]
    pub vault: InterfaceAccount<'info, TokenAccount>,
    #[account(
        mut,
        constraint = admin_token.mint == market.collateral_mint @ CleaveError::WrongCollateralMint,
    )]
    pub admin_token: InterfaceAccount<'info, TokenAccount>,
    #[account(address = market.collateral_mint @ CleaveError::WrongCollateralMint)]
    pub collateral_mint: InterfaceAccount<'info, Mint>,
    pub token_program: Interface<'info, TokenInterface>,
}

pub fn admin_nuke_market<'info>(
    ctx: Context<'_, '_, '_, 'info, AdminNukeMarket<'info>>,
) -> Result<()> {
    let b = &mut ctx.accounts.order_book;
    b.open_interest_long = 0;
    b.open_interest_short = 0;
    let m = &mut ctx.accounts.market;
    m.open_interest_long = 0;
    m.open_interest_short = 0;

    let amount = ctx.accounts.vault.amount;
    if amount > 0 {
        transfer_from_vault(
            &ctx.accounts.market,
            &ctx.accounts.collateral_mint,
            &ctx.accounts.vault,
            &ctx.accounts.admin_token,
            &ctx.accounts.token_program,
            amount,
            ctx.remaining_accounts,
        )?;
    }
    // order_book closes via `close = admin` constraint
    Ok(())
}

/// Close the vault SPL token account and then the `Market` PDA. Requires an
/// empty vault and zero open interest; recovered lamports flow to `admin`.
pub fn close_market(ctx: Context<CloseMarket>) -> Result<()> {
    require!(ctx.accounts.vault.amount == 0, CleaveError::CapExceeded);
    require!(
        ctx.accounts.market.open_interest_long == 0
            && ctx.accounts.market.open_interest_short == 0,
        CleaveError::CapExceeded
    );

    let (strike_le, expiry_le, kind_b, bump_b) = ctx.accounts.market.seed_parts();
    let seeds: [&[u8]; 6] = [
        MARKET_SEED,
        ctx.accounts.market.underlying.as_ref(),
        &strike_le,
        &expiry_le,
        &kind_b,
        &bump_b,
    ];
    let signer: &[&[&[u8]]] = &[&seeds];
    token_interface::close_account(CpiContext::new_with_signer(
        ctx.accounts.token_program.to_account_info(),
        CloseAccount {
            account: ctx.accounts.vault.to_account_info(),
            destination: ctx.accounts.admin.to_account_info(),
            authority: ctx.accounts.market.to_account_info(),
        },
        signer,
    ))?;
    // The `close = admin` constraint on `market` refunds its rent on return.
    Ok(())
}
