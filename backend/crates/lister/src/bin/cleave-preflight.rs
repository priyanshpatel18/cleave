//! Pre-flight funding check + top-up for the MM fleet. Runs BEFORE any service
//! starts and guarantees that every configured market-maker wallet can actually
//! bootstrap:
//!
//!   * its USDC token account exists,
//!   * the account holds the active collateral mint (a wrong mint reverts every
//!     deposit/withdraw with WrongCollateralMint (6012)),
//!   * the balance is at or above the collateral floor (CLEAVE_MM_MIN_BALANCE_MICRO,
//!     default $1M) and the per-market deposit budget; any shortfall is minted
//!     up to the floor using the collateral mint authority (never burns),
//!   * the wallet has SOL for transaction fees (warn-only).
//!
//! Because run-all.sh invokes this on every MM start, the fleet always boots
//! with a full war chest. The mint authority defaults to ~/.config/solana/id.json
//! (override with CLEAVE_MINT_AUTHORITY_KEYPAIR); if it isn't the real authority
//! the top-up is skipped and a below-floor account fails the check as before.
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
use solana_instruction::{AccountMeta, Instruction};
use solana_keypair::Keypair;
use solana_signer::Signer;

const MIN_FEE_LAMPORTS: u64 = 10_000_000; // 0.01 SOL

/// Default per-MM collateral floor: every market-maker token account is topped
/// up to at least this much (micro-USDC) on every start. 1e12 micro = $1,000,000.
const DEFAULT_MIN_BALANCE_MICRO: u64 = 1_000_000_000_000;

/// Classic SPL Token program id (the collateral mint lives here).
const SPL_TOKEN_PROGRAM: &str = "TokenkegQfeZyiNwAJbNbGKPFXCWuBvf9Ss623VQ5DA";

/// Hand-built SPL Token `MintTo`: mint `amount` base units of `mint` into
/// `dest`, signed by the mint `authority`. (No spl-token crate dep in core.)
fn mint_to_ix(mint: &Address, dest: &Address, authority: &Address, amount: u64) -> Instruction {
    let program: Address = SPL_TOKEN_PROGRAM.parse().expect("valid SPL token program id");
    let mut data = Vec::with_capacity(9);
    data.push(7u8); // MintTo instruction tag
    data.extend_from_slice(&amount.to_le_bytes());
    Instruction {
        program_id: program,
        accounts: vec![
            AccountMeta::new(*mint, false),
            AccountMeta::new(*dest, false),
            AccountMeta::new_readonly(*authority, true),
        ],
        data,
    }
}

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

    // Per-MM collateral floor. Every MM token account is topped up to at least
    // this much on every start (mint the shortfall, never burn) so the fleet
    // always boots with a full war chest. Default $1M; tune via env.
    let min_balance = env_u64_or("CLEAVE_MM_MIN_BALANCE_MICRO", DEFAULT_MIN_BALANCE_MICRO);

    // Mint authority for the collateral mint, used to top up below-floor MMs.
    // Defaults to the standard Solana CLI keypair (the devnet mint owner).
    // Optional: if it isn't loadable or isn't the real authority, top-ups are
    // skipped and below-floor accounts simply fail the check as before.
    let authority_path = std::env::var("CLEAVE_MINT_AUTHORITY_KEYPAIR")
        .ok()
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| "~/.config/solana/id.json".to_string());
    let mint_authority: Option<Keypair> = load_keypair_from_path(&authority_path).ok();

    eprintln!();
    eprintln!(
        "  MM funding pre-flight ({} active market(s), budgeting for {}, floor ${:.0})",
        active.len(),
        n_markets,
        min_balance as f64 / 1e6
    );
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
                // Target = the higher of the per-market deposit budget and the
                // configured collateral floor. Below it, mint the shortfall up
                // to the floor (never burn) so every MM boots fully funded.
                let target = required.max(min_balance);
                let mut amount = t.amount;
                if amount < target {
                    let shortfall = target - amount;
                    match (mint, &mint_authority) {
                        (Some(want), Some(auth)) => {
                            let ix = mint_to_ix(&want, &token, &auth.pubkey(), shortfall);
                            match rpc.base.send_ixs(auth, &[ix]).await {
                                Ok(sig) => {
                                    amount = target;
                                    eprintln!(
                                        "    ↑ {:<4} {}  minted {:.2} → {:.2} (sig {})",
                                        mm.label, mm.pubkey,
                                        shortfall as f64 / 1e6, target as f64 / 1e6, sig
                                    );
                                }
                                Err(e) => {
                                    eprintln!(
                                        "    ✗ {:<4} {}  USDC {:.2} < floor {:.2} and top-up failed: {}",
                                        mm.label, mm.pubkey,
                                        amount as f64 / 1e6, target as f64 / 1e6, e
                                    );
                                    failures += 1;
                                    continue;
                                }
                            }
                        }
                        _ => {
                            eprintln!(
                                "    ✗ {:<4} {}  USDC {:.2} < floor {:.2} (no mint authority to top up) - fund {}",
                                mm.label, mm.pubkey,
                                amount as f64 / 1e6, target as f64 / 1e6, token
                            );
                            failures += 1;
                            continue;
                        }
                    }
                }
                eprintln!(
                    "    ✓ {:<4} {}  USDC {:.2} (floor {:.2}){}",
                    mm.label, mm.pubkey,
                    amount as f64 / 1e6, target as f64 / 1e6, sol_note
                );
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

    // Keeper token mint sanity - settlement/liquidator/nuke withdraw to it.
    if let (Some(keeper), Some(want)) = (env_addr("CLEAVE_KEEPER_TOKEN"), mint) {
        match rpc.base.token_account_info(&keeper).await {
            Ok(Some(t)) if t.mint != want => {
                eprintln!(
                    "    ✗ keeper    CLEAVE_KEEPER_TOKEN {} holds mint {} but markets use {} - \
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
    eprintln!("  Pre-flight OK - all MM wallets funded.");
    Ok(())
}
