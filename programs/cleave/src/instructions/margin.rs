use anchor_lang::prelude::*;
use anchor_spl::token_interface::{self, Mint, TokenAccount, TokenInterface, TransferChecked};

use crate::bs::{bs_price, iv_bps_to_wad, micro_to_wad, wad_to_micro, years_wad};
use crate::constants::*;
use crate::errors::CleaveError;
use crate::instructions::transfer_from_vault;
use crate::state::{MarkState, Market, Position};

/// SPAN-lite maintenance margin (micro-USDC) for `qty` shorts: worst-case
/// buyback value under a ±shock spot move, priced with the current MarkState IV.
pub(crate) fn maintenance_margin(market: &Market, mark: &MarkState, qty: u64, now: i64) -> Result<u64> {
    if qty == 0 {
        return Ok(0);
    }
    let shock = market.liq_shock_bps as u128;
    let spot_up = (mark.spot as u128 * (10_000 + shock) / 10_000) as u64;
    let spot_dn = (mark.spot as u128 * (10_000 - shock) / 10_000) as u64;
    let t = years_wad(market.expiry_ts - now);
    let iv = iv_bps_to_wad(mark.iv_bps);
    let k = micro_to_wad(market.strike);
    let v_up = bs_price(micro_to_wad(spot_up), k, t, iv, market.kind);
    let v_dn = bs_price(micro_to_wad(spot_dn), k, t, iv, market.kind);
    let v = v_up.max(v_dn);
    // per-contract value scaled by contract_size, times qty.
    let per = (wad_to_micro(v) as u128)
        .checked_mul(market.contract_size as u128)
        .ok_or(CleaveError::MathOverflow)?
        / SCALE_UNIT as u128;
    u64::try_from(per * qty as u128).map_err(|_| CleaveError::MathOverflow.into())
}

#[derive(Accounts)]
pub struct WriteMargin<'info> {
    pub owner: Signer<'info>,
    pub market: Account<'info, Market>,
    #[account(
        has_one = market @ CleaveError::PositionMismatch,
        seeds = [MARK_SEED, market.key().as_ref()],
        bump = mark.bump,
    )]
    pub mark: Account<'info, MarkState>,
    #[account(
        mut,
        has_one = owner @ CleaveError::Unauthorized,
        has_one = market @ CleaveError::PositionMismatch,
    )]
    pub position: Account<'info, Position>,
}

/// Write a short backed only by SPAN-lite maintenance margin (leveraged).
/// Liquidatable if collateral later falls below maintenance.
pub fn write_margin(ctx: Context<WriteMargin>, amount: u64) -> Result<()> {
    let market = &ctx.accounts.market;
    require!(!market.paused, CleaveError::MarketPaused);
    let now = Clock::get()?.unix_timestamp;
    require!(!market.is_expired(now), CleaveError::MarketExpired);
    require!(amount > 0, CleaveError::ZeroAmount);

    let new_short = ctx.accounts.position.short_size + amount;
    let mm = maintenance_margin(market, &ctx.accounts.mark, new_short, now)?;
    let p = &mut ctx.accounts.position;
    // Lock up to maintenance margin for the full short (re-margin existing too).
    require!(p.collateral >= mm, CleaveError::InsufficientCollateral);
    p.locked = mm;
    p.short_size = new_short;
    p.is_margin = true;
    Ok(())
}

#[derive(Accounts)]
pub struct InitializeInsurance<'info> {
    #[account(mut)]
    pub admin: Signer<'info>,
    #[account(has_one = admin @ CleaveError::Unauthorized)]
    pub market: Account<'info, Market>,
    pub collateral_mint: InterfaceAccount<'info, Mint>,
    #[account(
        init,
        payer = admin,
        seeds = [INSURANCE_SEED, market.key().as_ref()],
        bump,
        token::mint = collateral_mint,
        token::authority = market,
    )]
    pub insurance: InterfaceAccount<'info, TokenAccount>,
    pub token_program: Interface<'info, TokenInterface>,
    pub system_program: Program<'info, System>,
    pub rent: Sysvar<'info, Rent>,
}

pub fn initialize_insurance(_ctx: Context<InitializeInsurance>) -> Result<()> {
    Ok(())
}

#[derive(Accounts)]
pub struct FundInsurance<'info> {
    pub funder: Signer<'info>,
    pub market: Account<'info, Market>,
    #[account(address = market.collateral_mint @ CleaveError::WrongCollateralMint)]
    pub collateral_mint: InterfaceAccount<'info, Mint>,
    #[account(
        mut,
        constraint = funder_token.mint == market.collateral_mint @ CleaveError::WrongCollateralMint,
    )]
    pub funder_token: InterfaceAccount<'info, TokenAccount>,
    #[account(
        mut,
        seeds = [INSURANCE_SEED, market.key().as_ref()],
        bump,
        constraint = insurance.mint == market.collateral_mint @ CleaveError::WrongCollateralMint,
    )]
    pub insurance: InterfaceAccount<'info, TokenAccount>,
    pub token_program: Interface<'info, TokenInterface>,
}

pub fn fund_insurance<'info>(ctx: Context<'_, '_, '_, 'info, FundInsurance<'info>>, amount: u64) -> Result<()> {
    require!(amount > 0, CleaveError::ZeroAmount);
    token_interface::transfer_checked(
        CpiContext::new(
            ctx.accounts.token_program.to_account_info(),
            TransferChecked {
                from: ctx.accounts.funder_token.to_account_info(),
                mint: ctx.accounts.collateral_mint.to_account_info(),
                to: ctx.accounts.insurance.to_account_info(),
                authority: ctx.accounts.funder.to_account_info(),
            },
        )
        .with_remaining_accounts(ctx.remaining_accounts.to_vec()),
        amount,
        ctx.accounts.collateral_mint.decimals,
    )
}

#[derive(Accounts)]
pub struct Liquidate<'info> {
    pub keeper: Signer<'info>,
    pub market: Box<Account<'info, Market>>,
    #[account(
        has_one = market @ CleaveError::PositionMismatch,
        seeds = [MARK_SEED, market.key().as_ref()],
        bump = mark.bump,
    )]
    pub mark: Box<Account<'info, MarkState>>,
    #[account(
        mut,
        has_one = market @ CleaveError::PositionMismatch,
    )]
    pub position: Box<Account<'info, Position>>,
    #[account(address = market.collateral_mint @ CleaveError::WrongCollateralMint)]
    pub collateral_mint: Box<InterfaceAccount<'info, Mint>>,
    #[account(
        mut,
        seeds = [INSURANCE_SEED, market.key().as_ref()],
        bump,
        constraint = insurance.mint == market.collateral_mint @ CleaveError::WrongCollateralMint,
    )]
    pub insurance: Box<InterfaceAccount<'info, TokenAccount>>,
    #[account(
        mut,
        seeds = [VAULT_SEED, market.key().as_ref()],
        bump,
        constraint = vault.mint == market.collateral_mint @ CleaveError::WrongCollateralMint,
    )]
    pub vault: Box<InterfaceAccount<'info, TokenAccount>>,
    #[account(
        mut,
        constraint = keeper_token.mint == market.collateral_mint @ CleaveError::WrongCollateralMint,
    )]
    pub keeper_token: Box<InterfaceAccount<'info, TokenAccount>>,
    pub token_program: Interface<'info, TokenInterface>,
}

/// Liquidate an under-margined short: insurance tops the position up to full
/// strike collateral (keeping the vault solvent) and pays the keeper a reward.
pub fn liquidate<'info>(ctx: Context<'_, '_, '_, 'info, Liquidate<'info>>) -> Result<()> {
    let now = Clock::get()?.unix_timestamp;
    let market = &ctx.accounts.market;
    let p = &ctx.accounts.position;
    require!(p.is_margin && p.short_size > 0, CleaveError::ZeroAmount);

    let mm = maintenance_margin(market, &ctx.accounts.mark, p.short_size, now)?;
    require!(p.collateral < mm, CleaveError::NotLiquidatable);

    let full = market.collateral_for(p.short_size)?;
    let shortfall = full.saturating_sub(p.collateral);
    let fee = (full as u128 * market.liq_fee_bps as u128 / 10_000u128) as u64;

    // Insurance covers the shortfall into the vault, and pays the keeper. The
    // insurance ATA is market-PDA-owned, so the vault transfer helper signs it.
    if shortfall > 0 {
        transfer_from_vault(
            market,
            &ctx.accounts.collateral_mint,
            &ctx.accounts.insurance,
            &ctx.accounts.vault,
            &ctx.accounts.token_program,
            shortfall,
            ctx.remaining_accounts,
        )?;
    }
    if fee > 0 {
        transfer_from_vault(
            market,
            &ctx.accounts.collateral_mint,
            &ctx.accounts.insurance,
            &ctx.accounts.keeper_token,
            &ctx.accounts.token_program,
            fee,
            ctx.remaining_accounts,
        )?;
    }

    let p = &mut ctx.accounts.position;
    p.collateral = p.collateral.checked_add(shortfall).ok_or(CleaveError::MathOverflow)?;
    p.locked = full;
    p.is_margin = false;
    Ok(())
}
