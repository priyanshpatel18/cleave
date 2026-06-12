//! cleave-nuke: DESTRUCTIVE debug tool that closes EVERY discovered market.
//! Dry-run by default; requires --confirm to send transactions. NEVER run on mainnet.

use anyhow::{anyhow, Result};
use borsh::BorshDeserialize;
use cleave_backend_core::{
    init_tracing, markets, pda,
    rpc::{self, dual, load_keypair, load_keypair_from_path, DualRpc},
    sdk::{
        accounts::{OrderBook, Position, Settlement},
        instructions::{
            CancelOrder, CancelOrderInstructionArgs, ClosePosition, ExerciseLong, ForceSettle,
            ForceSettleInstructionArgs, ReleaseCollateral, SetPaused, SetPausedInstructionArgs,
            UndelegateBook, UndelegatePosition, Withdraw, WithdrawInstructionArgs,
        },
    },
    teardown,
};
use solana_address::{address, Address};
use solana_keypair::Keypair;
use solana_signer::Signer;

const MAGIC_PROGRAM: Address = address!("Magic11111111111111111111111111111111111111");
const MAGIC_CONTEXT: Address = address!("MagicContext1111111111111111111111111111111");
const TOKEN_PROGRAM: Address = address!("TokenkegQfeZyiNwAJbNbGKPFXCWuBvf9Ss623VQ5DA");

/// One wallet that may hold positions/orders: keypair + its USDC token account
/// (where its free collateral is returned during the drain).
struct NukeSigner {
    kp: Keypair,
    token: Option<Address>,
}

/// Load all MM wallets: CLEAVE_KEYPAIR + CLEAVE_MM2..MM6_KEYPAIR, each paired
/// with its token account (CLEAVE_MM{n}_TOKEN, falling back to CLEAVE_MM_TOKEN).
fn load_all_signers(main: Keypair) -> Vec<NukeSigner> {
    let env_addr = |var: &str| -> Option<Address> {
        std::env::var(var).ok().filter(|s| !s.is_empty()).and_then(|s| s.parse().ok())
    };
    let mut signers = vec![NukeSigner { kp: main, token: env_addr("CLEAVE_MM_TOKEN") }];
    for n in 2..=6usize {
        let var = format!("CLEAVE_MM{n}_KEYPAIR");
        if let Some(path) = std::env::var(&var).ok().filter(|s| !s.is_empty()) {
            match load_keypair_from_path(&path) {
                Ok(kp) => {
                    tracing::info!(var, pubkey = %kp.pubkey(), "nuke: loaded extra signer");
                    signers.push(NukeSigner {
                        kp,
                        token: env_addr(&format!("CLEAVE_MM{n}_TOKEN"))
                            .or_else(|| env_addr("CLEAVE_MM_TOKEN")),
                    });
                }
                Err(e) => tracing::warn!(var, err = %e, "nuke: skipping bad keypair"),
            }
        }
    }
    signers
}

/// Undelegate every signer's Position back to base. A still-delegated position
/// makes base-layer CancelOrder/Withdraw fail with AccountOwnedByWrongProgram (3007).
async fn undelegate_positions(rpc: &DualRpc, payer: &Keypair, market: &Address, signers: &[NukeSigner]) {
    let mut pending: Vec<(Address, Address)> = Vec::new(); // (owner, position)
    for s in signers {
        let owner = s.kp.pubkey();
        let position = pda::position_pda(market, &owner);
        let delegated = rpc
            .base
            .account(&position)
            .await
            .ok()
            .flatten()
            .map_or(false, |a| rpc::is_delegated(&a.owner));
        if !delegated {
            continue;
        }
        let ix = UndelegatePosition {
            payer: payer.pubkey(),
            position,
            magic_program: MAGIC_PROGRAM,
            magic_context: MAGIC_CONTEXT,
        }
        .instruction();
        match rpc.er.send_ixs(payer, &[ix]).await {
            Ok(_) => pending.push((owner, position)),
            Err(e) => {
                tracing::warn!(market = %market, %owner, err = %e, "nuke: undelegate_position failed")
            }
        }
    }
    for (owner, position) in pending {
        tracing::info!(market = %market, %owner, "nuke: waiting for position undelegation");
        teardown::wait_undelegated(&rpc.base, &position, "position").await;
    }
}

/// Cancel all resting orders in the book for every known signer (on base layer).
async fn drain_book_all_signers(rpc: &DualRpc, market: &Address, book: &Address, signers: &[NukeSigner]) {
    let acc = match rpc.base.account(book).await {
        Ok(Some(a)) => a,
        _ => return,
    };
    let book_data = match OrderBook::deserialize(&mut acc.data.as_slice()) {
        Ok(b) => b,
        Err(_) => return,
    };

    for s in signers {
        let owner = s.kp.pubkey();
        let position = pda::position_pda(market, &owner);
        let orders: Vec<u64> = book_data.bids.iter()
            .chain(book_data.asks.iter())
            .filter(|o| o.owner == owner && o.qty > 0)
            .map(|o| o.client_order_id)
            .collect();
        if orders.is_empty() {
            continue;
        }
        tracing::info!(market = %market, pubkey = %owner, count = orders.len(), "nuke: cancelling orders");
        for cid in orders {
            let ix = CancelOrder { trader: owner, order_book: *book, position }
                .instruction(CancelOrderInstructionArgs { client_order_id: cid });
            if let Err(e) = rpc.base.send_ixs(&s.kp, &[ix]).await {
                tracing::warn!(market = %market, id = cid, err = %e, "nuke: cancel order failed");
            }
        }
    }
}

/// Force-settle the market at strike (zero intrinsic value, writers refunded).
/// Unexpired markets are paused first: force_settle requires expired-or-paused.
async fn ensure_settled(rpc: &DualRpc, signer: &Keypair, m: &markets::MarketEntry) -> bool {
    let settled = match rpc.base.account(&m.pdas.settlement).await {
        Ok(Some(acc)) => Settlement::deserialize(&mut acc.data.as_slice())
            .map(|s| s.settled)
            .unwrap_or(false),
        Ok(None) => {
            tracing::warn!(market = %m.market, "nuke: no settlement account, cannot settle");
            return false;
        }
        Err(e) => {
            tracing::warn!(market = %m.market, err = %e, "nuke: settlement lookup failed");
            return false;
        }
    };
    if settled {
        return true;
    }

    let admin = signer.pubkey();
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0);
    if m.data.expiry_ts > now && !m.data.paused {
        let ix = SetPaused { admin, market: m.market }
            .instruction(SetPausedInstructionArgs { paused: true });
        if let Err(e) = rpc.base.send_ixs(signer, &[ix]).await {
            tracing::warn!(market = %m.market, err = %e, "nuke: pause before force_settle failed");
            return false;
        }
    }

    let ix = ForceSettle {
        admin,
        market: m.market,
        settlement: m.pdas.settlement,
        order_book: m.pdas.book,
    }
    .instruction(ForceSettleInstructionArgs { final_mark: m.data.strike });
    match rpc.base.send_ixs(signer, &[ix]).await {
        Ok(sig) => {
            tracing::info!(market = %m.market, %sig, final_mark = m.data.strike, "nuke: force-settled at strike");
            true
        }
        Err(e) => {
            tracing::warn!(market = %m.market, err = %e, "nuke: force_settle failed");
            false
        }
    }
}

/// Settle every signer's claims, withdraw free collateral, and close the Position
/// (CloseMarket needs an empty vault + zero OI). Wrong-mint signer accounts drain
/// to `fallback_token` instead.
async fn drain_positions(
    rpc: &DualRpc,
    market: &markets::MarketEntry,
    admin: &Address,
    signers: &[NukeSigner],
    fallback_token: Address,
    settled: bool,
) {
    for s in signers {
        let owner = s.kp.pubkey();
        let position = pda::position_pda(&market.market, &owner);
        let Ok(Some(acc)) = rpc.base.account(&position).await else { continue };
        let Ok(p) = Position::deserialize(&mut acc.data.as_slice()) else { continue };

        let mut token = fallback_token;
        if let Some(own) = s.token {
            if teardown::token_matches_mint(&rpc.base, &own, &market.data.collateral_mint).await {
                token = own;
            } else {
                tracing::warn!(market = %market.market, %owner,
                    "nuke: signer token account holds a different mint; draining to the admin token account");
            }
        }

        // Retire OI claims first (both require a settled market).
        if settled && p.long_size > 0 {
            let ix = ExerciseLong {
                owner,
                market: market.market,
                order_book: market.pdas.book,
                settlement: market.pdas.settlement,
                position,
                collateral_mint: market.data.collateral_mint,
                owner_token: token,
                vault: market.pdas.vault,
                token_program: TOKEN_PROGRAM,
            }
            .instruction();
            match rpc.base.send_ixs(&s.kp, &[ix]).await {
                Ok(_) => tracing::info!(market = %market.market, %owner, long = p.long_size, "nuke: long exercised"),
                Err(e) => tracing::warn!(market = %market.market, %owner, err = %e, "nuke: exercise_long failed"),
            }
        }
        if settled && p.short_size > 0 {
            let ix = ReleaseCollateral {
                owner,
                market: market.market,
                order_book: market.pdas.book,
                settlement: market.pdas.settlement,
                position,
                collateral_mint: market.data.collateral_mint,
                owner_token: token,
                vault: market.pdas.vault,
                token_program: TOKEN_PROGRAM,
            }
            .instruction();
            match rpc.base.send_ixs(&s.kp, &[ix]).await {
                Ok(_) => tracing::info!(market = %market.market, %owner, short = p.short_size, "nuke: short collateral released"),
                Err(e) => tracing::warn!(market = %market.market, %owner, err = %e, "nuke: release_collateral failed"),
            }
        }

        // Withdraw whatever free collateral remains (release already zeroes it).
        let free = match rpc.base.account(&position).await {
            Ok(Some(acc)) => Position::deserialize(&mut acc.data.as_slice())
                .map(|p| p.collateral.saturating_sub(p.locked).saturating_sub(p.premium_reserved))
                .unwrap_or(0),
            _ => 0,
        };
        if free > 0 {
            let ix = Withdraw {
                owner,
                market: market.market,
                position,
                collateral_mint: market.data.collateral_mint,
                owner_token: token,
                vault: market.pdas.vault,
                token_program: TOKEN_PROGRAM,
            }
            .instruction(WithdrawInstructionArgs { amount: free });
            match rpc.base.send_ixs(&s.kp, &[ix]).await {
                Ok(_) => tracing::info!(market = %market.market, %owner, amount = free, "nuke: MM collateral withdrawn"),
                Err(e) => tracing::warn!(market = %market.market, %owner, err = %e, "nuke: MM withdraw failed"),
            }
        }

        // close_position requires a fully flat position; failures are non-fatal.
        let ix = ClosePosition { owner, market: market.market, destination: *admin, position }
            .instruction();
        if let Err(e) = rpc.base.send_ixs(&s.kp, &[ix]).await {
            tracing::warn!(market = %market.market, %owner, err = %e, "nuke: MM close_position failed");
        }
    }
}

#[tokio::main]
async fn main() -> Result<()> {
    init_tracing("nuke");

    let args: Vec<String> = std::env::args().skip(1).collect();
    let confirmed = args.contains(&"--confirm".to_string());

    eprintln!();
    eprintln!("  ╔══════════════════════════════════════════════════════════╗");
    eprintln!("  ║  ⚠   WARNING: CLEAVE-NUKE - DEBUG ONLY              ⚠  ║");
    eprintln!("  ║                                                          ║");
    eprintln!("  ║  This will PERMANENTLY destroy every market on-chain:   ║");
    eprintln!("  ║   • cancel all resting orders                           ║");
    eprintln!("  ║   • undelegate all ER accounts (book, mark, positions)  ║");
    eprintln!("  ║   • withdraw collateral back to the admin token account ║");
    eprintln!("  ║   • close all PDAs (market, vault, book, settlement…)   ║");
    eprintln!("  ║                                                          ║");
    eprintln!("  ║  This action is IRREVERSIBLE. Do NOT run on mainnet.    ║");
    eprintln!("  ╚══════════════════════════════════════════════════════════╝");
    eprintln!();

    if !confirmed {
        eprintln!("  Dry-run mode: pass --confirm to actually send transactions.");
        eprintln!();
    }

    tracing::warn!("RUNNING IN NUKE MODE: all markets will be destroyed");

    let main_signer = load_keypair()?;
    let rpc = dual();
    let all_signers = load_all_signers(main_signer);
    let admin = all_signers[0].kp.pubkey();

    // Admin token accounts are matched per-market by mint (a fixed pick causes
    // WrongCollateralMint 6012). CLEAVE_NUKE_EXTRA_TOKENS adds legacy-mint accounts.
    let mut candidates: Vec<Address> = ["CLEAVE_KEEPER_TOKEN", "CLEAVE_MM_TOKEN"]
        .iter()
        .filter_map(|var| std::env::var(var).ok())
        .filter(|s| !s.is_empty())
        .filter_map(|s| s.parse().ok())
        .collect();
    if let Ok(extra) = std::env::var("CLEAVE_NUKE_EXTRA_TOKENS") {
        candidates.extend(extra.split(',').filter_map(|s| s.trim().parse::<Address>().ok()));
    }
    let mut admin_tokens: Vec<(Address, Address)> = Vec::new(); // (token, mint)
    for token in candidates {
        if admin_tokens.iter().any(|(t, _)| *t == token) {
            continue;
        }
        match rpc.base.token_account_info(&token).await {
            Ok(Some(t)) => admin_tokens.push((token, t.mint)),
            Ok(None) => tracing::warn!(%token, "nuke: configured token account does not exist"),
            Err(e) => tracing::warn!(%token, err = %e, "nuke: token account lookup failed"),
        }
    }
    if admin_tokens.is_empty() {
        return Err(anyhow!(
            "set CLEAVE_KEEPER_TOKEN or CLEAVE_MM_TOKEN to the admin USDC token account"
        ));
    }

    tracing::info!("nuke: loaded {} signer(s) for book drain", all_signers.len());

    let entries = markets::discover(&rpc.base).await?;
    if entries.is_empty() {
        eprintln!("  No markets found - nothing to do.");
        return Ok(());
    }

    eprintln!("  Found {} market(s) to close:", entries.len());
    for m in &entries {
        eprintln!("    • {} (expiry {})", m.market, m.data.expiry_ts);
    }
    eprintln!();

    if !confirmed {
        eprintln!("  Re-run with --confirm to proceed.");
        return Ok(());
    }

    let mut closed = 0usize;
    let mut failed = 0usize;

    for m in &entries {
        tracing::warn!(market = %m.market, "nuke: closing market");

        let admin_token = admin_tokens
            .iter()
            .find(|(_, mint)| *mint == m.data.collateral_mint)
            .map(|(t, _)| *t);
        let Some(admin_token) = admin_token else {
            tracing::warn!(
                market = %m.market, mint = %m.data.collateral_mint,
                "nuke: no configured admin token account matches this market's \
                 collateral mint; skipping (fix CLEAVE_KEEPER_TOKEN/CLEAVE_MM_TOKEN)"
            );
            failed += 1;
            continue;
        };

        // Undelegate the book first so orders can be cancelled and the account closed on base.
        let book_acc = rpc.base.account(&m.pdas.book).await?;
        if book_acc.map_or(false, |a| rpc::is_delegated(&a.owner)) {
            let ix = UndelegateBook {
                payer: admin,
                order_book: m.pdas.book,
                magic_program: MAGIC_PROGRAM,
                magic_context: MAGIC_CONTEXT,
            }
            .instruction();
            if let Err(e) = rpc.er.send_ixs(&all_signers[0].kp, &[ix]).await {
                tracing::warn!(market = %m.market, err = %e, "nuke: undelegate_book failed");
            } else {
                teardown::wait_undelegated(&rpc.base, &m.pdas.book, "book").await;
            }
        }

        // Positions must be back on base before base-layer cancels/withdraws work.
        undelegate_positions(&rpc, &all_signers[0].kp, &m.market, &all_signers).await;

        // Drain ALL resting orders from ALL known signers so close_order_book succeeds.
        drain_book_all_signers(&rpc, &m.market, &m.pdas.book, &all_signers).await;

        // Force-settle, then drain every signer's position so the vault empties
        // (CloseMarket requires an empty vault and zero OI).
        let settled = ensure_settled(&rpc, &all_signers[0].kp, m).await;
        drain_positions(&rpc, m, &admin, &all_signers, admin_token, settled).await;

        match teardown::close_market(&rpc.base, &rpc.er, &all_signers[0].kp, m, admin_token).await {
            Ok(()) => {
                tracing::info!(market = %m.market, "nuke: closed");
                closed += 1;
            }
            Err(e) => {
                tracing::warn!(market = %m.market, err = %e, "nuke: close failed");
                failed += 1;
            }
        }
    }

    eprintln!();
    eprintln!("  Nuke complete: {} closed, {} failed", closed, failed);
    if failed > 0 {
        eprintln!("  Re-run to retry any failed markets (teardown is idempotent).");
    }

    Ok(())
}
