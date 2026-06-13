//! CLEAVE settlement - at/after expiry, ensures the order book is undelegated
//! off the ER, then runs `settle_expiry` on the base layer. Both instructions
//! are permissionless; the on-chain program is authoritative.

mod plan;

use std::collections::HashMap;
use std::time::{SystemTime, UNIX_EPOCH};

use anyhow::Result;
use cleave_backend_core::{
    config, init_tracing,
    markets::{self, MarketEntry},
    pda,
    rpc::{self, dual, load_keypair, Rpc},
    sdk::{
        accounts::{Market, OracleObservations as Observations, Settlement},
        instructions::{SettleExpiry, UndelegateBook},
    },
    teardown,
};
use plan::Action;
use solana_address::{address, Address};
use solana_keypair::Keypair;
use solana_signer::Signer;

const MAGIC_PROGRAM: Address = address!("Magic11111111111111111111111111111111111111");
const MAGIC_CONTEXT: Address = address!("MagicContext1111111111111111111111111111111");

fn now_ts() -> i64 {
    SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_secs() as i64
}

async fn auto_close(
    base: &Rpc,
    er: &Rpc,
    signer: &Keypair,
    m: &MarketEntry,
    admin_token: Address,
) -> Result<()> {
    use borsh::BorshDeserialize;
    use cleave_backend_core::sdk::accounts::OrderBook;

    // Guard: don't close markets with external open interest.
    if let Some(acc) = base.account(&m.pdas.book).await? {
        if let Ok(book) = OrderBook::deserialize(&mut acc.data.as_slice()) {
            if book.open_interest_long > 0 || book.open_interest_short > 0 {
                tracing::warn!(
                    market = %m.market,
                    oi_long = book.open_interest_long,
                    oi_short = book.open_interest_short,
                    "auto_close skipped: non-zero open interest"
                );
                return Ok(());
            }
        }
    }

    teardown::close_market(base, er, signer, m, admin_token).await
}

/// Per-market (attempts, next_try_ts). A market that can never settle (e.g. a
/// legacy series with no oracle samples) would otherwise be retried every loop
/// with a 30s confirm timeout each - exponential backoff caps that at one
/// attempt per 15 minutes.
type Backoff = HashMap<Address, (u32, i64)>;

fn note_failure(backoff: &mut Backoff, market: &Address, now: i64) {
    let e = backoff.entry(*market).or_insert((0, 0));
    e.0 = e.0.saturating_add(1);
    let delay = (30i64 << e.0.min(5)).min(900);
    e.1 = now + delay;
    tracing::warn!(market = %market, attempts = e.0, retry_in_secs = delay, "backing off");
}

/// Assert the explicit solvency invariant for a just-settled market: vault +
/// insurance must cover the total payout owed to longs. Logs loudly on a
/// shortfall or when the on-chain strike cap short-changes deep-ITM longs.
async fn log_solvency(base: &Rpc, m: &MarketEntry, s: &Settlement) {
    // OI is snapshotted onto the Market by settle_expiry; re-read it fresh
    // rather than trusting the pre-settle discovery snapshot.
    let oi_long = match base.account(&m.market).await {
        Ok(Some(acc)) => Market::from_bytes(&acc.data)
            .map(|mk| mk.open_interest_long)
            .unwrap_or(m.data.open_interest_long),
        _ => m.data.open_interest_long,
    };
    let vault_bal = base
        .token_account_info(&m.pdas.vault)
        .await
        .ok()
        .flatten()
        .map_or(0, |t| t.amount);
    let ins_bal = base
        .token_account_info(&pda::insurance_pda(&m.market))
        .await
        .ok()
        .flatten()
        .map_or(0, |t| t.amount);

    let rep = plan::solvency_report(
        oi_long,
        s.payout_per_long,
        vault_bal,
        ins_bal,
        m.data.strike,
        m.data.contract_size,
        s.final_mark,
        m.data.kind,
    );
    if rep.is_solvent() {
        tracing::info!(
            market = %m.market,
            total_payout = %rep.total_payout,
            available = %rep.available,
            "solvency ok"
        );
    } else {
        tracing::error!(
            market = %m.market,
            total_payout = %rep.total_payout,
            available = %rep.available,
            shortfall = %rep.shortfall,
            "SOLVENCY: vault+insurance under total long payout; longs will be short-changed"
        );
    }
    if rep.cap_binding() {
        tracing::warn!(
            market = %m.market,
            capped_loss_per_long = rep.capped_loss_per_long,
            final_mark = s.final_mark,
            strike = m.data.strike,
            "SOLVENCY: strike cap binding; deep-ITM longs paid less than intrinsic"
        );
    }
}

async fn tick(
    base: &Rpc,
    er: &Rpc,
    signer: &Keypair,
    m: &MarketEntry,
    backoff: &mut Backoff,
    admin_token: Option<Address>,
) -> Result<()> {
    let now = now_ts();
    if let Some(&(_, next_try)) = backoff.get(&m.market) {
        if now < next_try {
            return Ok(());
        }
    }

    // Book delegation status (book account is owned by the delegation program
    // while delegated to the ER).
    let book_delegated = base
        .account(&m.pdas.book)
        .await?
        .map_or(false, |a| rpc::is_delegated(&a.owner));

    // Settlement account (may not exist yet).
    let settlement = match base.account(&m.pdas.settlement).await? {
        Some(acc) => Settlement::from_bytes(&acc.data).ok(),
        None => None,
    };

    match plan::settlement_action(&m.data, book_delegated, settlement.as_ref(), now) {
        Action::Wait => {}
        Action::Done => {
            backoff.remove(&m.market);
            if let Some(s) = &settlement {
                let payout = plan::payout_per_long(s.final_mark, m.data.strike, m.data.kind);
                tracing::debug!(market = %m.market, payout_per_long = payout, "already settled");
            }
        }
        Action::Undelegate => {
            tracing::info!(market = %m.market, "undelegating book");
            let ix = UndelegateBook {
                payer: signer.pubkey(),
                order_book: m.pdas.book,
                magic_program: MAGIC_PROGRAM,
                magic_context: MAGIC_CONTEXT,
            }
            .instruction();
            if let Err(e) = er.send_ixs(signer, &[ix]).await {
                tracing::warn!(market = %m.market, err = %e, "undelegate_book failed");
                note_failure(backoff, &m.market, now);
            }
        }
        Action::Settle => {
            // The program needs >= MIN_TWAP_SAMPLES inside the TWAP window and
            // no sample can be recorded after expiry - when the window is
            // short, that's a permanent condition. Check it on-chain BEFORE
            // burning a transaction, and park unsettleable series forever.
            const MIN_TWAP_SAMPLES: usize = 3;
            let in_window = match base.account(&m.pdas.oracle).await? {
                Some(acc) => match Observations::from_bytes(&acc.data) {
                    Ok(obs) => {
                        let lo = m.data.expiry_ts - m.data.twap_window;
                        obs.samples
                            .iter()
                            .filter(|s| {
                                s.publish_time >= lo && s.publish_time <= m.data.expiry_ts
                            })
                            .count()
                    }
                    // Undecodable (legacy layout) settles exactly like empty:
                    // the program can't read it either.
                    Err(_) => 0,
                },
                None => 0, // observations account never initialized
            };
            if in_window < MIN_TWAP_SAMPLES {
                tracing::warn!(
                    market = %m.market,
                    samples_in_window = in_window,
                    "unsettleable (too few TWAP samples); attempting auto-close"
                );
                if let Some(token) = admin_token {
                    if let Err(e) = auto_close(base, er, signer, m, token).await {
                        tracing::warn!(market = %m.market, err = %e, "auto_close error");
                    }
                } else {
                    tracing::warn!(
                        market = %m.market,
                        "CLEAVE_KEEPER_TOKEN not set - cannot auto-close; \
                         set it to the admin USDC token account or run cleave-close-market manually"
                    );
                }
                // Park either way: market will vanish from discovery after close,
                // or keep backed-off if close failed.
                backoff.insert(m.market, (u32::MAX, i64::MAX));
                return Ok(());
            }
            tracing::info!(market = %m.market, "settling expiry");
            let ix = SettleExpiry {
                caller: signer.pubkey(),
                market: m.market,
                settlement: m.pdas.settlement,
                order_book: m.pdas.book,
                observations: m.pdas.oracle,
            }
            .instruction();
            match base.send_ixs(signer, &[ix]).await {
                Ok(sig) => {
                    backoff.remove(&m.market);
                    // Re-read settlement to log the realized payout.
                    if let Some(acc) = base.account(&m.pdas.settlement).await? {
                        if let Ok(s) = Settlement::from_bytes(&acc.data) {
                            let payout =
                                plan::payout_per_long(s.final_mark, m.data.strike, m.data.kind);
                            tracing::info!(
                                market = %m.market,
                                %sig,
                                final_mark = s.final_mark,
                                payout_per_long = payout,
                                "settled"
                            );
                            // Explicit solvency invariant on the freshly-settled market.
                            log_solvency(base, m, &s).await;
                        }
                    }
                }
                Err(e) => {
                    tracing::warn!(market = %m.market, err = %e, "settle_expiry failed");
                    note_failure(backoff, &m.market, now);
                }
            }
        }
    }
    Ok(())
}

#[tokio::main]
async fn main() -> Result<()> {
    init_tracing("settlement");
    let rpc = dual();
    let signer = load_keypair()?;
    let interval = config::env_num("CLEAVE_SETTLEMENT_INTERVAL_MS", 5000.0) as u64;

    let rediscover_ms = config::env_num("CLEAVE_DISCOVERY_INTERVAL_MS", 60_000.0) as u64;

    // Token account for collateral withdrawn during auto-close of unsettleable
    // markets. Checks CLEAVE_KEEPER_TOKEN first, then CLEAVE_MM_TOKEN.
    let admin_token: Option<Address> = ["CLEAVE_KEEPER_TOKEN", "CLEAVE_MM_TOKEN"]
        .iter()
        .find_map(|var| {
            std::env::var(var)
                .ok()
                .filter(|s| !s.is_empty())
                .and_then(|s| s.parse().ok())
        });
    if admin_token.is_none() {
        tracing::warn!(
            "neither CLEAVE_KEEPER_TOKEN nor CLEAVE_MM_TOKEN set - \
             unsettleable markets will not be auto-closed"
        );
    }

    let mut entries = markets::discover(&rpc.base).await?;
    let mut last_discover = std::time::Instant::now();
    let mut backoff: Backoff = HashMap::new();
    tracing::info!(markets = entries.len(), "settlement started");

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
            if let Err(e) = tick(&rpc.base, &rpc.er, &signer, m, &mut backoff, admin_token).await {
                tracing::warn!(market = %m.market, err = %e, "tick failed");
            }
        }
        tokio::time::sleep(std::time::Duration::from_millis(interval)).await;
    }
}
