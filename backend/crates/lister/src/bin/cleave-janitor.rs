//! One-shot admin janitor for parked markets — the manual `close_*` path the
//! settlement service points at when a series can never settle (too few TWAP
//! samples post-expiry). For each market it:
//!
//!   1. undelegates book/mark/admin-position off the ER if still delegated,
//!   2. withdraws the admin/MM position's collateral and closes the position,
//!   3. runs the close sequence: settlement, observations, mark, scheduler,
//!      book, insurance, then market+vault.
//!
//! Every close instruction is lossless by construction on-chain (refuses on
//! OI, resting orders, fees, token dust), so the worst a wrong invocation can
//! do is fail — it cannot orphan funds. Positions other than the admin's are
//! NOT touched; a market with third-party positions reports and skips.
//!
//!   cargo run -p cleave-lister --bin cleave-janitor -- <MARKET ...>
//!   cargo run -p cleave-lister --bin cleave-janitor -- --execute <MARKET ...>
//!
//! Dry-run by default: prints state and the planned steps, sends nothing.
//! Env: CLEAVE_KEYPAIR (must be the market admin), CLEAVE_MM_TOKEN (admin's
//! collateral token account, for withdraw/close_insurance), usual RPC vars.

use anyhow::{anyhow, bail, Context, Result};
use cleave_backend_core::{
    config, init_tracing, pda,
    rpc::{dual, load_keypair, DualRpc, Rpc},
    sdk::{
        accounts::{Market, Position},
        instructions::{
            CloseInsurance, CloseMark, CloseMarket, CloseObservations, CloseOrderBook,
            ClosePosition, CloseScheduler, CloseSettlement, UndelegateBook, UndelegateMark,
            UndelegatePosition, Withdraw, WithdrawInstructionArgs,
        },
    },
};
use cleave_sdk::generated::programs::CLEAVE_ID;
use solana_address::{address, Address};
use solana_keypair::Keypair;
use solana_signer::Signer;

const MAGIC_PROGRAM: Address = address!("Magic11111111111111111111111111111111111111");
const MAGIC_CONTEXT: Address = address!("MagicContext1111111111111111111111111111111");

struct Acct {
    exists: bool,
    delegated: bool,
    data: Vec<u8>,
}

async fn fetch(rpc: &Rpc, key: &Address) -> Result<Acct> {
    Ok(match rpc.account(key).await? {
        Some(a) => Acct { exists: true, delegated: a.owner != CLEAVE_ID, data: a.data },
        None => Acct { exists: false, delegated: false, data: vec![] },
    })
}

/// After an ER undelegate commits, base-layer ownership flips back to the
/// program. Poll for it (the magic context applies asynchronously).
async fn wait_undelegated(base: &Rpc, key: &Address, what: &str) -> Result<()> {
    for _ in 0..30 {
        if !fetch(base, key).await?.delegated {
            println!("    {what} undelegated on base");
            return Ok(());
        }
        tokio::time::sleep(std::time::Duration::from_secs(2)).await;
    }
    bail!("{what} still delegated after 60s — is the ER committing?")
}

async fn clean(rpc: &DualRpc, signer: &Keypair, market_key: Address, execute: bool) -> Result<()> {
    let admin = signer.pubkey();
    let base = &rpc.base;
    println!("== market {market_key}");

    let m_acc = fetch(base, &market_key).await?;
    if !m_acc.exists {
        println!("    market account gone — nothing to do");
        return Ok(());
    }
    let m = Market::from_bytes(&m_acc.data).context("decode Market")?;
    if m.admin != admin {
        bail!("admin mismatch: market admin {} vs CLEAVE_KEYPAIR {}", m.admin, admin);
    }
    println!(
        "    strike={} expiry_ts={} oi_long={} oi_short={}",
        m.strike, m.expiry_ts, m.open_interest_long, m.open_interest_short
    );

    let pdas = pda::derive_pdas(&market_key);
    let position_key = pda::position_pda(&market_key, &admin);
    let insurance_key = pda::insurance_pda(&market_key);

    // ---- 1. undelegate anything still on the ER ----
    let undelegations: Vec<(&str, Address, solana_instruction::Instruction)> = vec![
        ("book", pdas.book, UndelegateBook { payer: admin, order_book: pdas.book, magic_program: MAGIC_PROGRAM, magic_context: MAGIC_CONTEXT }.instruction()),
        ("mark", pdas.mark, UndelegateMark { payer: admin, mark: pdas.mark, magic_program: MAGIC_PROGRAM, magic_context: MAGIC_CONTEXT }.instruction()),
        ("position", position_key, UndelegatePosition { payer: admin, position: position_key, magic_program: MAGIC_PROGRAM, magic_context: MAGIC_CONTEXT }.instruction()),
    ];
    for (what, key, ix) in undelegations {
        let a = fetch(base, &key).await?;
        if a.exists && a.delegated {
            println!("    {what} is delegated -> undelegate on ER");
            if execute {
                rpc.er.send_ixs(signer, &[ix]).await.with_context(|| format!("undelegate {what}"))?;
                wait_undelegated(base, &key, what).await?;
            }
        }
    }

    // ---- 2. admin/MM position: withdraw collateral, then close ----
    let pos_acc = fetch(base, &position_key).await?;
    if pos_acc.exists {
        let p = Position::from_bytes(&pos_acc.data).context("decode Position")?;
        if p.long_size != 0 || p.short_size != 0 || p.committed_short != 0 {
            println!(
                "    !! admin position has size (long={} short={} committed={}) — close_position will refuse; skipping market",
                p.long_size, p.short_size, p.committed_short
            );
            return Ok(());
        }
        if p.collateral > 0 {
            let owner_token: Address = std::env::var("CLEAVE_MM_TOKEN")
                .ok()
                .filter(|v| !v.trim().is_empty())
                .ok_or_else(|| anyhow!("position holds {} micro collateral; set CLEAVE_MM_TOKEN to withdraw", p.collateral))?
                .trim()
                .parse()
                .map_err(|_| anyhow!("bad CLEAVE_MM_TOKEN"))?;
            let vault = fetch(base, &pdas.vault).await?;
            let token_program = base
                .account(&pdas.vault)
                .await?
                .map(|a| a.owner)
                .ok_or_else(|| anyhow!("vault missing but position has collateral"))?;
            let _ = vault;
            println!("    withdraw {} micro collateral -> {owner_token}", p.collateral);
            if execute {
                let ix = Withdraw {
                    owner: admin,
                    market: market_key,
                    position: position_key,
                    collateral_mint: m.collateral_mint,
                    owner_token,
                    vault: pdas.vault,
                    token_program,
                }
                .instruction(WithdrawInstructionArgs { amount: p.collateral });
                base.send_ixs(signer, &[ix]).await.context("withdraw")?;
            }
        }
        println!("    close_position");
        if execute {
            let ix = ClosePosition { owner: admin, market: market_key, destination: admin, position: position_key }.instruction();
            base.send_ixs(signer, &[ix]).await.context("close_position")?;
        }
    }

    // ---- 3. close everything the admin funded ----
    let mut closes: Vec<(&str, solana_instruction::Instruction)> = Vec::new();
    if fetch(base, &pdas.settlement).await?.exists {
        closes.push(("close_settlement", CloseSettlement { admin, market: market_key, settlement: pdas.settlement }.instruction()));
    }
    if fetch(base, &pdas.oracle).await?.exists {
        closes.push(("close_observations", CloseObservations { admin, market: market_key, observations: pdas.oracle }.instruction()));
    }
    if fetch(base, &pdas.mark).await?.exists {
        closes.push(("close_mark", CloseMark { admin, market: market_key, mark: pdas.mark }.instruction()));
    }
    if fetch(base, &pdas.scheduler).await?.exists {
        closes.push(("close_scheduler", CloseScheduler { admin, market: market_key, scheduler: pdas.scheduler }.instruction()));
    }
    if fetch(base, &pdas.book).await?.exists {
        closes.push(("close_order_book", CloseOrderBook { admin, market: market_key, order_book: pdas.book }.instruction()));
    }
    if fetch(base, &insurance_key).await?.exists {
        let admin_token: Address = std::env::var("CLEAVE_MM_TOKEN")
            .ok()
            .filter(|v| !v.trim().is_empty())
            .ok_or_else(|| anyhow!("insurance account exists; set CLEAVE_MM_TOKEN to absorb residue"))?
            .trim()
            .parse()
            .map_err(|_| anyhow!("bad CLEAVE_MM_TOKEN"))?;
        let token_program = base.account(&insurance_key).await?.map(|a| a.owner).unwrap();
        closes.push(("close_insurance", CloseInsurance { admin, market: market_key, collateral_mint: m.collateral_mint, admin_token, insurance: insurance_key, token_program }.instruction()));
    }
    {
        let token_program = base
            .account(&pdas.vault)
            .await?
            .map(|a| a.owner)
            .unwrap_or(address!("TokenkegQfeZyiNwAJbNbGKPFXCWuBvf9Ss623VQ5DA"));
        closes.push(("close_market", CloseMarket { admin, market: market_key, vault: pdas.vault, token_program }.instruction()));
    }

    for (what, ix) in closes {
        println!("    {what}");
        if execute {
            base.send_ixs(signer, &[ix]).await.context(what.to_string())?;
        }
    }
    println!("    {}", if execute { "CLOSED — rent refunded to admin" } else { "dry-run only; re-run with --execute" });
    Ok(())
}

#[tokio::main]
async fn main() -> Result<()> {
    init_tracing("janitor");
    let _ = config::keypair_path(); // surface the standard env in --help-style errors
    let signer = load_keypair()?;
    let rpc = dual();

    let mut args: Vec<String> = std::env::args().skip(1).collect();
    let execute = args.iter().any(|a| a == "--execute");
    args.retain(|a| a != "--execute");
    if args.is_empty() {
        bail!("usage: cleave-janitor [--execute] <MARKET_PUBKEY ...>");
    }

    for arg in args {
        let market: Address = arg.parse().map_err(|_| anyhow!("bad market pubkey: {arg}"))?;
        if let Err(e) = clean(&rpc, &signer, market, execute).await {
            println!("    ERROR: {e:#}");
        }
    }
    Ok(())
}
