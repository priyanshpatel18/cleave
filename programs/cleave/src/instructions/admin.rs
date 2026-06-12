use anchor_lang::prelude::*;
use anchor_spl::token_interface::{Mint, TokenAccount, TokenInterface};

use crate::constants::*;
use crate::errors::CleaveError;
use crate::instructions::transfer_from_vault;
use crate::state::{Market, OptionKind, OrderBook, Settlement};

#[derive(Accounts)]
#[instruction(underlying: Pubkey, strike: u64, expiry_ts: i64, kind: OptionKind)]
pub struct InitializeMarket<'info> {
    #[account(mut)]
    pub admin: Signer<'info>,
    pub collateral_mint: InterfaceAccount<'info, Mint>,
    #[account(
        init,
        payer = admin,
        space = Market::SIZE,
        seeds = [
            MARKET_SEED,
            underlying.as_ref(),
            &strike.to_le_bytes(),
            &expiry_ts.to_le_bytes(),
            &[kind.as_byte()],
        ],
        bump,
    )]
    pub market: Account<'info, Market>,
    #[account(
        init,
        payer = admin,
        seeds = [VAULT_SEED, market.key().as_ref()],
        bump,
        token::mint = collateral_mint,
        token::authority = market,
    )]
    pub vault: InterfaceAccount<'info, TokenAccount>,
    /// CHECK: Pyth price account; validated at settlement.
    pub oracle: UncheckedAccount<'info>,
    pub system_program: Program<'info, System>,
    pub token_program: Interface<'info, TokenInterface>,
    pub rent: Sysvar<'info, Rent>,
}

#[allow(clippy::too_many_arguments)]
pub fn initialize_market(
    ctx: Context<InitializeMarket>,
    underlying: Pubkey,
    strike: u64,
    expiry_ts: i64,
    kind: OptionKind,
    oracle_feed_id: [u8; 32],
    contract_size: u64,
    twap_window: i64,
    oracle_max_confidence_bps: u16,
    fee_bps: u16,
) -> Result<()> {
    let now = Clock::get()?.unix_timestamp;
    require!(strike > 0, CleaveError::InvalidStrike);
    require!(contract_size > 0, CleaveError::InvalidContractSize);
    require!(expiry_ts > now + MIN_EXPIRY_HORIZON, CleaveError::InvalidExpiry);
    require!(twap_window > 0, CleaveError::InvalidExpiry);
    require!(fee_bps <= MAX_FEE_BPS, CleaveError::InvalidFeeBps);

    let m = &mut ctx.accounts.market;
    m.admin = ctx.accounts.admin.key();
    m.underlying = underlying;
    m.collateral_mint = ctx.accounts.collateral_mint.key();
    m.oracle = ctx.accounts.oracle.key();
    m.oracle_feed_id = oracle_feed_id;
    m.strike = strike;
    m.expiry_ts = expiry_ts;
    m.kind = kind;
    m.paused = false;
    m.contract_size = contract_size;
    m.twap_window = twap_window;
    m.oracle_max_confidence_bps = oracle_max_confidence_bps;
    m.fee_bps = fee_bps;
    m.liq_shock_bps = 2_000; // 20% SPAN-lite shock
    m.liq_fee_bps = 100; // 1% keeper reward
    m.open_interest_long = 0;
    m.open_interest_short = 0;
    m.created_ts = now;
    m.bump = ctx.bumps.market;
    Ok(())
}

#[derive(Accounts)]
pub struct UpdateMarket<'info> {
    pub admin: Signer<'info>,
    #[account(mut, has_one = admin @ CleaveError::Unauthorized)]
    pub market: Account<'info, Market>,
}

pub fn update_market(
    ctx: Context<UpdateMarket>,
    fee_bps: Option<u16>,
    twap_window: Option<i64>,
    oracle_max_confidence_bps: Option<u16>,
    oracle: Option<Pubkey>,
) -> Result<()> {
    let m = &mut ctx.accounts.market;
    if let Some(f) = fee_bps {
        require!(f <= MAX_FEE_BPS, CleaveError::InvalidFeeBps);
        m.fee_bps = f;
    }
    if let Some(w) = twap_window {
        require!(w > 0, CleaveError::InvalidExpiry);
        m.twap_window = w;
    }
    if let Some(c) = oracle_max_confidence_bps {
        m.oracle_max_confidence_bps = c;
    }
    if let Some(o) = oracle {
        m.oracle = o;
    }
    Ok(())
}

#[derive(Accounts)]
pub struct SetPaused<'info> {
    pub admin: Signer<'info>,
    #[account(mut, has_one = admin @ CleaveError::Unauthorized)]
    pub market: Account<'info, Market>,
}

pub fn set_paused(ctx: Context<SetPaused>, paused: bool) -> Result<()> {
    ctx.accounts.market.paused = paused;
    Ok(())
}

#[derive(Accounts)]
pub struct InitializeOrderBook<'info> {
    #[account(mut)]
    pub admin: Signer<'info>,
    #[account(has_one = admin @ CleaveError::Unauthorized)]
    pub market: Account<'info, Market>,
    #[account(
        init,
        payer = admin,
        space = OrderBook::SIZE,
        seeds = [ORDER_BOOK_SEED, market.key().as_ref()],
        bump,
    )]
    pub order_book: Account<'info, OrderBook>,
    pub system_program: Program<'info, System>,
}

pub fn initialize_order_book(ctx: Context<InitializeOrderBook>) -> Result<()> {
    let m = &ctx.accounts.market;
    let b = &mut ctx.accounts.order_book;
    b.market = m.key();
    b.expiry_ts = m.expiry_ts;
    b.fee_bps = m.fee_bps;
    b.next_order_id = 1;
    b.next_sequence = 1;
    b.fills_since_last_commit = 0;
    b.last_commit_slot = 0;
    b.last_commit_ts = 0;
    b.turnover_since_last_commit = 0;
    b.max_fills_before_commit = 0;
    b.commit_interval_secs = 0;
    b.max_turnover_before_commit = 0;
    b.open_interest_long = 0;
    b.open_interest_short = 0;
    b.protocol_fees = 0;
    b.bump = ctx.bumps.order_book;
    b.bids = Vec::new();
    b.asks = Vec::new();
    Ok(())
}

#[derive(Accounts)]
pub struct SetCommitPolicy<'info> {
    pub admin: Signer<'info>,
    #[account(has_one = admin @ CleaveError::Unauthorized)]
    pub market: Account<'info, Market>,
    #[account(
        mut,
        has_one = market @ CleaveError::PositionMismatch,
        seeds = [ORDER_BOOK_SEED, market.key().as_ref()],
        bump = order_book.bump,
    )]
    pub order_book: Account<'info, OrderBook>,
}

/// Configure when the ER book must checkpoint to the base layer. Any bound set
/// to 0 is disabled; exceeding an enabled bound makes the hot path reject fills.
pub fn set_commit_policy(
    ctx: Context<SetCommitPolicy>,
    max_fills_before_commit: u32,
    commit_interval_secs: i64,
    max_turnover_before_commit: u64,
) -> Result<()> {
    require!(commit_interval_secs >= 0, CleaveError::InvalidExpiry);
    let b = &mut ctx.accounts.order_book;
    b.max_fills_before_commit = max_fills_before_commit;
    b.commit_interval_secs = commit_interval_secs;
    b.max_turnover_before_commit = max_turnover_before_commit;
    Ok(())
}

#[derive(Accounts)]
pub struct InitializeSettlement<'info> {
    #[account(mut)]
    pub admin: Signer<'info>,
    #[account(has_one = admin @ CleaveError::Unauthorized)]
    pub market: Account<'info, Market>,
    #[account(
        init,
        payer = admin,
        space = Settlement::SIZE,
        seeds = [SETTLEMENT_SEED, market.key().as_ref()],
        bump,
    )]
    pub settlement: Account<'info, Settlement>,
    pub system_program: Program<'info, System>,
}

pub fn initialize_settlement(ctx: Context<InitializeSettlement>) -> Result<()> {
    let s = &mut ctx.accounts.settlement;
    s.market = ctx.accounts.market.key();
    s.final_mark = 0;
    s.payout_per_long = 0;
    s.twap_sample_count = 0;
    s.settled = false;
    s.settled_ts = 0;
    s.bump = ctx.bumps.settlement;
    Ok(())
}

#[derive(Accounts)]
pub struct ClaimFees<'info> {
    pub admin: Signer<'info>,
    #[account(has_one = admin @ CleaveError::Unauthorized)]
    pub market: Account<'info, Market>,
    #[account(
        mut,
        has_one = market @ CleaveError::PositionMismatch,
        seeds = [ORDER_BOOK_SEED, market.key().as_ref()],
        bump = order_book.bump,
    )]
    pub order_book: Account<'info, OrderBook>,
    #[account(address = market.collateral_mint @ CleaveError::WrongCollateralMint)]
    pub collateral_mint: InterfaceAccount<'info, Mint>,
    #[account(
        mut,
        constraint = admin_token.mint == market.collateral_mint @ CleaveError::WrongCollateralMint,
    )]
    pub admin_token: InterfaceAccount<'info, TokenAccount>,
    #[account(
        mut,
        seeds = [VAULT_SEED, market.key().as_ref()],
        bump,
        constraint = vault.mint == market.collateral_mint @ CleaveError::WrongCollateralMint,
    )]
    pub vault: InterfaceAccount<'info, TokenAccount>,
    pub token_program: Interface<'info, TokenInterface>,
}

pub fn claim_fees<'info>(ctx: Context<'_, '_, '_, 'info, ClaimFees<'info>>) -> Result<()> {
    let fees = ctx.accounts.order_book.protocol_fees;
    require!(fees > 0, CleaveError::ZeroAmount);
    transfer_from_vault(
        &ctx.accounts.market,
        &ctx.accounts.collateral_mint,
        &ctx.accounts.vault,
        &ctx.accounts.admin_token,
        &ctx.accounts.token_program,
        fees,
        ctx.remaining_accounts,
    )?;
    ctx.accounts.order_book.protocol_fees = 0;
    Ok(())
}
