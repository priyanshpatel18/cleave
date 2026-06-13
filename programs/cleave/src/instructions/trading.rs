use anchor_lang::prelude::*;

use crate::constants::{MAX_COMMIT_LAG_SLOTS, MAX_ORDERS_PER_SIDE};
use crate::errors::CleaveError;
use crate::instructions::margin::maintenance_margin;
use crate::state::{MarkState, Market, Order, OrderBook, OrderType, Position, Side};

/// Re-lock a margin writer's maintenance requirement against the latest mark.
/// No-op for fully-collateralized writers and non-short positions.
fn remargin(market: &Market, mark: &MarkState, p: &mut Position, now: i64) -> Result<()> {
    if !p.is_margin || p.short_size == 0 {
        return Ok(());
    }
    p.locked = maintenance_margin(market, mark, p.short_size, now)?;
    Ok(())
}

/// Validate an optional (market, mark) pair against the book and return them
/// when both are supplied, enabling per-fill remargin.
fn margin_inputs<'a, 'info>(
    market: &'a Option<Account<'info, Market>>,
    mark: &'a Option<Account<'info, MarkState>>,
    book_market: Pubkey,
) -> Result<Option<(&'a Account<'info, Market>, &'a Account<'info, MarkState>)>> {
    match (market.as_ref(), mark.as_ref()) {
        (Some(m), Some(mk)) => {
            require!(m.key() == book_market, CleaveError::PositionMismatch);
            require!(mk.market == book_market, CleaveError::PositionMismatch);
            Ok(Some((m, mk)))
        }
        _ => Ok(None),
    }
}

/// Reject hot-path ops once a delegated book drifts past its commit cadence
/// policy (slot lag / fills / wall-clock / turnover). Base-layer no-op.
fn require_fresh_commit(book: &OrderBook, now_slot: u64, now_ts: i64) -> Result<()> {
    if book.last_commit_slot == 0 {
        return Ok(());
    }
    require!(
        now_slot.saturating_sub(book.last_commit_slot) <= MAX_COMMIT_LAG_SLOTS,
        CleaveError::CommitLagExceeded
    );
    if book.max_fills_before_commit > 0 {
        require!(
            book.fills_since_last_commit < book.max_fills_before_commit,
            CleaveError::CommitLagExceeded
        );
    }
    if book.commit_interval_secs > 0 {
        require!(
            now_ts.saturating_sub(book.last_commit_ts) < book.commit_interval_secs,
            CleaveError::CommitLagExceeded
        );
    }
    if book.max_turnover_before_commit > 0 {
        require!(
            book.turnover_since_last_commit < book.max_turnover_before_commit,
            CleaveError::CommitLagExceeded
        );
    }
    Ok(())
}

/// Settle `fill` contracts from `seller` to `buyer` at `trade_price`, moving
/// premium net of fee, releasing resting-order reservations, and updating OI.
fn apply_fill(
    book: &mut OrderBook,
    buyer: &mut Position,
    seller: &mut Position,
    fill: u64,
    trade_price: u64,
    buyer_reserved_price: Option<u64>,
    seller_was_resting: bool,
) -> Result<()> {
    let premium = fill.checked_mul(trade_price).ok_or(CleaveError::MathOverflow)?;
    let fee = ((premium as u128)
        .checked_mul(book.fee_bps as u128)
        .ok_or(CleaveError::MathOverflow)?
        / 10_000u128) as u64;

    if let Some(bid_price) = buyer_reserved_price {
        let reserved = fill.checked_mul(bid_price).ok_or(CleaveError::MathOverflow)?;
        buyer.premium_reserved = buyer.premium_reserved.saturating_sub(reserved);
    }
    buyer.collateral = buyer
        .collateral
        .checked_sub(premium)
        .ok_or(CleaveError::InsufficientCollateral)?;
    buyer.long_size = buyer.long_size.checked_add(fill).ok_or(CleaveError::MathOverflow)?;

    let credit = premium.checked_sub(fee).ok_or(CleaveError::MathOverflow)?;
    seller.collateral = seller.collateral.checked_add(credit).ok_or(CleaveError::MathOverflow)?;
    // Netting close: a taker seller (market sell - never a resting maker) that
    // already holds longs closes them first instead of stacking a new short
    // leg, so a long can be flattened without writing short capacity. Resting
    // makers explicitly wrote short capacity, so they always commit short.
    // `new_short` is the residual fill that becomes a genuine short.
    let close_long = if seller_was_resting {
        0
    } else {
        fill.min(seller.long_size)
    };
    seller.long_size = seller
        .long_size
        .checked_sub(close_long)
        .ok_or(CleaveError::MathOverflow)?;
    let new_short = fill.checked_sub(close_long).ok_or(CleaveError::MathOverflow)?;
    seller.committed_short = seller
        .committed_short
        .checked_add(new_short)
        .ok_or(CleaveError::MathOverflow)?;
    if seller_was_resting {
        seller.resting_sell = seller.resting_sell.saturating_sub(fill);
    }

    // The buyer always opens `fill` longs; the seller closed `close_long` of
    // them, so only `new_short` is genuinely new open interest on each side - a
    // netted long is transferred from seller to buyer, not newly created.
    book.open_interest_long = book.open_interest_long.checked_add(new_short).ok_or(CleaveError::MathOverflow)?;
    book.open_interest_short = book.open_interest_short.checked_add(new_short).ok_or(CleaveError::MathOverflow)?;
    book.protocol_fees = book.protocol_fees.checked_add(fee).ok_or(CleaveError::MathOverflow)?;
    book.fills_since_last_commit = book.fills_since_last_commit.saturating_add(1);
    book.turnover_since_last_commit = book.turnover_since_last_commit.saturating_add(premium);
    Ok(())
}

#[derive(Accounts)]
pub struct PlaceOrder<'info> {
    pub trader: Signer<'info>,
    #[account(mut)]
    pub order_book: Account<'info, OrderBook>,
    #[account(
        mut,
        constraint = position.owner == trader.key() @ CleaveError::Unauthorized,
        constraint = position.market == order_book.market @ CleaveError::PositionMismatch,
    )]
    pub position: Account<'info, Position>,
}

#[allow(clippy::too_many_arguments)]
pub fn place_order(
    ctx: Context<PlaceOrder>,
    side: Side,
    order_type: OrderType,
    amount: u64,
    price: u64,
    client_order_id: u64,
) -> Result<()> {
    require!(amount > 0, CleaveError::ZeroAmount);
    require!(price > 0, CleaveError::ZeroPrice);
    // Market is a taker-only type; it must go through place_market_order.
    require!(order_type != OrderType::Market, CleaveError::InvalidOrderType);
    let clock = Clock::get()?;
    require!(
        clock.unix_timestamp < ctx.accounts.order_book.expiry_ts,
        CleaveError::MarketExpired
    );
    require_fresh_commit(&ctx.accounts.order_book, clock.slot, clock.unix_timestamp)?;

    let book = &mut ctx.accounts.order_book;
    let pos = &mut ctx.accounts.position;
    let order_id = book.next_order_id;
    let sequence = book.next_sequence;
    book.next_order_id = order_id.checked_add(1).ok_or(CleaveError::MathOverflow)?;
    book.next_sequence = sequence.checked_add(1).ok_or(CleaveError::MathOverflow)?;

    let order = Order {
        order_id,
        client_order_id,
        owner: pos.owner,
        price,
        qty: amount,
        sequence,
    };

    match side {
        Side::Buy => {
            let premium = amount.checked_mul(price).ok_or(CleaveError::MathOverflow)?;
            require!(pos.free() >= premium, CleaveError::InsufficientCollateral);
            if order_type == OrderType::PostOnly {
                if let Some(best_ask) = book.asks.first() {
                    require!(price < best_ask.price, CleaveError::CapExceeded);
                }
            }
            pos.premium_reserved = pos
                .premium_reserved
                .checked_add(premium)
                .ok_or(CleaveError::MathOverflow)?;
            require!(book.bids.len() < MAX_ORDERS_PER_SIDE, CleaveError::BookFull);
            book.bids.push(order);
            book.bids
                .sort_by(|a, b| b.price.cmp(&a.price).then(a.sequence.cmp(&b.sequence)));
        }
        Side::Sell => {
            require!(
                pos.sellable_short() >= amount,
                CleaveError::InsufficientShortCapacity
            );
            if order_type == OrderType::PostOnly {
                if let Some(best_bid) = book.bids.first() {
                    require!(price > best_bid.price, CleaveError::CapExceeded);
                }
            }
            pos.resting_sell = pos
                .resting_sell
                .checked_add(amount)
                .ok_or(CleaveError::MathOverflow)?;
            require!(book.asks.len() < MAX_ORDERS_PER_SIDE, CleaveError::BookFull);
            book.asks.push(order);
            book.asks
                .sort_by(|a, b| a.price.cmp(&b.price).then(a.sequence.cmp(&b.sequence)));
        }
    }
    Ok(())
}

#[derive(Accounts)]
pub struct CancelOrder<'info> {
    pub trader: Signer<'info>,
    #[account(mut)]
    pub order_book: Account<'info, OrderBook>,
    #[account(
        mut,
        constraint = position.owner == trader.key() @ CleaveError::Unauthorized,
        constraint = position.market == order_book.market @ CleaveError::PositionMismatch,
    )]
    pub position: Account<'info, Position>,
}

pub fn cancel_order(ctx: Context<CancelOrder>, client_order_id: u64) -> Result<()> {
    let book = &mut ctx.accounts.order_book;
    let pos = &mut ctx.accounts.position;
    let who = pos.owner;

    if let Some(idx) = book
        .bids
        .iter()
        .position(|o| o.owner == who && o.client_order_id == client_order_id)
    {
        let o = book.bids.remove(idx);
        let release = o.qty.checked_mul(o.price).ok_or(CleaveError::MathOverflow)?;
        pos.premium_reserved = pos.premium_reserved.saturating_sub(release);
        return Ok(());
    }
    if let Some(idx) = book
        .asks
        .iter()
        .position(|o| o.owner == who && o.client_order_id == client_order_id)
    {
        let o = book.asks.remove(idx);
        pos.resting_sell = pos.resting_sell.saturating_sub(o.qty);
        return Ok(());
    }
    Err(CleaveError::OrderNotFound.into())
}

#[derive(Accounts)]
pub struct MatchOrders<'info> {
    pub cranker: Signer<'info>,
    #[account(mut)]
    pub order_book: Account<'info, OrderBook>,
    #[account(
        mut,
        constraint = bid_position.market == order_book.market @ CleaveError::PositionMismatch,
    )]
    pub bid_position: Account<'info, Position>,
    #[account(
        mut,
        constraint = ask_position.market == order_book.market @ CleaveError::PositionMismatch,
    )]
    pub ask_position: Account<'info, Position>,
    /// Optional: pass (market, mark) to remargin the matched short in real time.
    pub market: Option<Account<'info, Market>>,
    pub mark: Option<Account<'info, MarkState>>,
}

pub fn match_order(ctx: Context<MatchOrders>) -> Result<()> {
    let clock = Clock::get()?;
    require!(
        clock.unix_timestamp < ctx.accounts.order_book.expiry_ts,
        CleaveError::MarketExpired
    );
    require_fresh_commit(&ctx.accounts.order_book, clock.slot, clock.unix_timestamp)?;
    let book = &mut ctx.accounts.order_book;

    let best_bid = *book.bids.first().ok_or(CleaveError::OrderNotFound)?;
    let best_ask = *book.asks.first().ok_or(CleaveError::OrderNotFound)?;
    require!(best_bid.price >= best_ask.price, CleaveError::OrderNotFound);
    require!(
        ctx.accounts.bid_position.owner == best_bid.owner,
        CleaveError::PositionMismatch
    );
    require!(
        ctx.accounts.ask_position.owner == best_ask.owner,
        CleaveError::PositionMismatch
    );

    let fill = best_bid.qty.min(best_ask.qty);
    // Time priority: the resting (older) order sets the execution price.
    let trade_price = if best_ask.sequence <= best_bid.sequence {
        best_ask.price
    } else {
        best_bid.price
    };

    apply_fill(
        book,
        &mut ctx.accounts.bid_position,
        &mut ctx.accounts.ask_position,
        fill,
        trade_price,
        Some(best_bid.price),
        true,
    )?;

    if book.bids[0].qty == fill {
        book.bids.remove(0);
    } else {
        book.bids[0].qty -= fill;
    }
    if book.asks[0].qty == fill {
        book.asks.remove(0);
    } else {
        book.asks[0].qty -= fill;
    }

    if let Some((market, mark)) =
        margin_inputs(&ctx.accounts.market, &ctx.accounts.mark, book.market)?
    {
        remargin(market, mark, &mut ctx.accounts.ask_position, clock.unix_timestamp)?;
    }
    Ok(())
}

#[derive(Accounts)]
pub struct PlaceMarketOrder<'info> {
    pub trader: Signer<'info>,
    #[account(mut)]
    pub order_book: Account<'info, OrderBook>,
    #[account(
        mut,
        constraint = position.owner == trader.key() @ CleaveError::Unauthorized,
        constraint = position.market == order_book.market @ CleaveError::PositionMismatch,
    )]
    pub position: Account<'info, Position>,
    /// Optional: pass (market, mark) to remargin matched shorts in real time.
    /// They occupy fixed account slots before any `remaining_accounts`.
    pub market: Option<Account<'info, Market>>,
    pub mark: Option<Account<'info, MarkState>>,
    // Maker `Position` accounts for every resting order this sweep consumes are
    // supplied (writable) via `remaining_accounts`, after the optional slots above.
}

/// Taker order that crosses the book immediately and never rests. `worst_price`
/// bounds slippage (0 disables); consumed makers' Positions go in remaining_accounts.
pub fn place_market_order<'info>(
    ctx: Context<'_, '_, 'info, 'info, PlaceMarketOrder<'info>>,
    side: Side,
    amount: u64,
    worst_price: u64,
) -> Result<()> {
    require!(amount > 0, CleaveError::ZeroAmount);
    let clock = Clock::get()?;
    require!(
        clock.unix_timestamp < ctx.accounts.order_book.expiry_ts,
        CleaveError::MarketExpired
    );
    require_fresh_commit(&ctx.accounts.order_book, clock.slot, clock.unix_timestamp)?;

    let book = &mut ctx.accounts.order_book;
    let taker = &mut ctx.accounts.position;
    let taker_key = taker.key();
    let taker_owner = taker.owner;

    // Deserialize the supplied maker positions, deduped by key (one order may be
    // hit per level but a maker can rest on several levels).
    let mut makers: Vec<Account<'info, Position>> = Vec::new();
    for ai in ctx.remaining_accounts {
        if *ai.key == taker_key || makers.iter().any(|m| m.key() == *ai.key) {
            continue;
        }
        let acc = Account::<Position>::try_from(ai)?;
        require!(acc.market == book.market, CleaveError::PositionMismatch);
        makers.push(acc);
    }

    let mut remaining_qty = amount;
    let mut filled_any = false;

    while remaining_qty > 0 {
        match side {
            Side::Buy => {
                let Some(best) = book.asks.first().copied() else { break };
                if worst_price != 0 {
                    require!(best.price <= worst_price, CleaveError::SlippageExceeded);
                }
                require!(best.owner != taker_owner, CleaveError::SelfTrade);
                let fill = remaining_qty.min(best.qty);
                let premium = fill.checked_mul(best.price).ok_or(CleaveError::MathOverflow)?;
                require!(taker.free() >= premium, CleaveError::InsufficientCollateral);
                let maker = makers
                    .iter_mut()
                    .find(|m| m.owner == best.owner)
                    .ok_or(CleaveError::MissingMakerAccount)?;
                apply_fill(book, taker, maker, fill, best.price, None, true)?;
                if book.asks[0].qty == fill {
                    book.asks.remove(0);
                } else {
                    book.asks[0].qty -= fill;
                }
                remaining_qty -= fill;
                filled_any = true;
            }
            Side::Sell => {
                let Some(best) = book.bids.first().copied() else { break };
                if worst_price != 0 {
                    require!(best.price >= worst_price, CleaveError::SlippageExceeded);
                }
                require!(best.owner != taker_owner, CleaveError::SelfTrade);
                let fill = remaining_qty.min(best.qty);
                // A taker sells down an existing long without short capacity
                // (netting close); only the residual beyond the long needs it.
                let short_needed = fill.saturating_sub(taker.long_size);
                require!(
                    taker.sellable_short() >= short_needed,
                    CleaveError::InsufficientShortCapacity
                );
                let maker = makers
                    .iter_mut()
                    .find(|m| m.owner == best.owner)
                    .ok_or(CleaveError::MissingMakerAccount)?;
                apply_fill(book, maker, taker, fill, best.price, Some(best.price), false)?;
                if book.bids[0].qty == fill {
                    book.bids.remove(0);
                } else {
                    book.bids[0].qty -= fill;
                }
                remaining_qty -= fill;
                filled_any = true;
            }
        }
    }

    require!(filled_any, CleaveError::NoLiquidity);

    // Real-time remargin of the short side (opt-in via the market/mark accounts):
    // makers are the shorts on a market buy, the taker is the short on a sell.
    if let Some((market, mark)) =
        margin_inputs(&ctx.accounts.market, &ctx.accounts.mark, book.market)?
    {
        let now = clock.unix_timestamp;
        match side {
            Side::Buy => {
                for maker in makers.iter_mut() {
                    remargin(market, mark, maker, now)?;
                }
            }
            Side::Sell => remargin(market, mark, taker, now)?,
        }
    }

    // Named accounts auto-persist on exit; maker positions must be written back
    // manually since they arrived as raw `remaining_accounts`.
    for maker in &makers {
        maker.exit(&crate::ID)?;
    }
    Ok(())
}
