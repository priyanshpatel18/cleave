//! Pre-flight funding check for the MM fleet. Verifies, BEFORE any service
//! starts, that every configured market-maker wallet can actually bootstrap:
//!
//!   * its USDC token account exists,
//!   * the account holds the active collateral mint (a wrong mint reverts every
//!     deposit/withdraw with WrongCollateralMint (6012)),
//!   * the balance covers the configured deposit across all active markets,
//!   * the wallet has SOL for transaction fees (warn-only).
//!
//! Also validates CLEAVE_KEEPER_TOKEN's mint, since the settlement/nuke
//! teardown withdraws to it. Exits non-zero when any MM cannot fund itself, so
//! run-all.sh can stop before the services start spewing on-chain reverts.
//!
//!   cargo run -p cleave-lister --bin cleave-preflight

use anyhow::Result;
use cleave_backend_core::{
    config, init_tracing, markets,
    rpc::{dual, load_keypair, load_keypair_from_path},
};
use solana_address::Address;
use solana_signer::Signer;

const MIN_FEE_LAMPORTS: u64 = 10_000_000; // 0.01 SOL

fn env_addr(var: &str) -> Option<Address> {
    std::env::var(var).ok().filter(|s| !s.is_empty()).and_then(|s| s.parse().ok())
}

fn env_u64_or(var: &str, fallback: u64) -> u64 {
    std::env::var(var)
        .ok()
        .filter(|s| !s.is_empty())
        .and_then(|s| s.parse().ok())
        .unwrap_or(fallback)
}

struct MmCheck {
    label: String,
    pubkey: Address,
    token: Option<Address>,
    deposit_micro: u64,
}

#[tokio::main]
async fn main() -> Result<()> {
    init_tracing("preflight");
    let rpc = dual();

    let default_deposit = config::env_num("CLEAVE_MM_DEPOSIT_MICRO", 0.0) as u64;
    let default_token = env_addr("CLEAVE_MM_TOKEN");

    // Main MM (CLEAVE_KEYPAIR) + extra MMs (CLEAVE_MM2..6_KEYPAIR), mirroring
    // run-all.sh's per-instance env fallbacks.
    let mut mms: Vec<MmCheck> = Vec::new();
    match load_keypair() {
        Ok(kp) => mms.push(MmCheck {
            label: "mm".into(),
            pubkey: kp.pubkey(),
            token: default_token,
            deposit_micro: default_deposit,
        }),
        Err(e) => tracing::warn!(err = %e, "preflight: CLEAVE_KEYPAIR not loadable"),
    }
    for n in 2..=6usize {
        let Some(path) = std::env::var(format!("CLEAVE_MM{n}_KEYPAIR")).ok().filter(|s| !s.is_empty()) else {
            continue;
        };
        match load_keypair_from_path(&path) {
            Ok(kp) => mms.push(MmCheck {
                label: format!("mm{n}"),
                pubkey: kp.pubkey(),
                token: env_addr(&format!("CLEAVE_MM{n}_TOKEN")).or(default_token),
                deposit_micro: env_u64_or(&format!("CLEAVE_MM{n}_DEPOSIT_MICRO"), default_deposit),
            }),
            Err(e) => tracing::warn!(mm = n, err = %e, "preflight: bad keypair"),
        }
    }

    // Active (unexpired) markets decide how many per-market deposits each MM
    // bootstraps. No markets yet (fresh nuke) ⇒ assume the lister's usual two.
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)?
        .as_secs() as i64;
    let entries = markets::discover(&rpc.base).await.unwrap_or_default();
    let active: Vec<_> = entries.iter().filter(|m| m.data.expiry_ts > now).collect();
    let n_markets = active.len().max(2) as u64;
    let mint: Option<Address> = active
        .first()
        .map(|m| m.data.collateral_mint)
        .or_else(|| env_addr("CLEAVE_COLLATERAL_MINT"));

    eprintln!();
    eprintln!("  MM funding pre-flight ({} active market(s), budgeting for {})", active.len(), n_markets);
    let mut failures = 0usize;

    for mm in &mms {
        let required = mm.deposit_micro.saturating_mul(n_markets);
        let sol = rpc.base.balance(&mm.pubkey).await.unwrap_or(0);
        let sol_note = if sol < MIN_FEE_LAMPORTS { "  ⚠ low SOL for fees" } else { "" };

        let Some(token) = mm.token else {
            if mm.deposit_micro > 0 {
                eprintln!("    ✗ {:<4} {}  no token account configured (deposit set)", mm.label, mm.pubkey);
                failures += 1;
            } else {
                eprintln!("    ✓ {:<4} {}  no deposit configured{}", mm.label, mm.pubkey, sol_note);
            }
            continue;
        };

        match rpc.base.token_account_info(&token).await {
            Ok(Some(t)) => {
                if let Some(want) = mint {
                    if t.mint != want {
                        eprintln!(
                            "    ✗ {:<4} {}  token {} holds mint {} but markets use {}",
                            mm.label, mm.pubkey, token, t.mint, want
                        );
                        failures += 1;
                        continue;
                    }
                }
                if t.amount < required {
                    eprintln!(
                        "    ✗ {:<4} {}  USDC {:.2} < required {:.2} ({} micro/market × {} markets) — fund {}",
                        mm.label, mm.pubkey,
                        t.amount as f64 / 1e6, required as f64 / 1e6,
                        mm.deposit_micro, n_markets, token
                    );
                    failures += 1;
                } else {
                    eprintln!(
                        "    ✓ {:<4} {}  USDC {:.2} (need {:.2}){}",
                        mm.label, mm.pubkey,
                        t.amount as f64 / 1e6, required as f64 / 1e6, sol_note
                    );
                }
            }
            Ok(None) => {
                eprintln!("    ✗ {:<4} {}  token account {} does not exist", mm.label, mm.pubkey, token);
                failures += 1;
            }
            Err(e) => {
                eprintln!("    ✗ {:<4} {}  token account {} unreadable: {}", mm.label, mm.pubkey, token, e);
                failures += 1;
            }
        }
    }

    // Keeper token mint sanity — settlement/liquidator/nuke withdraw to it.
    if let (Some(keeper), Some(want)) = (env_addr("CLEAVE_KEEPER_TOKEN"), mint) {
        match rpc.base.token_account_info(&keeper).await {
            Ok(Some(t)) if t.mint != want => {
                eprintln!(
                    "    ✗ keeper    CLEAVE_KEEPER_TOKEN {} holds mint {} but markets use {} — \
                     settlement withdrawals will revert (WrongCollateralMint)",
                    keeper, t.mint, want
                );
                failures += 1;
            }
            Ok(None) => {
                eprintln!("    ✗ keeper    CLEAVE_KEEPER_TOKEN {} does not exist", keeper);
                failures += 1;
            }
            _ => eprintln!("    ✓ keeper    CLEAVE_KEEPER_TOKEN mint ok"),
        }
    }

    eprintln!();
    if failures > 0 {
        eprintln!("  Pre-flight FAILED: {failures} problem(s) above. Fund the accounts or fix the env, then re-run.");
        std::process::exit(1);
    }
    eprintln!("  Pre-flight OK — all MM wallets funded.");
    Ok(())
}
