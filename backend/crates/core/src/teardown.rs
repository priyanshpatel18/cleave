//! Market teardown: full close sequence for an expired/unsettleable market.
//! Used by the settlement service and the nuke / close-market admin tools.

use anyhow::Result;
use borsh::BorshDeserialize;
use solana_address::{address, Address};
use solana_keypair::Keypair;
use solana_signer::Signer;

use crate::{
    markets::MarketEntry,
    pda,
    rpc::{self, Rpc},
    sdk::{
        accounts::{OrderBook, Position},
        instructions::{
            AdminNukeMarket, CancelOrder, CancelOrderInstructionArgs, ClaimFees, CloseInsurance,
            CloseMark, CloseMarket, CloseObservations, CloseOrderBook, ClosePosition,
            CloseScheduler, CloseSettlement, UndelegateMark, UndelegatePosition, Withdraw,
            WithdrawInstructionArgs,
        },
    },
};

const TOKEN_PROGRAM: Address = address!("TokenkegQfeZyiNwAJbNbGKPFXCWuBvf9Ss623VQ5DA");
const MAGIC_PROGRAM: Address = address!("Magic11111111111111111111111111111111111111");
const MAGIC_CONTEXT: Address = address!("MagicContext1111111111111111111111111111111");

/// Poll base until `account` is no longer owned by the delegation program.
pub async fn wait_undelegated(base: &Rpc, account: &Address, label: &str) {
    for i in 0..30u32 {
        match base.account(account).await {
            Ok(acc) if acc.as_ref().map_or(true, |a| !rpc::is_delegated(&a.owner)) => {
                tracing::debug!(label, secs = i * 2, "undelegated");
                return;
            }
            _ => tokio::time::sleep(std::time::Duration::from_secs(2)).await,
        }
    }
    tracing::warn!(label, "account still delegated after 60s, continuing anyway");
}

/// True when `token` exists and holds the market's collateral mint.
/// A wrong-mint account guarantees a WrongCollateralMint revert; check up front.
pub async fn token_matches_mint(base: &Rpc, token: &Address, mint: &Address) -> bool {
    match base.token_account_info(token).await {
        Ok(Some(t)) if t.mint == *mint => true,
        Ok(Some(t)) => {
            tracing::warn!(
                %token, have_mint = %t.mint, want_mint = %mint,
                "token account holds the wrong mint; point CLEAVE_KEEPER_TOKEN \
                 (or CLEAVE_MM_TOKEN) at an account of the market's collateral mint"
            );
            false
        }
        Ok(None) => {
            tracing::warn!(%token, "token account does not exist");
            false
        }
        Err(e) => {
            tracing::warn!(%token, err = %e, "token account lookup failed");
            false
        }
    }
}

/// Full teardown of a market. Steps are best-effort so partial runs converge on retry.
/// Prerequisite: the book must already be undelegated to base; position + mark are handled here.
pub async fn close_market(
    base: &Rpc,
    er: &Rpc,
    signer: &Keypair,
    m: &MarketEntry,
    admin_token: Address,
) -> Result<()> {
    let admin = signer.pubkey();
    let position = pda::position_pda(&m.market, &admin);
    let insurance = pda::insurance_pda(&m.market);

    tracing::info!(market = %m.market, "teardown: starting");

    // 1. Undelegate position (if delegated to ER)
    if let Ok(Some(acc)) = base.account(&position).await {
        if rpc::is_delegated(&acc.owner) {
            let ix = UndelegatePosition {
                payer: admin,
                position,
                magic_program: MAGIC_PROGRAM,
                magic_context: MAGIC_CONTEXT,
            }
            .instruction();
            if let Err(e) = er.send_ixs(signer, &[ix]).await {
                tracing::warn!(market = %m.market, err = %e, "teardown: undelegate_position failed");
            } else {
                wait_undelegated(base, &position, "position").await;
            }
        }
    }

    // 2. Undelegate mark (if delegated to ER)
    if let Ok(Some(acc)) = base.account(&m.pdas.mark).await {
        if rpc::is_delegated(&acc.owner) {
            let ix = UndelegateMark {
                payer: admin,
                mark: m.pdas.mark,
                magic_program: MAGIC_PROGRAM,
                magic_context: MAGIC_CONTEXT,
            }
            .instruction();
            if let Err(e) = er.send_ixs(signer, &[ix]).await {
                tracing::warn!(market = %m.market, err = %e, "teardown: undelegate_mark failed");
            } else {
                wait_undelegated(base, &m.pdas.mark, "mark").await;
            }
        }
    }

    // 3. Cancel resting admin orders (close_order_book requires empty bids+asks).
    //    NOTE: o.owner is the trader's pubkey, NOT the position PDA.
    if let Ok(Some(acc)) = base.account(&m.pdas.book).await {
        if let Ok(book) = OrderBook::deserialize(&mut acc.data.as_slice()) {
            let all_orders: Vec<_> = book.bids.iter().chain(book.asks.iter())
                .filter(|o| o.owner == admin && o.qty > 0)
                .map(|o| o.client_order_id)
                .collect();
            for cid in all_orders {
                let ix = CancelOrder {
                    trader: admin,
                    order_book: m.pdas.book,
                    position,
                }
                .instruction(CancelOrderInstructionArgs { client_order_id: cid });
                if let Err(e) = base.send_ixs(signer, &[ix]).await {
                    tracing::warn!(market = %m.market, id = cid, err = %e, "teardown: cancel order failed");
                }
            }
        }
    }

    // Withdraw + fee-claim constrain the token account's mint; verify once
    // and skip those steps instead of sending guaranteed reverts.
    let admin_token_ok = token_matches_mint(base, &admin_token, &m.data.collateral_mint).await;

    // 4. Withdraw admin's free collateral from position
    if let Ok(Some(acc)) = base.account(&position).await {
        if let Ok(p) = Position::deserialize(&mut acc.data.as_slice()) {
            let free = p.collateral.saturating_sub(p.locked).saturating_sub(p.premium_reserved);
            if free > 0 && admin_token_ok {
                let ix = Withdraw {
                    owner: admin,
                    market: m.market,
                    position,
                    collateral_mint: m.data.collateral_mint,
                    owner_token: admin_token,
                    vault: m.pdas.vault,
                    token_program: TOKEN_PROGRAM,
                }
                .instruction(WithdrawInstructionArgs { amount: free });
                if let Err(e) = base.send_ixs(signer, &[ix]).await {
                    tracing::warn!(market = %m.market, err = %e, "teardown: withdraw failed");
                } else {
                    tracing::info!(market = %m.market, amount = free, "teardown: collateral withdrawn");
                }
            }
        }
    }

    // 5. Close position
    if base.account(&position).await?.is_some() {
        let ix = ClosePosition { owner: admin, market: m.market, destination: admin, position }
            .instruction();
        if let Err(e) = base.send_ixs(signer, &[ix]).await {
            tracing::warn!(market = %m.market, err = %e, "teardown: close_position failed");
        }
    }

    // 6. Close order book: requires empty bids/asks, zero OI, AND zero
    //    unclaimed protocol fees, so claim fees first when present.
    //    If that fails (e.g. OI stuck due to delegated positions), fall back to
    //    admin_nuke_market which force-zeroes OI, drains the vault, and closes the book.
    let book_closed = match base.account(&m.pdas.book).await {
        Ok(None) => true, // already gone
        Ok(Some(acc)) => {
            if let Ok(book) = OrderBook::deserialize(&mut acc.data.as_slice()) {
                if book.protocol_fees > 0 && admin_token_ok {
                    let ix = ClaimFees {
                        admin,
                        market: m.market,
                        order_book: m.pdas.book,
                        collateral_mint: m.data.collateral_mint,
                        admin_token,
                        vault: m.pdas.vault,
                        token_program: TOKEN_PROGRAM,
                    }
                    .instruction();
                    match base.send_ixs(signer, &[ix]).await {
                        Ok(_) => tracing::info!(market = %m.market, fees = book.protocol_fees, "teardown: protocol fees claimed"),
                        Err(e) => tracing::warn!(market = %m.market, err = %e, "teardown: claim_fees failed"),
                    }
                }
            }
            let ix = CloseOrderBook { admin, market: m.market, order_book: m.pdas.book }.instruction();
            match base.send_ixs(signer, &[ix]).await {
                Ok(_) => true,
                Err(e) if admin_token_ok => {
                    tracing::warn!(market = %m.market, err = %e, "teardown: close_order_book failed, attempting admin_nuke_market");
                    let ix = AdminNukeMarket {
                        admin,
                        market: m.market,
                        order_book: m.pdas.book,
                        vault: m.pdas.vault,
                        admin_token,
                        collateral_mint: m.data.collateral_mint,
                        token_program: TOKEN_PROGRAM,
                    }
                    .instruction();
                    match base.send_ixs(signer, &[ix]).await {
                        Ok(_) => {
                            tracing::info!(market = %m.market, "teardown: admin_nuke_market succeeded (OI zeroed, vault drained)");
                            true
                        }
                        Err(e2) => {
                            tracing::warn!(market = %m.market, err = %e2, "teardown: admin_nuke_market failed");
                            false
                        }
                    }
                }
                Err(e) => {
                    tracing::warn!(market = %m.market, err = %e, "teardown: close_order_book failed (no admin token to nuke)");
                    false
                }
            }
        }
        Err(e) => {
            tracing::warn!(market = %m.market, err = %e, "teardown: book account read failed");
            false
        }
    };
    if !book_closed {
        anyhow::bail!(
            "book for {} could not be closed (resting orders, open interest, or \
             unclaimed fees); drain all orders first (cleave-nuke with all MM \
             keypairs set) and retry",
            m.market
        );
    }

    // 7. Close settlement
    if base.account(&m.pdas.settlement).await?.is_some() {
        let ix = CloseSettlement { admin, market: m.market, settlement: m.pdas.settlement }
            .instruction();
        if let Err(e) = base.send_ixs(signer, &[ix]).await {
            tracing::warn!(market = %m.market, err = %e, "teardown: close_settlement failed");
        }
    }

    // 8. Close oracle observations
    if base.account(&m.pdas.oracle).await?.is_some() {
        let ix = CloseObservations { admin, market: m.market, observations: m.pdas.oracle }
            .instruction();
        if let Err(e) = base.send_ixs(signer, &[ix]).await {
            tracing::warn!(market = %m.market, err = %e, "teardown: close_observations failed");
        }
    }

    // 9. Close mark state
    if base.account(&m.pdas.mark).await?.is_some() {
        let ix = CloseMark { admin, market: m.market, mark: m.pdas.mark }.instruction();
        if let Err(e) = base.send_ixs(signer, &[ix]).await {
            tracing::warn!(market = %m.market, err = %e, "teardown: close_mark failed");
        }
    }

    // 10. Close scheduler
    if base.account(&m.pdas.scheduler).await?.is_some() {
        let ix = CloseScheduler { admin, market: m.market, scheduler: m.pdas.scheduler }
            .instruction();
        if let Err(e) = base.send_ixs(signer, &[ix]).await {
            tracing::warn!(market = %m.market, err = %e, "teardown: close_scheduler failed");
        }
    }

    // 11. Close insurance (drains residual balance then closes SPL account)
    if base.account(&insurance).await?.is_some() {
        let ix = CloseInsurance {
            admin,
            market: m.market,
            collateral_mint: m.data.collateral_mint,
            admin_token,
            insurance,
            token_program: TOKEN_PROGRAM,
        }
        .instruction();
        if let Err(e) = base.send_ixs(signer, &[ix]).await {
            tracing::warn!(market = %m.market, err = %e, "teardown: close_insurance failed");
        }
    }

    // 12. Close market + vault (vault must be empty; market OI must be 0)
    let ix = CloseMarket {
        admin,
        market: m.market,
        vault: m.pdas.vault,
        token_program: TOKEN_PROGRAM,
    }
    .instruction();
    match base.send_ixs(signer, &[ix]).await {
        Ok(sig) => tracing::info!(market = %m.market, %sig, "teardown: market closed"),
        Err(e) => tracing::warn!(market = %m.market, err = %e, "teardown: close_market failed"),
    }

    Ok(())
}
