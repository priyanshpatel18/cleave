//! CLEAVE market maker reference bot - quotes a symmetric ladder around each
//! market's mark on the ER hot path. Cancels the previous epoch's order ids and
//! places the current epoch's quotes. A kill switch (`CLEAVE_MM_PAUSED=1`)
//! cancels everything and places nothing.

// `quoter` is the public, fully-tested quoting SDK; `decode_client_order_id` is
// part of that API surface (used by callers/tests) even though the bot only
// encodes ids.
#[allow(dead_code)]
mod quoter;

use std::time::{SystemTime, UNIX_EPOCH};

use anyhow::Result;
use cleave_backend_core::{
    config, init_tracing,
    markets::{self, MarketEntry},
    pda,
    rpc::{self, dual, load_keypair, DualRpc, Rpc},
    teardown::wait_undelegated,
    sdk::{
        accounts::{MarkState, OrderBook, Position},
        instructions::{
            CancelOrder, CancelOrderInstructionArgs, DelegatePosition, Deposit,
            DepositInstructionArgs, InitializePosition, PlaceMarketOrder,
            PlaceMarketOrderInstructionArgs, PlaceOrder, PlaceOrderInstructionArgs,
            UndelegatePosition, Write, WriteInstructionArgs,
        },
        types::{OrderType, Side},
    },
};
use solana_address::{address, Address};
use solana_instruction::AccountMeta;
use solana_keypair::Keypair;
use solana_signer::Signer;

const SYSTEM_PROGRAM: Address = address!("11111111111111111111111111111111");
const TOKEN_PROGRAM: Address = address!("TokenkegQfeZyiNwAJbNbGKPFXCWuBvf9Ss623VQ5DA");
const MAGIC_PROGRAM: Address = address!("Magic11111111111111111111111111111111111111");
const MAGIC_CONTEXT: Address = address!("MagicContext1111111111111111111111111111111");

/// Make this market quotable for the MM key: initialize the Position if
/// missing, deposit collateral when configured (CLEAVE_MM_DEPOSIT_MICRO +
/// CLEAVE_MM_TOKEN, the MM's USDC token account), then delegate the Position
/// to the ER so `place_order` can mutate it on the hot path. Idempotent.
async fn ensure_position(
    rpc: &DualRpc,
    signer: &Keypair,
    m: &MarketEntry,
    want_collateral_micro: u64,
    topped: &mut std::collections::HashSet<Address>,
) -> bool {
    let owner = signer.pubkey();
    let position = pda::position_pda(&m.market, &owner);

    let acc = match rpc.base.account(&position).await {
        Ok(a) => a,
        Err(e) => {
            tracing::warn!(market = %m.market, err = %e, "position lookup failed");
            return false;
        }
    };

    if acc.is_none() {
        let mut ixs = vec![InitializePosition {
            owner,
            market: m.market,
            position,
            system_program: SYSTEM_PROGRAM,
        }
        .instruction()];

        let deposit_micro = config::env_num("CLEAVE_MM_DEPOSIT_MICRO", 0.0) as u64;
        let token: Option<Address> = std::env::var("CLEAVE_MM_TOKEN")
            .ok()
            .and_then(|s| s.parse().ok());
        match (deposit_micro, token) {
            (amount, Some(owner_token)) if amount > 0 => {
                // Pre-check the funding account: the deposit shares a tx with
                // the position init, so a wrong mint or short balance reverts
                // the whole bootstrap with an opaque on-chain error every tick.
                match rpc.base.token_account_info(&owner_token).await {
                    Ok(Some(t)) if t.mint != m.data.collateral_mint => {
                        tracing::warn!(
                            market = %m.market, token = %owner_token,
                            have_mint = %t.mint, want_mint = %m.data.collateral_mint,
                            "CLEAVE_MM_TOKEN holds the wrong mint - point it at a \
                             token account of the market's collateral mint"
                        );
                        return false;
                    }
                    Ok(Some(t)) if t.amount < amount => {
                        tracing::warn!(
                            market = %m.market, token = %owner_token,
                            balance_micro = t.amount, deposit_micro = amount,
                            "insufficient USDC for the configured deposit - fund \
                             the MM token account or lower CLEAVE_MM_DEPOSIT_MICRO"
                        );
                        return false;
                    }
                    Ok(None) => {
                        tracing::warn!(
                            market = %m.market, token = %owner_token,
                            "CLEAVE_MM_TOKEN account does not exist"
                        );
                        return false;
                    }
                    Err(e) => {
                        tracing::warn!(market = %m.market, err = %e, "MM token lookup failed; retrying next tick");
                        return false;
                    }
                    Ok(Some(_)) => {}
                }
                ixs.push(
                    Deposit {
                        owner,
                        market: m.market,
                        position,
                        collateral_mint: m.data.collateral_mint,
                        owner_token,
                        vault: m.pdas.vault,
                        token_program: TOKEN_PROGRAM,
                    }
                    .instruction(DepositInstructionArgs { amount }),
                );
            }
            (amount, None) if amount > 0 => {
                tracing::warn!("CLEAVE_MM_DEPOSIT_MICRO set but CLEAVE_MM_TOKEN missing; skipping deposit");
            }
            _ => {}
        }

        match rpc.base.send_ixs(signer, &ixs).await {
            Ok(sig) => tracing::info!(market = %m.market, %sig, "position initialized"),
            Err(e) => {
                tracing::warn!(market = %m.market, err = %e, "position init failed");
                return false;
            }
        }
    } else if rpc::is_delegated(&acc.as_ref().unwrap().owner) {
        // Position is already delegated to the ER. Ensure it carries enough free
        // collateral for the configured ladder; if not, top it up in place
        // (undelegate on ER → deposit on base → re-delegate) so big sizes don't
        // starve the short-capacity writes (Custom 6021/InsufficientShortCapacity).
        let free = decode_account::<Position>(&rpc.er, &position)
            .await
            .map(|p| {
                p.collateral
                    .saturating_sub(p.locked)
                    .saturating_sub(p.premium_reserved)
            })
            .unwrap_or(0);
        if free >= want_collateral_micro {
            return true; // delegated and sufficiently funded
        }

        // One top-up attempt per market per process - undelegating churns
        // delegation state and drops our quotes, so never loop on it.
        if topped.contains(&m.market) {
            return free > 0;
        }

        let shortfall = want_collateral_micro.saturating_sub(free);
        let token: Option<Address> = std::env::var("CLEAVE_MM_TOKEN")
            .ok()
            .and_then(|s| s.parse().ok());
        // Only undelegate if the funding account can actually cover the shortfall;
        // otherwise we'd thrash delegation state to no effect.
        let owner_token = match token {
            Some(t) => match rpc.base.token_account_info(&t).await {
                Ok(Some(ta)) if ta.mint == m.data.collateral_mint && ta.amount >= shortfall => t,
                _ => {
                    tracing::warn!(
                        market = %m.market, free, want = want_collateral_micro, shortfall,
                        "position under-funded for the ladder and CLEAVE_MM_TOKEN can't \
                         cover the shortfall - quoting thin; mint more collateral to it"
                    );
                    topped.insert(m.market);
                    return free > 0;
                }
            },
            None => {
                topped.insert(m.market);
                return free > 0;
            }
        };

        topped.insert(m.market);
        tracing::info!(market = %m.market, free, shortfall, "position: topping up collateral");

        let undeleg = UndelegatePosition {
            payer: owner,
            position,
            magic_program: MAGIC_PROGRAM,
            magic_context: MAGIC_CONTEXT,
        }
        .instruction();
        if let Err(e) = rpc.er.send_ixs(signer, &[undeleg]).await {
            tracing::warn!(market = %m.market, err = %e, "topup: undelegate failed");
            return free > 0;
        }
        wait_undelegated(&rpc.base, &position, "mm-position").await;

        let dep = Deposit {
            owner,
            market: m.market,
            position,
            collateral_mint: m.data.collateral_mint,
            owner_token,
            vault: m.pdas.vault,
            token_program: TOKEN_PROGRAM,
        }
        .instruction(DepositInstructionArgs { amount: shortfall });
        match rpc.base.send_ixs(signer, &[dep]).await {
            Ok(_) => tracing::info!(market = %m.market, amount = shortfall, "topup: deposited"),
            // Re-delegate regardless so the position is never stranded on base.
            Err(e) => tracing::warn!(market = %m.market, err = %e, "topup: deposit failed"),
        }

        let d = pda::delegation_accounts(&position);
        let redeleg = DelegatePosition {
            owner,
            market: m.market,
            buffer_position: d.buffer,
            delegation_record_position: d.record,
            delegation_metadata_position: d.metadata,
            position,
            owner_program: config::program_id(),
            delegation_program: config::delegation_program_id(),
            system_program: SYSTEM_PROGRAM,
        }
        .instruction();
        if let Err(e) = rpc.base.send_ixs(signer, &[redeleg]).await {
            tracing::warn!(market = %m.market, err = %e, "topup: re-delegate failed");
        }
        return false; // re-evaluate next tick once delegated + funded
    }

    // Delegate the position to the ER (required for ER-side order placement).
    let delegated = rpc
        .base
        .account(&position)
        .await
        .ok()
        .flatten()
        .map_or(false, |a| rpc::is_delegated(&a.owner));
    if !delegated {
        let d = pda::delegation_accounts(&position);
        let ix = DelegatePosition {
            owner,
            market: m.market,
            buffer_position: d.buffer,
            delegation_record_position: d.record,
            delegation_metadata_position: d.metadata,
            position,
            owner_program: config::program_id(),
            delegation_program: config::delegation_program_id(),
            system_program: SYSTEM_PROGRAM,
        }
        .instruction();
        match rpc.base.send_ixs(signer, &[ix]).await {
            Ok(sig) => tracing::info!(market = %m.market, %sig, "position delegated"),
            Err(e) => {
                tracing::warn!(market = %m.market, err = %e, "position delegation failed");
                return false;
            }
        }
    }
    true
}

use quoter::{client_order_id, Quoter};

fn now_ts() -> i64 {
    SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_secs() as i64
}

async fn decode_account<T: borsh::BorshDeserialize>(rpc: &Rpc, key: &Address) -> Option<T> {
    let acc = rpc.account(key).await.ok()??;
    T::deserialize(&mut acc.data.as_slice()).ok()
}

fn side_of(s: u8) -> Side {
    match s {
        0 => Side::Buy,
        _ => Side::Sell,
    }
}

/// Cancel all resting orders owned by this signer in the given market's book.
/// Used on startup (stale orders from previous runs) and on expiry detection.
/// Sends to `rpc` - pass `er` while book is delegated, `base` after undelegation.
async fn cancel_all_my_orders(rpc: &Rpc, signer: &Keypair, m: &MarketEntry) {
    let owner = signer.pubkey();
    let position = pda::position_pda(&m.market, &owner);
    let Some(book) = decode_account::<OrderBook>(rpc, &m.pdas.book).await else { return };
    let orders: Vec<u64> = book.bids.iter()
        .chain(book.asks.iter())
        .filter(|o| o.owner == owner && o.qty > 0)
        .map(|o| o.client_order_id)
        .collect();
    if orders.is_empty() {
        return;
    }
    tracing::info!(market = %m.market, count = orders.len(), "mm: cancelling stale orders");
    for cid in orders {
        let ix = CancelOrder { trader: owner, order_book: m.pdas.book, position }
            .instruction(CancelOrderInstructionArgs { client_order_id: cid });
        let _ = rpc.send_ixs(signer, &[ix]).await;
    }
}

/// Taker tick (CLEAVE_MM_MODE=taker): sweep the top of the ask side with a
/// small market BUY. Sells need pre-written short capacity on-chain, so the
/// flow bot only buys - realistic retail flow for hourly calls, and it loads
/// the makers with shorts, the inventory their quotes are there to warehouse.
///
/// `place_market_order` mutates every consumed maker's Position, so each
/// unique maker owner's position PDA goes in as a writable remaining account;
/// market + mark fill the optional remargin slots.
async fn taker_tick(rpc: &DualRpc, signer: &Keypair, m: &MarketEntry, size_micro: u64) {
    let Some(book) = decode_account::<OrderBook>(&rpc.er, &m.pdas.book).await else {
        return;
    };

    let mut want = size_micro;
    let mut makers: Vec<Address> = Vec::new();
    let mut worst = 0u64;
    for o in &book.asks {
        if want == 0 {
            break;
        }
        if o.owner == signer.pubkey() {
            break; // program rejects self-trades; stop at our own quote
        }
        if !makers.contains(&o.owner) {
            makers.push(o.owner);
        }
        worst = o.price;
        want = want.saturating_sub(o.qty);
    }
    if makers.is_empty() {
        return; // nobody else quoting (yet)
    }
    let amount = size_micro - want; // only what the book can actually fill

    let metas: Vec<AccountMeta> = makers
        .iter()
        .map(|owner| AccountMeta::new(pda::position_pda(&m.market, owner), false))
        .collect();
    let position = pda::position_pda(&m.market, &signer.pubkey());
    let ix = PlaceMarketOrder {
        trader: signer.pubkey(),
        order_book: m.pdas.book,
        position,
        market: Some(m.market),
        mark: Some(m.pdas.mark),
    }
    .instruction_with_remaining_accounts(
        PlaceMarketOrderInstructionArgs {
            side: Side::Buy,
            amount,
            // 5% above the worst level we plan to consume.
            worst_price: worst.saturating_add(worst / 20),
        },
        &metas,
    );
    match rpc.er.send_ixs(signer, &[ix]).await {
        Ok(_) => {
            tracing::info!(market = %m.market, amount, worst, makers = makers.len(), "taker buy filled")
        }
        Err(e) => tracing::warn!(market = %m.market, err = %e, "taker buy failed"),
    }
}

#[tokio::main]
async fn main() -> Result<()> {
    init_tracing("mm");
    let rpc = dual();
    let signer = load_keypair()?;
    let interval = config::env_num("CLEAVE_MM_INTERVAL_MS", 1000.0) as u64;

    let q = Quoter {
        spread_bps: config::env_num("CLEAVE_MM_SPREAD_BPS", 40.0) as u64,
        size_micro: config::env_num("CLEAVE_MM_SIZE_MICRO", 1.0) as u64,
        levels: config::env_num("CLEAVE_MM_LEVELS", 3.0) as u64,
        tick_bps: config::env_num("CLEAVE_MM_TICK_BPS", 10.0) as u64,
        inv_skew_bps: config::env_num("CLEAVE_MM_INV_SKEW_BPS", 5.0) as u64,
    };

    // maker (default) quotes a ladder; taker generates retail-style flow by
    // market-buying small size off the book every tick. Order amounts are
    // WHOLE contracts on-chain (premium = amount × price micro-USDC).
    let taker_mode = std::env::var("CLEAVE_MM_MODE").map(|v| v == "taker").unwrap_or(false);
    let taker_size = config::env_num("CLEAVE_MM_TAKER_SIZE", 1.0) as u64;

    let rediscover_ms = config::env_num("CLEAVE_DISCOVERY_INTERVAL_MS", 60_000.0) as u64;
    let mut entries = markets::discover(&rpc.base).await?;
    let mut last_discover = std::time::Instant::now();
    tracing::info!(markets = entries.len(), mode = if taker_mode { "taker" } else { "maker" }, "mm started");

    // Markets whose Position is initialized + delegated for this key.
    let mut ready: std::collections::HashSet<Address> = std::collections::HashSet::new();
    // Markets where we've already run the expiry order-cancellation sweep.
    let mut expiry_cleaned: std::collections::HashSet<Address> = std::collections::HashSet::new();
    // Markets we've already attempted a collateral top-up for (one cycle each).
    let mut topped: std::collections::HashSet<Address> = std::collections::HashSet::new();
    // Per-market resting ladder: (side, level) -> the client_order_id we last
    // placed for that slot. Drives the diff-requote so unchanged levels are left
    // alone instead of being cancelled and re-placed every tick.
    let mut ladders: std::collections::HashMap<Address, std::collections::HashMap<(u8, u64), u64>> =
        std::collections::HashMap::new();
    // Monotonic counter used only to mint unique client_order_ids; advances each
    // tick so a replaced level's new order never collides with the old one.
    let mut epoch: u64 = now_ts() as u64;

    loop {
        // Pick up newly listed series without a restart.
        if last_discover.elapsed().as_millis() as u64 >= rediscover_ms {
            match markets::discover(&rpc.base).await {
                Ok(e) => entries = e,
                Err(e) => tracing::warn!(err = %e, "re-discovery failed"),
            }
            last_discover = std::time::Instant::now();
        }

        let paused = std::env::var("CLEAVE_MM_PAUSED").map(|v| v == "1").unwrap_or(false);
        epoch = epoch.wrapping_add(1);

        for m in &entries {
            if m.data.expiry_ts <= now_ts() {
                // Cancel any orders we still have in an expired market's book
                // (book is on ER until settlement undelegates it).
                if ready.contains(&m.market) && !expiry_cleaned.contains(&m.market) {
                    cancel_all_my_orders(&rpc.er, &signer, m).await;
                    expiry_cleaned.insert(m.market);
                    ladders.remove(&m.market);
                }
                continue;
            }
            // Warm standby (next expiry, paused by the lister): deposits are
            // paused-gated on-chain, so bootstrapping would fail every tick.
            // Skip until the lister unpauses it at the rollover handoff;
            // discovery refreshes `paused` within a minute.
            if m.data.paused {
                continue;
            }
            if !ready.contains(&m.market) {
                // Collateral the configured ladder needs: every ask level must be
                // backed by written short capacity (~strike per contract), plus a
                // 20% cushion for bid premium + fees. Drives the bootstrap top-up.
                let collateral_per_contract = m
                    .data
                    .strike
                    .saturating_mul(m.data.contract_size)
                    / config::SCALE_UNIT;
                let ask_need = q
                    .levels
                    .saturating_mul(q.size_micro)
                    .saturating_mul(collateral_per_contract);
                let want_collateral = ask_need.saturating_add(ask_need / 5);
                if ensure_position(&rpc, &signer, m, want_collateral, &mut topped).await {
                    // Cancel any stale orders from a previous run before quoting.
                    cancel_all_my_orders(&rpc.er, &signer, m).await;
                    ready.insert(m.market);
                } else {
                    continue;
                }
            }

            if taker_mode {
                if !paused {
                    taker_tick(&rpc, &signer, m, taker_size).await;
                }
                continue;
            }

            // Diff-requote: keep resting quotes whose price hasn't moved and only
            // (re)place the levels that changed or got filled, placing the new
            // order before cancelling the old so a level never goes empty. Keeps
            // the book at full depth between ticks instead of sawtoothing.
            let owner = signer.pubkey();
            let position = pda::position_pda(&m.market, &owner);
            let ladder = ladders.entry(m.market).or_default();

            if paused {
                // Kill switch: pull every resting quote and forget the ladder.
                for (_, id) in ladder.drain() {
                    let ix = CancelOrder { trader: owner, order_book: m.pdas.book, position }
                        .instruction(CancelOrderInstructionArgs { client_order_id: id });
                    let _ = rpc.er.send_ixs(&signer, &[ix]).await;
                }
                continue;
            }

            // Which of our ids are actually resting, and at what price. A slot
            // whose tracked id is absent here was filled - we re-post it, so depth
            // self-heals after trades instead of decaying.
            let live: std::collections::HashMap<u64, u64> =
                decode_account::<OrderBook>(&rpc.er, &m.pdas.book)
                    .await
                    .map(|b| {
                        b.bids
                            .iter()
                            .chain(b.asks.iter())
                            .filter(|o| o.owner == owner && o.qty > 0)
                            .map(|o| (o.client_order_id, o.price))
                            .collect()
                    })
                    .unwrap_or_default();

            // Mark price drives the ladder. Inventory = net long - short.
            let mark_price = decode_account::<MarkState>(&rpc.er, &m.pdas.mark)
                .await
                .map(|x| x.mark_price)
                .unwrap_or(0);
            let pos_state = decode_account::<Position>(&rpc.er, &position).await;

            let inventory: i128 = pos_state.as_ref()
                .map(|p| p.long_size as i128 - p.short_size as i128)
                .unwrap_or(0);
            // Free collateral = collateral − locked − premium_reserved
            let free_collateral: u64 = pos_state.as_ref()
                .map(|p| {
                    p.collateral
                        .saturating_sub(p.locked)
                        .saturating_sub(p.premium_reserved)
                })
                .unwrap_or(0);
            // Sellable capacity = short_size − committed_short − resting_sell
            let sellable: u64 = pos_state.as_ref()
                .map(|p| {
                    p.short_size
                        .saturating_sub(p.committed_short)
                        .saturating_sub(p.resting_sell)
                })
                .unwrap_or(0);

            let quotes = q.quotes(mark_price, inventory);
            if quotes.is_empty() {
                continue; // no mark yet - leave resting quotes in place
            }

            // Collateral cost to write one contract: strike × contract_size / SCALE_UNIT.
            let collateral_per_contract: u64 = m.data.strike
                .saturating_mul(m.data.contract_size)
                / config::SCALE_UNIT;

            // How many ask slots need short capacity?
            let ask_count = quotes.iter().filter(|qt| qt.side != 0).count() as u64;
            let total_ask_qty = ask_count.saturating_mul(q.size_micro);

            // Ensure enough written short capacity for all asks this epoch.
            if total_ask_qty > sellable {
                let to_write = total_ask_qty - sellable;
                let write_cost = collateral_per_contract.saturating_mul(to_write);
                if write_cost > 0 && write_cost <= free_collateral {
                    let ix = Write {
                        owner: signer.pubkey(),
                        market: m.market,
                        position,
                    }
                    .instruction(WriteInstructionArgs { amount: to_write });
                    if let Err(e) = rpc.er.send_ixs(&signer, &[ix]).await {
                        tracing::warn!(market = %m.market, err = %e, "write_position failed");
                    }
                } else if write_cost > 0 {
                    tracing::warn!(
                        market = %m.market,
                        free = free_collateral,
                        write_cost,
                        collateral_per_contract,
                        "insufficient collateral to write short capacity; \
                         fund position with at least {write_cost} micro-USDC more"
                    );
                }
            }

            // Track per-side level index so each (side, level) slot is stable.
            let mut bid_level = 0u64;
            let mut ask_level = 0u64;
            for quote in &quotes {
                let level = if quote.side == 0 {
                    let l = bid_level;
                    bid_level += 1;
                    l
                } else {
                    let l = ask_level;
                    ask_level += 1;
                    l
                };
                let slot = (quote.side, level);
                let cur = ladder.get(&slot).copied();
                // Already resting at the target price? Leave it - no churn.
                if cur.and_then(|id| live.get(&id).copied()) == Some(quote.price_micro) {
                    continue;
                }
                // Skip bids we can't afford: premium = amount × price micro-USDC.
                // Leave any existing order for the slot in place rather than pull it.
                if quote.side == 0 {
                    let premium = q.size_micro.saturating_mul(quote.price_micro);
                    if premium > free_collateral {
                        tracing::warn!(
                            market = %m.market,
                            free = free_collateral,
                            premium,
                            "skipping bid: insufficient free collateral for premium"
                        );
                        continue;
                    }
                }
                // Place the replacement FIRST so the level never empties, then
                // retire the prior order for this slot if it's still resting.
                let id = client_order_id(quote.side, level, epoch);
                let ix = PlaceOrder {
                    trader: owner,
                    order_book: m.pdas.book,
                    position,
                }
                .instruction(PlaceOrderInstructionArgs {
                    side: side_of(quote.side),
                    order_type: OrderType::Limit,
                    amount: quote.qty_micro,
                    price: quote.price_micro,
                    client_order_id: id,
                });
                if let Err(e) = rpc.er.send_ixs(&signer, &[ix]).await {
                    tracing::warn!(market = %m.market, err = %e, "place_order failed");
                    continue; // keep the old order + ladder entry for next tick
                }
                ladder.insert(slot, id);
                if let Some(old) = cur {
                    if old != id && live.contains_key(&old) {
                        let ix = CancelOrder { trader: owner, order_book: m.pdas.book, position }
                            .instruction(CancelOrderInstructionArgs { client_order_id: old });
                        let _ = rpc.er.send_ixs(&signer, &[ix]).await;
                    }
                }
            }
            tracing::debug!(
                market = %m.market,
                mark = mark_price,
                inventory,
                free = free_collateral,
                sellable,
                resting = live.len(),
                "quotes diffed"
            );
        }
        tokio::time::sleep(std::time::Duration::from_millis(interval)).await;
    }
}
