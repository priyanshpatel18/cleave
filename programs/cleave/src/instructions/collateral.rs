use anchor_lang::prelude::*;
use anchor_spl::token_interface::{self, Mint, TokenAccount, TokenInterface, TransferChecked};

use crate::constants::*;
use crate::errors::CleaveError;
use crate::instructions::transfer_from_vault;
use crate::state::{Market, Position};

#[derive(Accounts)]
pub struct InitializePosition<'info> {
    #[account(mut)]
    pub owner: Signer<'info>,
    pub market: Account<'info, Market>,
    #[account(
        init,
        payer = owner,
        space = Position::SIZE,
        seeds = [POSITION_SEED, market.key().as_ref(), owner.key().as_ref()],
        bump,
    )]
    pub position: Account<'info, Position>,
    pub system_program: Program<'info, System>,
}

pub fn initialize_position(ctx: Context<InitializePosition>) -> Result<()> {
    let p = &mut ctx.accounts.position;
    p.market = ctx.accounts.market.key();
    p.owner = ctx.accounts.owner.key();
    p.collateral = 0;
    p.locked = 0;
    p.premium_reserved = 0;
    p.resting_sell = 0;
    p.long_size = 0;
    p.short_size = 0;
    p.committed_short = 0;
    p.is_margin = false;
    p.bump = ctx.bumps.position;
    Ok(())
}

#[derive(Accounts)]
pub struct Deposit<'info> {
    pub owner: Signer<'info>,
    pub market: Account<'info, Market>,
    #[account(
        mut,
        has_one = owner @ CleaveError::Unauthorized,
        has_one = market @ CleaveError::PositionMismatch,
        seeds = [POSITION_SEED, market.key().as_ref(), owner.key().as_ref()],
        bump = position.bump,
    )]
    pub position: Account<'info, Position>,
    #[account(address = market.collateral_mint @ CleaveError::WrongCollateralMint)]
    pub collateral_mint: InterfaceAccount<'info, Mint>,
    #[account(
        mut,
        constraint = owner_token.mint == market.collateral_mint @ CleaveError::WrongCollateralMint,
    )]
    pub owner_token: InterfaceAccount<'info, TokenAccount>,
    #[account(
        mut,
        seeds = [VAULT_SEED, market.key().as_ref()],
        bump,
        constraint = vault.mint == market.collateral_mint @ CleaveError::WrongCollateralMint,
    )]
    pub vault: InterfaceAccount<'info, TokenAccount>,
    pub token_program: Interface<'info, TokenInterface>,
}

pub fn deposit<'info>(ctx: Context<'_, '_, '_, 'info, Deposit<'info>>, amount: u64) -> Result<()> {
    require!(amount > 0, CleaveError::ZeroAmount);
    token_interface::transfer_checked(
        CpiContext::new(
            ctx.accounts.token_program.to_account_info(),
            TransferChecked {
                from: ctx.accounts.owner_token.to_account_info(),
                mint: ctx.accounts.collateral_mint.to_account_info(),
                to: ctx.accounts.vault.to_account_info(),
                authority: ctx.accounts.owner.to_account_info(),
            },
        )
        .with_remaining_accounts(ctx.remaining_accounts.to_vec()),
        amount,
        ctx.accounts.collateral_mint.decimals,
    )?;
    let p = &mut ctx.accounts.position;
    p.collateral = p.collateral.checked_add(amount).ok_or(CleaveError::MathOverflow)?;
    Ok(())
}

#[derive(Accounts)]
pub struct Withdraw<'info> {
    pub owner: Signer<'info>,
    pub market: Account<'info, Market>,
    #[account(
        mut,
        has_one = owner @ CleaveError::Unauthorized,
        has_one = market @ CleaveError::PositionMismatch,
        seeds = [POSITION_SEED, market.key().as_ref(), owner.key().as_ref()],
        bump = position.bump,
    )]
    pub position: Account<'info, Position>,
    #[account(address = market.collateral_mint @ CleaveError::WrongCollateralMint)]
    pub collateral_mint: InterfaceAccount<'info, Mint>,
    #[account(
        mut,
        constraint = owner_token.mint == market.collateral_mint @ CleaveError::WrongCollateralMint,
    )]
    pub owner_token: InterfaceAccount<'info, TokenAccount>,
    #[account(
        mut,
        seeds = [VAULT_SEED, market.key().as_ref()],
        bump,
        constraint = vault.mint == market.collateral_mint @ CleaveError::WrongCollateralMint,
    )]
    pub vault: InterfaceAccount<'info, TokenAccount>,
    pub token_program: Interface<'info, TokenInterface>,
}

pub fn withdraw<'info>(ctx: Context<'_, '_, '_, 'info, Withdraw<'info>>, amount: u64) -> Result<()> {
    require!(amount > 0, CleaveError::ZeroAmount);
    require!(
        ctx.accounts.position.free() >= amount,
        CleaveError::InsufficientCollateral
    );
    transfer_from_vault(
        &ctx.accounts.market,
        &ctx.accounts.collateral_mint,
        &ctx.accounts.vault,
        &ctx.accounts.owner_token,
        &ctx.accounts.token_program,
        amount,
        ctx.remaining_accounts,
    )?;
    let p = &mut ctx.accounts.position;
    p.collateral = p.collateral.checked_sub(amount).ok_or(CleaveError::MathOverflow)?;
    Ok(())
}

#[derive(Accounts)]
pub struct WritePosition<'info> {
    pub owner: Signer<'info>,
    pub market: Account<'info, Market>,
    #[account(
        mut,
        has_one = owner @ CleaveError::Unauthorized,
        has_one = market @ CleaveError::PositionMismatch,
    )]
    pub position: Account<'info, Position>,
}

pub fn write(ctx: Context<WritePosition>, amount: u64) -> Result<()> {
    let market = &ctx.accounts.market;
    require!(!market.paused, CleaveError::MarketPaused);
    require!(
        !market.is_expired(Clock::get()?.unix_timestamp),
        CleaveError::MarketExpired
    );
    require!(amount > 0, CleaveError::ZeroAmount);
    let needed = market.collateral_for(amount)?;
    let p = &mut ctx.accounts.position;
    require!(p.free() >= needed, CleaveError::InsufficientCollateral);
    p.locked = p.locked.checked_add(needed).ok_or(CleaveError::MathOverflow)?;
    p.short_size = p.short_size.checked_add(amount).ok_or(CleaveError::MathOverflow)?;
    Ok(())
}

pub fn close_write(ctx: Context<WritePosition>, amount: u64) -> Result<()> {
    let market = &ctx.accounts.market;
    require!(!market.paused, CleaveError::MarketPaused);
    require!(
        !market.is_expired(Clock::get()?.unix_timestamp),
        CleaveError::MarketExpired
    );
    require!(amount > 0, CleaveError::ZeroAmount);
    let p = &mut ctx.accounts.position;
    require!(p.sellable_short() >= amount, CleaveError::ShortCommitted);
    let release = market.collateral_for(amount)?;
    p.short_size = p.short_size.checked_sub(amount).ok_or(CleaveError::MathOverflow)?;
    p.locked = p.locked.checked_sub(release).ok_or(CleaveError::MathOverflow)?;
    Ok(())
}
