use anchor_lang::prelude::*;

use crate::bs::{bs_price, iv_bps_to_wad, micro_to_wad, wad_to_micro, years_wad};
use crate::constants::*;
use crate::errors::CleaveError;
use crate::math::{wmul, WAD};
use crate::state::{MarkState, Market, Portfolio, Position};

#[derive(Accounts)]
#[instruction(underlying: Pubkey)]
pub struct InitializePortfolio<'info> {
    #[account(mut)]
    pub owner: Signer<'info>,
    #[account(
        init,
        payer = owner,
        space = Portfolio::SIZE,
        seeds = [PORTFOLIO_SEED, owner.key().as_ref(), underlying.as_ref()],
        bump,
    )]
    pub portfolio: Account<'info, Portfolio>,
    pub system_program: Program<'info, System>,
}

pub fn initialize_portfolio(ctx: Context<InitializePortfolio>, underlying: Pubkey) -> Result<()> {
    let p = &mut ctx.accounts.portfolio;
    p.owner = ctx.accounts.owner.key();
    p.underlying = underlying;
    p.net_delta = 0;
    p.net_gamma = 0;
    p.net_vega = 0;
    p.maintenance = 0;
    p.legs = 0;
    p.last_update_slot = 0;
    p.bump = ctx.bumps.portfolio;
    Ok(())
}

#[derive(Accounts)]
pub struct UpdatePortfolioMargin<'info> {
    /// Permissionless: a keeper recomputes the netted requirement.
    pub cranker: Signer<'info>,
    #[account(
        mut,
        seeds = [PORTFOLIO_SEED, portfolio.owner.as_ref(), portfolio.underlying.as_ref()],
        bump = portfolio.bump,
    )]
    pub portfolio: Account<'info, Portfolio>,
}

/// Net the owner's exposure across every series (a `(position, market, mark)`
/// triple per series in `remaining_accounts`) into one maintenance requirement.
pub fn update_portfolio_margin<'info>(
    ctx: Context<'_, '_, 'info, 'info, UpdatePortfolioMargin<'info>>,
) -> Result<()> {
    let accounts = ctx.remaining_accounts;
    require!(!accounts.is_empty() && accounts.len() % 3 == 0, CleaveError::PositionMismatch);

    let owner = ctx.accounts.portfolio.owner;
    let underlying = ctx.accounts.portfolio.underlying;
    let now = Clock::get()?.unix_timestamp;

    let mut net_delta: i128 = 0;
    let mut net_gamma: i128 = 0;
    let mut net_vega: i128 = 0;
    let mut spot_wad: i128 = 0;
    let mut legs: u32 = 0;
    let mut seen: Vec<Pubkey> = Vec::new();

    // Portfolio value (signed, WAD) at the base spot and at each shocked spot.
    let (mut pv_base, mut pv_up, mut pv_dn): (i128, i128, i128) = (0, 0, 0);

    for triple in accounts.chunks_exact(3) {
        let position = Account::<Position>::try_from(&triple[0])?;
        let market = Account::<Market>::try_from(&triple[1])?;
        let mark = Account::<MarkState>::try_from(&triple[2])?;

        require!(position.owner == owner, CleaveError::Unauthorized);
        require!(market.underlying == underlying, CleaveError::PositionMismatch);
        require!(position.market == market.key(), CleaveError::PositionMismatch);
        require!(mark.market == market.key(), CleaveError::PositionMismatch);
        // Dedupe so a leg can't be double-counted.
        require!(!seen.contains(&position.key()), CleaveError::PositionMismatch);
        seen.push(position.key());

        // All legs share one underlying, so they must be shocked from one spot.
        if spot_wad == 0 {
            require!(mark.spot > 0, CleaveError::ZeroAmount);
            spot_wad = micro_to_wad(mark.spot);
        }

        // Net directional contracts (long offsets short), scaled by contract size.
        let signed_qty = position.long_size as i128 - position.short_size as i128;
        let contract_mult = (market.contract_size as i128)
            .checked_mul(WAD)
            .ok_or(CleaveError::MathOverflow)?
            / SCALE_UNIT as i128;

        // Reported risk metrics (cached greeks), unchanged.
        net_delta += signed_qty * wmul(contract_mult, mark.delta);
        net_gamma += signed_qty * wmul(contract_mult, mark.gamma);
        net_vega += signed_qty * wmul(contract_mult, mark.vega);

        // Scenario reprice: this leg's signed value at base/up/down spots, using
        // the shared shocked spot but the leg's own strike / expiry / IV / kind.
        let k = micro_to_wad(market.strike);
        let t = years_wad(market.expiry_ts - now);
        let iv = iv_bps_to_wad(mark.iv_bps);
        let shock = PORTFOLIO_SPOT_SHOCK_BPS;
        let s_up = spot_wad * (10_000 + shock) / 10_000;
        let s_dn = spot_wad * (10_000 - shock) / 10_000;
        pv_base += signed_qty * wmul(contract_mult, bs_price(spot_wad, k, t, iv, market.kind));
        pv_up += signed_qty * wmul(contract_mult, bs_price(s_up, k, t, iv, market.kind));
        pv_dn += signed_qty * wmul(contract_mult, bs_price(s_dn, k, t, iv, market.kind));

        legs += 1;
    }

    // Spot charge = worst portfolio loss across the scan scenarios.
    let spot_charge = (pv_base - pv_up).max(pv_base - pv_dn).max(0);
    // Vol charge (linear): the netted vega under an absolute vol shock.
    let dvol = WAD * PORTFOLIO_VOL_SHOCK_BPS / 10_000;
    let vega_term = wmul(net_vega, dvol).abs();
    let maintenance = wad_to_micro(spot_charge + vega_term);

    let p = &mut ctx.accounts.portfolio;
    p.net_delta = net_delta;
    p.net_gamma = net_gamma;
    p.net_vega = net_vega;
    p.maintenance = maintenance;
    p.legs = legs;
    p.last_update_slot = Clock::get()?.slot;
    Ok(())
}
