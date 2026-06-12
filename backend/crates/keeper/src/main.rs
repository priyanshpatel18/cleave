//! CLEAVE keeper: records oracle samples, refreshes greeks, and commits the
//! book on cadence. Permissionless instructions; the key needs no special authority.

mod policy;

use std::time::{SystemTime, UNIX_EPOCH};

use anyhow::Result;
use cleave_backend_core::{
    config, init_tracing,
    markets::{self, MarketEntry},
    rpc::{dual, load_keypair, Rpc},
    sdk::{
        accounts::{MarkState, OrderBook, Scheduler},
        instructions::{
            CommitBook, CrankTick, CrankTickInstructionArgs,
            RecordOracleSample, UpdateGreeks, UpdateGreeksInstructionArgs,
        },
    },
};
use solana_address::{address, Address};
use solana_keypair::Keypair;
use solana_signer::Signer;

const MAGIC_PROGRAM: Address = address!("Magic11111111111111111111111111111111111111");
const MAGIC_CONTEXT: Address = address!("MagicContext1111111111111111111111111111111");

fn now_ts() -> i64 {
    SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_secs() as i64
}

async fn decode_account<T: borsh::BorshDeserialize>(rpc: &Rpc, key: &Address) -> Option<T> {
    let acc = rpc.account(key).await.ok()??;
    T::deserialize(&mut acc.data.as_slice()).ok()
}

async fn tick(base: &Rpc, er: &Rpc, signer: &Keypair, m: &MarketEntry, fallback_iv: u32) -> Result<()> {
    let now = now_ts();

    // Post-expiry samples can't enter the TWAP window; expired series need no cranking.
    if m.data.expiry_ts <= now {
        return Ok(());
    }

    // Scheduler + oracle live on the base layer.
    let sched = decode_account::<Scheduler>(base, &m.pdas.scheduler).await;
    if let Some(s) = sched.as_ref() {
        if policy::oracle_sample_due(s, now) {
            let ix = RecordOracleSample {
                cranker: signer.pubkey(),
                market: m.market,
                oracle: m.data.oracle,
                observations: m.pdas.oracle,
            }
            .instruction();
            if let Err(e) = base.send_ixs(signer, &[ix]).await {
                tracing::warn!(market = %m.market, err = %e, "record_oracle_sample failed");
            }
        }
    }

    // Mark / book live on the ER while delegated. Refresh greeks when the
    // schedule says so (or whenever there is no scheduler configured yet).
    let mark = decode_account::<MarkState>(er, &m.pdas.mark).await;
    let iv = policy::next_iv_bps(mark.as_ref(), fallback_iv);
    let spot = mark.as_ref().map(|x| x.spot).unwrap_or(0);
    let greeks_due = sched.as_ref().map_or(true, |s| policy::greeks_refresh_due(s, now));
    if spot > 0 && greeks_due {
        let ix = UpdateGreeks {
            cranker: signer.pubkey(),
            market: m.market,
            mark: m.pdas.mark,
        }
        .instruction(UpdateGreeksInstructionArgs { spot, iv_bps: iv });
        let _ = er.send_ixs(signer, &[ix]).await;
    }

    // crank_tick advances the on-chain schedule decision.
    let ct = CrankTick {
        cranker: signer.pubkey(),
        market: m.market,
        scheduler: m.pdas.scheduler,
        oracle: m.pdas.oracle,
        observations: m.pdas.oracle,
        mark: m.pdas.mark,
    }
    .instruction(CrankTickInstructionArgs { iv_bps: iv });
    let _ = er.send_ixs(signer, &[ct]).await;

    // Commit the book when cadence says so.
    if let Some(book) = decode_account::<OrderBook>(er, &m.pdas.book).await {
        let slot = er.slot().await.unwrap_or(0);
        let d = policy::commit_due(&book, slot, now);
        if d.due {
            tracing::info!(market = %m.market, reason = d.reason, "committing book");
            let ix = CommitBook {
                payer: signer.pubkey(),
                order_book: m.pdas.book,
                magic_program: MAGIC_PROGRAM,
                magic_context: MAGIC_CONTEXT,
            }
            .instruction();
            if let Err(e) = er.send_ixs(signer, &[ix]).await {
                tracing::warn!(market = %m.market, err = %e, "commit_book failed");
            }
        }
    }
    Ok(())
}

#[tokio::main]
async fn main() -> Result<()> {
    init_tracing("keeper");
    let rpc = dual();
    let signer = load_keypair()?;
    let fallback_iv = config::env_u16("CLEAVE_DEFAULT_IV_BPS", 6000) as u32;
    let interval = config::env_num("CLEAVE_KEEPER_INTERVAL_MS", 1000.0) as u64;

    let rediscover_ms = config::env_num("CLEAVE_DISCOVERY_INTERVAL_MS", 60_000.0) as u64;

    let mut entries = markets::discover(&rpc.base).await?;
    let mut last_discover = std::time::Instant::now();
    tracing::info!(markets = entries.len(), "keeper started");

    loop {
        // Pick up newly listed series without a restart.
        if last_discover.elapsed().as_millis() as u64 >= rediscover_ms {
            match markets::discover(&rpc.base).await {
                Ok(e) => entries = e,
                Err(e) => tracing::warn!(err = %e, "re-discovery failed"),
            }
            last_discover = std::time::Instant::now();
        }
        for m in &entries {
            if let Err(e) = tick(&rpc.base, &rpc.er, &signer, m, fallback_iv).await {
                tracing::warn!(market = %m.market, err = %e, "tick failed");
            }
        }
        tokio::time::sleep(std::time::Duration::from_millis(interval)).await;
    }
}
