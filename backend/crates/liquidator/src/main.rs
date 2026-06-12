//! CLEAVE liquidator: fires `liquidate` when a margin short is underwater.
//! The on-chain check is authoritative; over-eager submissions simply bounce.

mod risk;

use anyhow::Result;
use cleave_backend_core::{
    config::{self, program_id},
    init_tracing,
    markets::{self, MarketEntry},
    pda,
    rpc::{dual, load_keypair, Rpc},
    sdk::{
        accounts::{MarkState, Position},
        instructions::Liquidate,
    },
};
use solana_address::{address, Address};
use solana_keypair::Keypair;
use solana_signer::Signer;

const TOKEN_PROGRAM: Address = address!("TokenkegQfeZyiNwAJbNbGKPFXCWuBvf9Ss623VQ5DA");

fn now_ts() -> i64 {
    use std::time::{SystemTime, UNIX_EPOCH};
    SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_secs() as i64
}

async fn decode_account<T: borsh::BorshDeserialize>(rpc: &Rpc, key: &Address) -> Option<T> {
    let acc = rpc.account(key).await.ok()??;
    T::deserialize(&mut acc.data.as_slice()).ok()
}

/// Fetch every Position belonging to this market from the ER.
async fn market_positions(er: &Rpc, m: &MarketEntry) -> Result<Vec<(Address, Position)>> {
    let accounts = er.program_accounts(&program_id()).await?;
    let mut out = Vec::new();
    for (key, acc) in accounts {
        if acc.data.len() != Position::LEN {
            continue;
        }
        if let Ok(p) = Position::from_bytes(&acc.data) {
            if p.market == m.market {
                out.push((key, p));
            }
        }
    }
    Ok(out)
}

async fn tick(
    base: &Rpc,
    er: &Rpc,
    signer: &Keypair,
    m: &MarketEntry,
    keeper_token: Option<Address>,
) -> Result<()> {
    // Expired series settle at the oracle TWAP; margin no longer applies.
    if m.data.expiry_ts <= now_ts() {
        return Ok(());
    }

    let Some(mark) = decode_account::<MarkState>(er, &m.pdas.mark).await else {
        return Ok(());
    };

    let positions = market_positions(er, m).await?;
    let insurance = pda::insurance_pda(&m.market);

    // Pre-filter to liquidatable positions, then look up their address.
    let owned: Vec<Position> = positions.iter().map(|(_, p)| p.clone()).collect();
    let hits = risk::liquidatable(&owned, &mark, &m.data);
    if hits.is_empty() {
        return Ok(());
    }

    for (key, p) in &positions {
        let (breached, deficit) = risk::is_underwater(p, &mark, &m.data);
        if !breached {
            continue;
        }
        tracing::info!(market = %m.market, position = %key, deficit, "position underwater");

        let Some(keeper_token) = keeper_token else {
            tracing::warn!(
                position = %key,
                "CLEAVE_KEEPER_TOKEN unset; skipping liquidate submission"
            );
            continue;
        };

        let ix = Liquidate {
            keeper: signer.pubkey(),
            market: m.market,
            mark: m.pdas.mark,
            position: *key,
            collateral_mint: m.data.collateral_mint,
            insurance,
            vault: m.pdas.vault,
            keeper_token,
            token_program: TOKEN_PROGRAM,
        }
        .instruction();

        // liquidate settles on the base layer. On-chain rejects (e.g. the
        // position recovered) are expected and non-fatal.
        match base.send_ixs(signer, &[ix]).await {
            Ok(sig) => tracing::info!(position = %key, %sig, "liquidated"),
            Err(e) => tracing::warn!(position = %key, err = %e, "liquidate rejected"),
        }
    }
    Ok(())
}

#[tokio::main]
async fn main() -> Result<()> {
    init_tracing("liquidator");
    let rpc = dual();
    let signer = load_keypair()?;
    let interval = config::env_num("CLEAVE_LIQUIDATOR_INTERVAL_MS", 2000.0) as u64;

    let keeper_token = match std::env::var("CLEAVE_KEEPER_TOKEN") {
        Ok(s) if s.is_empty() => {
            tracing::warn!("CLEAVE_KEEPER_TOKEN unset; submissions disabled");
            None
        }
        Ok(s) => match s.parse::<Address>() {
            Ok(a) => Some(a),
            Err(e) => {
                tracing::warn!(token = %s, err = %e, "bad CLEAVE_KEEPER_TOKEN; submissions disabled");
                None
            }
        },
        Err(_) => {
            tracing::warn!("CLEAVE_KEEPER_TOKEN unset; submissions disabled");
            None
        }
    };

    let rediscover_ms = config::env_num("CLEAVE_DISCOVERY_INTERVAL_MS", 60_000.0) as u64;

    let mut entries = markets::discover(&rpc.base).await?;
    let mut last_discover = std::time::Instant::now();
    tracing::info!(markets = entries.len(), "liquidator started");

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
            if let Err(e) = tick(&rpc.base, &rpc.er, &signer, m, keeper_token).await {
                tracing::warn!(market = %m.market, err = %e, "tick failed");
            }
        }
        tokio::time::sleep(std::time::Duration::from_millis(interval)).await;
    }
}
