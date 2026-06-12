use anchor_lang::prelude::*;
use ephemeral_rollups_sdk::anchor::ephemeral;

pub mod bs;
pub mod constants;
pub mod errors;
pub mod instructions;
pub mod math;
pub mod oracle;
pub mod state;

use instructions::*;
use state::{OptionKind, OrderType, Side};

declare_id!("CLVESRs3BJ2eefB5fwgPQFog7KCxmPYMPZ5TSQNjuBXy");

#[ephemeral]
#[program]
pub mod cleave {
    use super::*;

    // ---- Admin / market lifecycle (base layer) ----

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
        instructions::initialize_market(
            ctx,
            underlying,
            strike,
            expiry_ts,
            kind,
            oracle_feed_id,
            contract_size,
            twap_window,
            oracle_max_confidence_bps,
            fee_bps,
        )
    }

    pub fn update_market(
        ctx: Context<UpdateMarket>,
        fee_bps: Option<u16>,
        twap_window: Option<i64>,
        oracle_max_confidence_bps: Option<u16>,
        oracle: Option<Pubkey>,
    ) -> Result<()> {
        instructions::update_market(ctx, fee_bps, twap_window, oracle_max_confidence_bps, oracle)
    }

    pub fn set_paused(ctx: Context<SetPaused>, paused: bool) -> Result<()> {
        instructions::set_paused(ctx, paused)
    }

    pub fn set_commit_policy(
        ctx: Context<SetCommitPolicy>,
        max_fills_before_commit: u32,
        commit_interval_secs: i64,
        max_turnover_before_commit: u64,
    ) -> Result<()> {
        instructions::set_commit_policy(
            ctx,
            max_fills_before_commit,
            commit_interval_secs,
            max_turnover_before_commit,
        )
    }

    pub fn initialize_order_book(ctx: Context<InitializeOrderBook>) -> Result<()> {
        instructions::initialize_order_book(ctx)
    }

    pub fn initialize_settlement(ctx: Context<InitializeSettlement>) -> Result<()> {
        instructions::initialize_settlement(ctx)
    }

    pub fn initialize_oracle(ctx: Context<InitializeOracle>) -> Result<()> {
        instructions::initialize_oracle(ctx)
    }

    pub fn record_oracle_sample(ctx: Context<RecordOracleSample>) -> Result<()> {
        instructions::record_oracle_sample(ctx)
    }

    pub fn initialize_mark(ctx: Context<InitializeMark>) -> Result<()> {
        instructions::initialize_mark(ctx)
    }

    pub fn update_greeks(ctx: Context<UpdateGreeks>, spot: u64, iv_bps: u32) -> Result<()> {
        instructions::update_greeks(ctx, spot, iv_bps)
    }

    // ---- On-chain crank scheduler ----

    pub fn initialize_scheduler(ctx: Context<InitializeScheduler>) -> Result<()> {
        instructions::initialize_scheduler(ctx)
    }

    pub fn set_schedule(
        ctx: Context<SetSchedule>,
        oracle_interval_secs: i64,
        greeks_interval_secs: i64,
    ) -> Result<()> {
        instructions::set_schedule(ctx, oracle_interval_secs, greeks_interval_secs)
    }

    pub fn crank_tick(ctx: Context<CrankTick>, iv_bps: u32) -> Result<()> {
        instructions::crank_tick(ctx, iv_bps)
    }

    // ---- Cross-series portfolio margin ----

    pub fn initialize_portfolio(
        ctx: Context<InitializePortfolio>,
        underlying: Pubkey,
    ) -> Result<()> {
        instructions::initialize_portfolio(ctx, underlying)
    }

    pub fn update_portfolio_margin<'info>(
        ctx: Context<'_, '_, 'info, 'info, UpdatePortfolioMargin<'info>>,
    ) -> Result<()> {
        instructions::update_portfolio_margin(ctx)
    }

    // ---- Margin / liquidation / insurance ----

    pub fn write_margin(ctx: Context<WriteMargin>, amount: u64) -> Result<()> {
        instructions::write_margin(ctx, amount)
    }

    pub fn initialize_insurance(ctx: Context<InitializeInsurance>) -> Result<()> {
        instructions::initialize_insurance(ctx)
    }

    pub fn fund_insurance<'info>(
        ctx: Context<'_, '_, '_, 'info, FundInsurance<'info>>,
        amount: u64,
    ) -> Result<()> {
        instructions::fund_insurance(ctx, amount)
    }

    pub fn liquidate<'info>(ctx: Context<'_, '_, '_, 'info, Liquidate<'info>>) -> Result<()> {
        instructions::liquidate(ctx)
    }

    pub fn claim_fees<'info>(ctx: Context<'_, '_, '_, 'info, ClaimFees<'info>>) -> Result<()> {
        instructions::claim_fees(ctx)
    }

    // ---- Collateral & writing (base layer) ----

    pub fn initialize_position(ctx: Context<InitializePosition>) -> Result<()> {
        instructions::initialize_position(ctx)
    }

    pub fn deposit<'info>(
        ctx: Context<'_, '_, '_, 'info, Deposit<'info>>,
        amount: u64,
    ) -> Result<()> {
        instructions::deposit(ctx, amount)
    }

    pub fn withdraw<'info>(
        ctx: Context<'_, '_, '_, 'info, Withdraw<'info>>,
        amount: u64,
    ) -> Result<()> {
        instructions::withdraw(ctx, amount)
    }

    pub fn write(ctx: Context<WritePosition>, amount: u64) -> Result<()> {
        instructions::write(ctx, amount)
    }

    pub fn close_write(ctx: Context<WritePosition>, amount: u64) -> Result<()> {
        instructions::close_write(ctx, amount)
    }

    // ---- Order book (base layer or ER, depending on delegation) ----

    pub fn place_order(
        ctx: Context<PlaceOrder>,
        side: Side,
        order_type: OrderType,
        amount: u64,
        price: u64,
        client_order_id: u64,
    ) -> Result<()> {
        instructions::place_order(ctx, side, order_type, amount, price, client_order_id)
    }

    pub fn place_market_order<'info>(
        ctx: Context<'_, '_, 'info, 'info, PlaceMarketOrder<'info>>,
        side: Side,
        amount: u64,
        worst_price: u64,
    ) -> Result<()> {
        instructions::place_market_order(ctx, side, amount, worst_price)
    }

    pub fn cancel_order(ctx: Context<CancelOrder>, client_order_id: u64) -> Result<()> {
        instructions::cancel_order(ctx, client_order_id)
    }

    pub fn match_order(ctx: Context<MatchOrders>) -> Result<()> {
        instructions::match_order(ctx)
    }

    // ---- Delegation lifecycle ----

    pub fn delegate_book(ctx: Context<DelegateBook>) -> Result<()> {
        instructions::delegate_book(ctx)
    }

    pub fn delegate_position(ctx: Context<DelegatePosition>) -> Result<()> {
        instructions::delegate_position(ctx)
    }

    pub fn commit_book(ctx: Context<CommitBook>) -> Result<()> {
        instructions::commit_book(ctx)
    }

    pub fn undelegate_book(ctx: Context<UndelegateBook>) -> Result<()> {
        instructions::undelegate_book(ctx)
    }

    pub fn commit_position(ctx: Context<CommitPosition>) -> Result<()> {
        instructions::commit_position(ctx)
    }

    pub fn undelegate_position(ctx: Context<UndelegatePosition>) -> Result<()> {
        instructions::undelegate_position(ctx)
    }

    pub fn delegate_mark(ctx: Context<DelegateMark>) -> Result<()> {
        instructions::delegate_mark(ctx)
    }

    pub fn commit_mark(ctx: Context<CommitMark>) -> Result<()> {
        instructions::commit_mark(ctx)
    }

    pub fn undelegate_mark(ctx: Context<UndelegateMark>) -> Result<()> {
        instructions::undelegate_mark(ctx)
    }

    // ---- Settlement (base layer) ----

    pub fn settle_expiry(ctx: Context<SettleExpiry>) -> Result<()> {
        instructions::settle_expiry(ctx)
    }

    /// Admin-only settle at an explicit price, bypassing the TWAP-sample
    /// requirement; for markets that can never satisfy `settle_expiry`.
    pub fn force_settle(ctx: Context<ForceSettle>, final_mark: u64) -> Result<()> {
        instructions::force_settle(ctx, final_mark)
    }

    pub fn exercise_long<'info>(
        ctx: Context<'_, '_, '_, 'info, ExerciseLong<'info>>,
    ) -> Result<()> {
        instructions::exercise_long(ctx)
    }

    pub fn release_collateral<'info>(
        ctx: Context<'_, '_, '_, 'info, ReleaseCollateral<'info>>,
    ) -> Result<()> {
        instructions::release_collateral(ctx)
    }

    // ---- Account closures (rent reclaim back to original payer) ----

    pub fn close_position(ctx: Context<ClosePosition>) -> Result<()> {
        instructions::close_position(ctx)
    }

    pub fn close_portfolio(ctx: Context<ClosePortfolio>) -> Result<()> {
        instructions::close_portfolio(ctx)
    }

    pub fn close_order_book(ctx: Context<CloseOrderBook>) -> Result<()> {
        instructions::close_order_book(ctx)
    }

    pub fn close_settlement(ctx: Context<CloseSettlement>) -> Result<()> {
        instructions::close_settlement(ctx)
    }

    pub fn close_observations(ctx: Context<CloseObservations>) -> Result<()> {
        instructions::close_observations(ctx)
    }

    pub fn close_mark(ctx: Context<CloseMark>) -> Result<()> {
        instructions::close_mark(ctx)
    }

    pub fn close_scheduler(ctx: Context<CloseScheduler>) -> Result<()> {
        instructions::close_scheduler(ctx)
    }

    pub fn close_insurance<'info>(
        ctx: Context<'_, '_, '_, 'info, CloseInsurance<'info>>,
    ) -> Result<()> {
        instructions::close_insurance(ctx)
    }

    /// Admin-only force-close for wedged markets where positions are permanently
    /// stuck delegated. Zeroes OI, drains the vault, and closes the order_book.
    /// After this, `close_market` can proceed normally.
    pub fn admin_nuke_market<'info>(
        ctx: Context<'_, '_, '_, 'info, AdminNukeMarket<'info>>,
    ) -> Result<()> {
        instructions::admin_nuke_market(ctx)
    }

    pub fn close_market(ctx: Context<CloseMarket>) -> Result<()> {
        instructions::close_market(ctx)
    }
}
