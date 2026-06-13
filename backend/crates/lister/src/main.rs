//! CLEAVE lister: market-creation crank maintaining a rolling window of option
//! series. Idempotent; `initialize_market` is admin-gated, so CLEAVE_KEYPAIR must be the admin key.

mod plan;

use std::time::{SystemTime, UNIX_EPOCH};

use anyhow::{anyhow, Result};
use cleave_backend_core::{
    config, init_tracing, markets, oracle,
    pda::{self, delegation_accounts},
    rpc::{self, dual, load_keypair, DualRpc},
    sdk::{
        accounts::Market,
        instructions::{
            DelegateBook, DelegateMark, InitializeMark, InitializeMarket,
            InitializeMarketInstructionArgs, InitializeOracle, InitializeOrderBook,
            InitializeScheduler, InitializeSettlement, SetPaused, SetPausedInstructionArgs,
            SetSchedule, SetScheduleInstructionArgs,
        },
        types::OptionKind,
    },
};
use solana_address::{address, Address};
use solana_instruction::Instruction;
use solana_keypair::Keypair;
use solana_signer::Signer;

const SYSTEM_PROGRAM: Address = address!("11111111111111111111111111111111");
const TOKEN_PROGRAM: Address = address!("TokenkegQfeZyiNwAJbNbGKPFXCWuBvf9Ss623VQ5DA");
const RENT_SYSVAR: Address = address!("SysvarRent111111111111111111111111111111111");

fn now_ts() -> i64 {
    SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_secs() as i64
}

fn env_address(key: &str, fallback: Address) -> Address {
    match std::env::var(key) {
        Ok(s) if !s.is_empty() => s.parse().unwrap_or_else(|_| panic!("bad {key}")),
        _ => fallback,
    }
}

fn env_feed_id(key: &str, fallback_hex: &str) -> [u8; 32] {
    let hex = std::env::var(key).ok().filter(|s| !s.is_empty()).unwrap_or_else(|| fallback_hex.into());
    let mut out = [0u8; 32];
    if hex.len() != 64 {
        panic!("{key} must be 64 hex chars");
    }
    for (i, byte) in out.iter_mut().enumerate() {
        *byte = u8::from_str_radix(&hex[i * 2..i * 2 + 2], 16)
            .unwrap_or_else(|_| panic!("{key} is not valid hex"));
    }
    out
}

struct ListerConfig {
    underlying: Address,
    collateral_mint: Address,
    oracle: Address,
    oracle_feed_id: [u8; 32],
    cadence: plan::Cadence,
    cadence_name: String,
    /// IANA timezone for daily expiries (e.g. Europe/London). When set and the
    /// cadence is daily, expiries land at `expiry_hour_local`:00 LOCAL time,
    /// DST-correct - so UK markets roll at UK midnight year-round.
    expiry_tz: Option<chrono_tz::Tz>,
    expiry_hour_local: u32,
    ahead: usize,
    min_horizon_secs: i64,
    strikes: usize,
    step_usd: f64,
    /// Which kinds to list per (expiry, strike): "call" | "put" | "both".
    kinds: Vec<OptionKind>,
    /// Single-market mode: exactly ONE series per expiry (ATM, first kind).
    /// Sticky: an existing market for the expiry keeps being serviced.
    single: bool,
    twap_window: i64,
    max_conf_bps: u16,
    fee_bps: u16,
    oracle_interval_secs: i64,
    greeks_interval_secs: i64,
    spot_max_age_secs: i64,
}

impl ListerConfig {
    fn from_env() -> Self {
        // Cadence defaults: hourly = 10-min TWAP / 5-min horizon; daily/weekly = 1h / 1h.
        let cadence_name = std::env::var("CLEAVE_LISTER_CADENCE")
            .ok()
            .filter(|s| !s.is_empty())
            .unwrap_or_else(|| "hourly".into());
        let hour = config::env_num("CLEAVE_LISTER_EXPIRY_HOUR_UTC", 8.0) as i64;
        let weekday = std::env::var("CLEAVE_LISTER_EXPIRY_WEEKDAY").unwrap_or_else(|_| "fri".into());
        let cadence = plan::Cadence::parse(&cadence_name, hour, &weekday);
        // Optional IANA tz for DST-correct daily expiries (e.g. Europe/London).
        let expiry_tz = std::env::var("CLEAVE_LISTER_EXPIRY_TZ")
            .ok()
            .filter(|s| !s.is_empty())
            .and_then(|s| match s.parse::<chrono_tz::Tz>() {
                Ok(tz) => Some(tz),
                Err(_) => {
                    tracing::warn!(tz = %s, "bad CLEAVE_LISTER_EXPIRY_TZ - falling back to UTC anchor");
                    None
                }
            });
        let expiry_hour_local = config::env_num("CLEAVE_LISTER_EXPIRY_HOUR", 0.0) as u32;
        let hourly = cadence.period_secs <= 3_600;
        let twap_default = if hourly { 600.0 } else { 3_600.0 };
        let min_horizon_default = if hourly { 300.0 } else { 3_600.0 };
        ListerConfig {
            // wSOL underlying, devnet USDC collateral, devnet Pyth SOL/USD
            // (same defaults the integration tests pin).
            underlying: env_address(
                "CLEAVE_UNDERLYING_MINT",
                address!("So11111111111111111111111111111111111111112"),
            ),
            collateral_mint: env_address(
                "CLEAVE_COLLATERAL_MINT",
                address!("4zMMC9srt5Ri5X14GAgXhaHii3GnPAEERYPJgZJDncDU"),
            ),
            oracle: env_address(
                "CLEAVE_ORACLE",
                address!("7UVimffxr9ow1uXYxsr4LHAcV58mLzhmwaeKvJ1pjLiE"),
            ),
            oracle_feed_id: env_feed_id(
                "CLEAVE_ORACLE_FEED_ID",
                "ef0d8b6fda2ceba41da15d4095d1da392a0d2f8ed0c6c7bc0f4cfac8c280b56d",
            ),
            cadence,
            cadence_name,
            expiry_tz,
            expiry_hour_local,
            ahead: config::env_num("CLEAVE_LISTER_AHEAD", 2.0) as usize,
            min_horizon_secs: config::env_num("CLEAVE_LISTER_MIN_HORIZON_SECS", min_horizon_default)
                as i64,
            strikes: config::env_num("CLEAVE_LISTER_STRIKES", 5.0) as usize,
            step_usd: config::env_num("CLEAVE_LISTER_STEP_USD", 5.0),
            kinds: match std::env::var("CLEAVE_LISTER_KINDS").as_deref() {
                Ok("call") => vec![OptionKind::Call],
                Ok("put") => vec![OptionKind::Put],
                _ => vec![OptionKind::Call, OptionKind::Put],
            },
            single: config::env_num("CLEAVE_LISTER_SINGLE", 0.0) as i64 != 0,
            twap_window: config::env_num("CLEAVE_LISTER_TWAP_WINDOW_SECS", twap_default) as i64,
            max_conf_bps: config::env_u16("CLEAVE_LISTER_MAX_CONF_BPS", 1_000),
            fee_bps: config::env_u16("CLEAVE_LISTER_FEE_BPS", 0),
            oracle_interval_secs: config::env_num("CLEAVE_LISTER_ORACLE_INTERVAL_SECS", 60.0) as i64,
            greeks_interval_secs: config::env_num("CLEAVE_LISTER_GREEKS_INTERVAL_SECS", 5.0) as i64,
            spot_max_age_secs: config::env_num("CLEAVE_SPOT_MAX_AGE_SECS", 120.0) as i64,
        }
    }
}

/// One full market init (all child accounts + crank schedule) as a single
/// admin-signed transaction.
fn init_ixs(
    cfg: &ListerConfig,
    admin: &Address,
    market: &Address,
    strike: u64,
    expiry_ts: i64,
    kind: OptionKind,
) -> Vec<Instruction> {
    let pdas = pda::derive_pdas(market);
    vec![
        InitializeMarket {
            admin: *admin,
            collateral_mint: cfg.collateral_mint,
            market: *market,
            vault: pdas.vault,
            oracle: cfg.oracle,
            system_program: SYSTEM_PROGRAM,
            token_program: TOKEN_PROGRAM,
            rent: RENT_SYSVAR,
        }
        .instruction(InitializeMarketInstructionArgs {
            underlying: cfg.underlying,
            strike,
            expiry_ts,
            kind,
            oracle_feed_id: cfg.oracle_feed_id,
            contract_size: config::SCALE_UNIT,
            twap_window: cfg.twap_window,
            oracle_max_confidence_bps: cfg.max_conf_bps,
            fee_bps: cfg.fee_bps,
        }),
        InitializeOrderBook {
            admin: *admin,
            market: *market,
            order_book: pdas.book,
            system_program: SYSTEM_PROGRAM,
        }
        .instruction(),
        InitializeSettlement {
            admin: *admin,
            market: *market,
            settlement: pdas.settlement,
            system_program: SYSTEM_PROGRAM,
        }
        .instruction(),
        InitializeOracle {
            admin: *admin,
            market: *market,
            observations: pdas.oracle,
            system_program: SYSTEM_PROGRAM,
        }
        .instruction(),
        InitializeMark {
            admin: *admin,
            market: *market,
            mark: pdas.mark,
            system_program: SYSTEM_PROGRAM,
        }
        .instruction(),
        InitializeScheduler {
            admin: *admin,
            market: *market,
            scheduler: pdas.scheduler,
            system_program: SYSTEM_PROGRAM,
        }
        .instruction(),
        schedule_ix(cfg, admin, market),
    ]
}

/// `initialize_scheduler` zeroes both intervals and the keeper only cranks when
/// they are > 0; without a real schedule `settle_expiry` fails MIN_TWAP_SAMPLES.
fn schedule_ix(cfg: &ListerConfig, admin: &Address, market: &Address) -> Instruction {
    SetSchedule {
        admin: *admin,
        market: *market,
        scheduler: pda::scheduler_pda(market),
    }
    .instruction(SetScheduleInstructionArgs {
        oracle_interval_secs: cfg.oracle_interval_secs,
        greeks_interval_secs: cfg.greeks_interval_secs,
    })
}

fn pause_ix(admin: &Address, market: &Address, paused: bool) -> Instruction {
    SetPaused { admin: *admin, market: *market }
        .instruction(SetPausedInstructionArgs { paused })
}

fn delegate_ixs(admin: &Address, market: &Address, book: bool, mark: bool) -> Vec<Instruction> {
    let pdas = pda::derive_pdas(market);
    let owner_program = config::program_id();
    let delegation_program = config::delegation_program_id();
    let mut ixs = Vec::new();
    if book {
        let d = delegation_accounts(&pdas.book);
        ixs.push(
            DelegateBook {
                admin: *admin,
                market: *market,
                buffer_order_book: d.buffer,
                delegation_record_order_book: d.record,
                delegation_metadata_order_book: d.metadata,
                order_book: pdas.book,
                owner_program,
                delegation_program,
                system_program: SYSTEM_PROGRAM,
            }
            .instruction(),
        );
    }
    if mark {
        let d = delegation_accounts(&pdas.mark);
        ixs.push(
            DelegateMark {
                admin: *admin,
                market: *market,
                buffer_mark: d.buffer,
                delegation_record_mark: d.record,
                delegation_metadata_mark: d.metadata,
                mark: pdas.mark,
                owner_program,
                delegation_program,
                system_program: SYSTEM_PROGRAM,
            }
            .instruction(),
        );
    }
    ixs
}

/// Owner of an account, or None when it does not exist.
async fn owner_of(rpc: &cleave_backend_core::rpc::Rpc, key: &Address) -> Result<Option<Address>> {
    Ok(rpc.account(key).await?.map(|a| a.owner))
}

/// Make one (expiry, strike, kind) series exist and be hot: init if missing,
/// fix a zeroed schedule, delegate book + mark while live.
/// `desired_paused` implements warm-standby rollover: the next expiry is listed
/// delegated-but-paused, then unpaused when it becomes the front expiry.
async fn ensure_market(
    rpc: &DualRpc,
    signer: &Keypair,
    cfg: &ListerConfig,
    strike: u64,
    expiry_ts: i64,
    kind: OptionKind,
    now: i64,
    desired_paused: bool,
) -> Result<()> {
    let admin = signer.pubkey();
    let market = pda::market_pda(&cfg.underlying, strike, expiry_ts, kind);
    let pdas = pda::derive_pdas(&market);

    match rpc.base.account(&market).await? {
        None => {
            let mut ixs = init_ixs(cfg, &admin, &market, strike, expiry_ts, kind);
            if desired_paused {
                ixs.push(pause_ix(&admin, &market, true));
            }
            match rpc.base.send_ixs(signer, &ixs).await {
                Ok(sig) => {
                    tracing::info!(
                        %market, strike, expiry_ts, kind = ?kind, paused = desired_paused, %sig,
                        "listed market"
                    );
                }
                Err(e) => {
                    // The pre-check returned None but init failed - most likely the
                    // vault or market PDA already exists (RPC lag, concurrent create,
                    // or an orphaned vault from a partial previous teardown).
                    // Re-fetch: if the market is now visible, let the next tick handle
                    // heal+delegation; if still absent, propagate the error.
                    if rpc.base.account(&market).await?.is_some() {
                        tracing::debug!(%market, err = %e,
                            "init failed but market already exists - next tick will heal");
                        return Ok(());
                    }
                    // Market still absent: check for orphaned vault so the log is actionable.
                    if rpc.base.account(&pdas.vault).await?.is_some() {
                        return Err(anyhow::anyhow!(
                            "orphaned vault {vault} blocks re-init of {market}: {e}",
                            vault = pdas.vault
                        ));
                    }
                    return Err(e);
                }
            }
        }
        Some(acc) => {
            // Heal partially-listed or partially-torn-down series: a failed
            // teardown can leave Market alive with closed child accounts
            // (every ER ix then fails Anchor 3001). Re-initialize what's missing.
            let mut heal: Vec<Instruction> = Vec::new();
            if owner_of(&rpc.base, &pdas.book).await?.is_none() {
                heal.push(
                    InitializeOrderBook {
                        admin, market, order_book: pdas.book, system_program: SYSTEM_PROGRAM,
                    }
                    .instruction(),
                );
            }
            if owner_of(&rpc.base, &pdas.settlement).await?.is_none() {
                heal.push(
                    InitializeSettlement {
                        admin, market, settlement: pdas.settlement, system_program: SYSTEM_PROGRAM,
                    }
                    .instruction(),
                );
            }
            if owner_of(&rpc.base, &pdas.oracle).await?.is_none() {
                heal.push(
                    InitializeOracle {
                        admin, market, observations: pdas.oracle, system_program: SYSTEM_PROGRAM,
                    }
                    .instruction(),
                );
            }
            if owner_of(&rpc.base, &pdas.mark).await?.is_none() {
                heal.push(
                    InitializeMark {
                        admin, market, mark: pdas.mark, system_program: SYSTEM_PROGRAM,
                    }
                    .instruction(),
                );
            }
            let scheduler_acc = rpc.base.account(&pdas.scheduler).await?;
            match scheduler_acc {
                None => {
                    heal.push(
                        InitializeScheduler {
                            admin, market, scheduler: pdas.scheduler, system_program: SYSTEM_PROGRAM,
                        }
                        .instruction(),
                    );
                    heal.push(schedule_ix(cfg, &admin, &market));
                }
                Some(acc) => {
                    // Interval 0 means the keeper records nothing and settlement bricks.
                    use cleave_backend_core::sdk::accounts::Scheduler;
                    if let Ok(s) = Scheduler::from_bytes(&acc.data) {
                        if s.oracle_interval_secs == 0 {
                            heal.push(schedule_ix(cfg, &admin, &market));
                        }
                    }
                }
            }
            if !heal.is_empty() {
                let sig = rpc.base.send_ixs(signer, &heal).await?;
                tracing::warn!(%market, fixed = heal.len(), %sig, "healed missing market child accounts");
            }
            // Pause state follows the rolling window. NOTE: this overrides a manual
            // set_paused; stop the lister first for an emergency pause.
            if let Ok(m) = Market::from_bytes(&acc.data) {
                if m.paused != desired_paused {
                    let sig = rpc.base.send_ixs(signer, &[pause_ix(&admin, &market, desired_paused)]).await?;
                    tracing::info!(%market, paused = desired_paused, %sig, "pause state updated");
                }
            }
        }
    }

    // Delegate only live series; settlement undelegates at expiry and an
    // expired book must stay on the base layer.
    if expiry_ts <= now {
        return Ok(());
    }
    let book_delegated = owner_of(&rpc.base, &pdas.book)
        .await?
        .map_or(false, |o| rpc::is_delegated(&o));
    let mark_delegated = owner_of(&rpc.base, &pdas.mark)
        .await?
        .map_or(false, |o| rpc::is_delegated(&o));
    if !book_delegated || !mark_delegated {
        let ixs = delegate_ixs(&admin, &market, !book_delegated, !mark_delegated);
        let sig = rpc.base.send_ixs(signer, &ixs).await?;
        tracing::info!(%market, book = !book_delegated, mark = !mark_delegated, %sig, "delegated to ER");
    }
    Ok(())
}

async fn tick(rpc: &DualRpc, signer: &Keypair, cfg: &ListerConfig) -> Result<()> {
    let now = now_ts();

    let spot_override = config::env_num("CLEAVE_SPOT_USD", 0.0);
    let spot = if spot_override > 0.0 {
        spot_override
    } else {
        let sample = match oracle::read_spot(&rpc.base, &cfg.oracle).await {
            Some(s) => s,
            None => oracle::read_spot(&rpc.er, &cfg.oracle)
                .await
                .ok_or_else(|| anyhow!("no decodable spot at {}", cfg.oracle))?,
        };
        if !oracle::is_fresh(&sample, now, cfg.spot_max_age_secs) {
            return Err(anyhow!(
                "spot stale ({}s old); not listing",
                now.saturating_sub(sample.publish_time)
            ));
        }
        sample.price_usd
    };

    // Daily + a timezone => DST-correct local-day expiries (UK midnight etc.);
    // otherwise the plain UTC-anchored cadence.
    let expiries = match cfg.expiry_tz {
        Some(tz) if cfg.cadence.period_secs == plan::DAY => {
            plan::next_daily_expiries_tz(now, tz, cfg.expiry_hour_local, cfg.ahead, cfg.min_horizon_secs)
        }
        _ => plan::next_expiries(now, cfg.cadence, cfg.ahead, cfg.min_horizon_secs),
    };
    let strikes = plan::strike_ladder(spot, cfg.step_usd, cfg.strikes);
    if strikes.is_empty() {
        return Err(anyhow!("empty strike ladder for spot {spot}"));
    }

    if cfg.single {
        // ONE series per expiry, sticky: an existing market is serviced as-is;
        // only a missing expiry gets a fresh ATM listing.
        let existing = markets::discover(&rpc.base).await.unwrap_or_default();
        let atm = strikes[strikes.len() / 2];
        let kind = cfg.kinds[0];
        for &expiry_ts in &expiries {
            let (strike, kind) = match existing.iter().find(|m| m.data.expiry_ts == expiry_ts) {
                Some(m) => (m.data.strike, m.data.kind),
                None => (atm, kind),
            };
            let standby = expiry_ts != expiries[0];
            if let Err(e) =
                ensure_market(rpc, signer, cfg, strike, expiry_ts, kind, now, standby).await
            {
                tracing::warn!(strike, expiry_ts, kind = ?kind, err = %e, "ensure_market failed");
            }
        }
        return Ok(());
    }

    for &expiry_ts in &expiries {
        let standby = expiry_ts != expiries[0];
        for &strike in &strikes {
            for &kind in &cfg.kinds {
                if let Err(e) =
                    ensure_market(rpc, signer, cfg, strike, expiry_ts, kind, now, standby).await
                {
                    tracing::warn!(strike, expiry_ts, kind = ?kind, err = %e, "ensure_market failed");
                }
            }
        }
    }
    Ok(())
}

#[tokio::main]
async fn main() -> Result<()> {
    init_tracing("lister");
    let rpc = dual();
    let signer = load_keypair()?;
    let cfg = ListerConfig::from_env();
    let interval = config::env_num("CLEAVE_LISTER_INTERVAL_MS", 60_000.0) as u64;
    tracing::info!(
        admin = %signer.pubkey(),
        cadence = %cfg.cadence_name,
        expiry_tz = cfg.expiry_tz.map(|t| t.name()).unwrap_or("utc-anchor"),
        expiry_hour_local = cfg.expiry_hour_local,
        ahead = cfg.ahead,
        strikes = cfg.strikes,
        step_usd = cfg.step_usd,
        twap_window = cfg.twap_window,
        single = cfg.single,
        kinds = ?cfg.kinds,
        "lister started"
    );

    loop {
        if let Err(e) = tick(&rpc, &signer, &cfg).await {
            tracing::warn!(err = %e, "tick failed");
        }
        tokio::time::sleep(std::time::Duration::from_millis(interval)).await;
    }
}
