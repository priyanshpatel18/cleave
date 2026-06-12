//! One-shot admin teardown for a specific expired market. Use when a market
//! cannot be settled (too few TWAP samples) and needs to be manually closed,
//! or to force-close a market before expiry during debugging.
//!
//!   cargo run -p cleave-lister --bin cleave-close-market -- \
//!       --market  <MARKET_PUBKEY>           \
//!       --token   <ADMIN_TOKEN_ACCOUNT>
//!
//! Dry-run by default; add --execute to send transactions.
//! Env: CLEAVE_KEYPAIR, CLEAVE_BASE_RPC, CLEAVE_ER_RPC.

use anyhow::{anyhow, Result};
use cleave_backend_core::{
    init_tracing, markets,
    pda,
    rpc::{dual, is_delegated, load_keypair},
    sdk::instructions::{UndelegateBook},
    teardown,
};
use solana_address::{address, Address};
use solana_signer::Signer;

const MAGIC_PROGRAM: Address = address!("Magic11111111111111111111111111111111111111");
const MAGIC_CONTEXT: Address = address!("MagicContext1111111111111111111111111111111");

#[tokio::main]
async fn main() -> Result<()> {
    init_tracing("close-market");
    let signer = load_keypair()?;
    let rpc = dual();

    let args: Vec<String> = std::env::args().skip(1).collect();
    let execute = args.contains(&"--execute".to_string());

    let get = |flag: &str| -> Option<String> {
        args.windows(2)
            .find(|w| w[0] == flag)
            .map(|w| w[1].clone())
    };

    let market_key: Address = get("--market")
        .ok_or_else(|| anyhow!("--market <PUBKEY> required"))?
        .parse()
        .map_err(|_| anyhow!("bad --market pubkey"))?;

    let admin_token: Address = get("--token")
        .or_else(|| std::env::var("CLEAVE_KEEPER_TOKEN").ok().filter(|s| !s.is_empty()))
        .or_else(|| std::env::var("CLEAVE_MM_TOKEN").ok().filter(|s| !s.is_empty()))
        .ok_or_else(|| anyhow!("--token <TOKEN_ACCOUNT>, CLEAVE_KEEPER_TOKEN, or CLEAVE_MM_TOKEN required"))?
        .parse()
        .map_err(|_| anyhow!("bad token account pubkey"))?;

    // Build a MarketEntry from the on-chain account.
    let mkt_acc = rpc.base.account(&market_key).await?
        .ok_or_else(|| anyhow!("market {market_key} not found"))?;
    let data = cleave_backend_core::sdk::accounts::Market::from_bytes(&mkt_acc.data)
        .map_err(|e| anyhow!("decode market: {e}"))?;
    let pdas = pda::derive_pdas(&market_key);

    let m = markets::MarketEntry {
        idx: 0,
        market: market_key,
        data,
        pdas,
    };

    println!("market     : {}", m.market);
    println!("admin      : {}", signer.pubkey());
    println!("order_book : {}", m.pdas.book);
    println!("mark       : {}", m.pdas.mark);
    println!("settlement : {}", m.pdas.settlement);
    println!("vault      : {}", m.pdas.vault);

    if !execute {
        println!("\n[dry-run] re-run with --execute to send transactions");
        return Ok(());
    }

    // Undelegate book if still on ER (teardown assumes book is on base).
    let book_acc = rpc.base.account(&m.pdas.book).await?;
    if book_acc.map_or(false, |a| is_delegated(&a.owner)) {
        println!("\n[0] undelegating order book from ER...");
        let ix = UndelegateBook {
            payer: signer.pubkey(),
            order_book: m.pdas.book,
            magic_program: MAGIC_PROGRAM,
            magic_context: MAGIC_CONTEXT,
        }
        .instruction();
        let sig = rpc.er.send_ixs(&signer, &[ix]).await?;
        println!("  sig: {sig}");
        teardown::wait_undelegated(&rpc.base, &m.pdas.book, "book").await;
    }

    teardown::close_market(&rpc.base, &rpc.er, &signer, &m, admin_token).await?;
    println!("\ndone - market {market_key} has been fully closed");
    Ok(())
}
