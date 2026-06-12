//! One-shot repair tool: undelegate a MM position off the ER, deposit fresh
//! collateral on the base layer, then re-delegate it. Use when a position was
//! initialized with zero collateral and every `place_order` reverts with 6006
//! (InsufficientCollateral).
//!
//!   cargo run -p cleave-lister --bin cleave-fund-position -- \
//!       --market  <MARKET_PUBKEY>   \
//!       --amount  <MICRO_USDC>       \
//!       --token   <MM_TOKEN_ACCOUNT>
//!
//! Dry-run by default; add --execute to send transactions.
//! Env: CLEAVE_KEYPAIR, the usual CLEAVE_BASE_RPC / CLEAVE_ER_RPC vars.

use anyhow::{anyhow, bail, Context, Result};
use cleave_backend_core::{
    config, init_tracing, pda,
    rpc::{self, dual, load_keypair},
    sdk::{
        accounts::Position,
        instructions::{
            DelegatePosition, Deposit, DepositInstructionArgs, UndelegatePosition,
        },
    },
};
use solana_address::{address, Address};
use solana_keypair::Keypair;
use solana_signer::Signer;

const SYSTEM_PROGRAM: Address = address!("11111111111111111111111111111111");
const MAGIC_PROGRAM: Address = address!("Magic11111111111111111111111111111111111111");
const MAGIC_CONTEXT: Address = address!("MagicContext1111111111111111111111111111111");
const TOKEN_PROGRAM: Address = address!("TokenkegQfeZyiNwAJbNbGKPFXCWuBvf9Ss623VQ5DA");

/// Poll base until the position owner flips back from the delegation program.
async fn wait_undelegated(rpc: &cleave_backend_core::rpc::Rpc, position: &Address) -> Result<()> {
    for i in 0..30 {
        let acc = rpc.account(position).await.context("poll base")?;
        let delegated = acc.map_or(false, |a| rpc::is_delegated(&a.owner));
        if !delegated {
            println!("  [{}s] position back on base", i * 2);
            return Ok(());
        }
        tokio::time::sleep(std::time::Duration::from_secs(2)).await;
    }
    bail!("position still delegated after 60s - is the ER committing state?")
}

async fn run(
    rpc: &cleave_backend_core::rpc::DualRpc,
    signer: &Keypair,
    market_key: Address,
    amount: u64,
    owner_token: Address,
    execute: bool,
) -> Result<()> {
    let owner = signer.pubkey();
    let position = pda::position_pda(&market_key, &owner);
    let base = &rpc.base;

    println!("market   : {market_key}");
    println!("position : {position}");
    println!("owner    : {owner}");

    // --- inspect current state ---
    let acc = base.account(&position).await.context("lookup position")?
        .ok_or_else(|| anyhow!("position account not found - run the MM first to initialize it"))?;

    let delegated = rpc::is_delegated(&acc.owner);
    println!("delegated: {delegated}");

    // Decode collateral from ER if delegated, else from base data we already have.
    let pos = Position::from_bytes(&acc.data).context("decode position")?;
    let free = pos.collateral
        .saturating_sub(pos.locked)
        .saturating_sub(pos.premium_reserved);
    println!(
        "collateral: {}  locked: {}  free: {}",
        pos.collateral, pos.locked, free
    );

    // Fetch the market account to get collateral_mint and vault PDA.
    let pdas = pda::derive_pdas(&market_key);
    let mkt_acc = base.account(&market_key).await.context("lookup market")?
        .ok_or_else(|| anyhow!("market account not found"))?;
    let market_data = cleave_backend_core::sdk::accounts::Market::from_bytes(&mkt_acc.data)
        .context("decode market")?;
    let collateral_mint = market_data.collateral_mint;

    println!("deposit  : {amount} micro into {owner_token}");
    if !execute {
        println!("\n[dry-run] re-run with --execute to send transactions");
        return Ok(());
    }

    // Step 1: undelegate on ER (only if delegated)
    if delegated {
        println!("\n[1/3] undelegating position on ER...");
        let ix = UndelegatePosition {
            payer: owner,
            position,
            magic_program: MAGIC_PROGRAM,
            magic_context: MAGIC_CONTEXT,
        }
        .instruction();
        let sig = rpc.er.send_ixs(signer, &[ix]).await.context("undelegate_position")?;
        println!("  sig: {sig}");

        println!("  waiting for base-layer confirmation...");
        wait_undelegated(base, &position).await?;
    } else {
        println!("\n[1/3] position not delegated - skipping undelegate");
    }

    // Step 2: deposit on base
    println!("\n[2/3] depositing {amount} micro collateral on base...");
    let ix = Deposit {
        owner,
        market: market_key,
        position,
        collateral_mint,
        owner_token,
        vault: pdas.vault,
        token_program: TOKEN_PROGRAM,
    }
    .instruction(DepositInstructionArgs { amount });
    let sig = base.send_ixs(signer, &[ix]).await.context("deposit")?;
    println!("  sig: {sig}");

    // Step 3: re-delegate on base
    println!("\n[3/3] re-delegating position to ER...");
    let d = pda::delegation_accounts(&position);
    let ix = DelegatePosition {
        owner,
        market: market_key,
        buffer_position: d.buffer,
        delegation_record_position: d.record,
        delegation_metadata_position: d.metadata,
        position,
        owner_program: config::program_id(),
        delegation_program: config::delegation_program_id(),
        system_program: SYSTEM_PROGRAM,
    }
    .instruction();
    let sig = base.send_ixs(signer, &[ix]).await.context("delegate_position")?;
    println!("  sig: {sig}");

    println!("\ndone - restart the MM; the position now has {amount} micro free collateral");
    Ok(())
}

#[tokio::main]
async fn main() -> Result<()> {
    init_tracing("fund-position");
    let signer = load_keypair()?;
    let rpc = dual();

    let args: Vec<String> = std::env::args().skip(1).collect();
    let execute = args.contains(&"--execute".to_string());

    let get = |flag: &str| -> Option<String> {
        args.windows(2)
            .find(|w| w[0] == flag)
            .map(|w| w[1].clone())
    };

    let market: Address = get("--market")
        .ok_or_else(|| anyhow!("--market <PUBKEY> required"))?
        .parse()
        .map_err(|_| anyhow!("bad --market pubkey"))?;

    let amount: u64 = get("--amount")
        .ok_or_else(|| anyhow!("--amount <MICRO_USDC> required"))?
        .parse()
        .map_err(|_| anyhow!("--amount must be a u64"))?;

    let owner_token: Address = get("--token")
        .or_else(|| std::env::var("CLEAVE_MM_TOKEN").ok())
        .ok_or_else(|| anyhow!("--token <TOKEN_ACCOUNT> or CLEAVE_MM_TOKEN required"))?
        .parse()
        .map_err(|_| anyhow!("bad token account pubkey"))?;

    if amount == 0 {
        bail!("--amount must be > 0");
    }

    run(&rpc, &signer, market, amount, owner_token, execute).await
}
