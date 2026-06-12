use anchor_lang::prelude::*;
use anchor_spl::token_interface::{self, Mint, TokenAccount, TokenInterface, TransferChecked};

use crate::constants::MARKET_SEED;
use crate::state::Market;

pub mod admin;
pub mod closures;
pub mod collateral;
pub mod delegation;
pub mod greeks;
pub mod margin;
pub mod oracle_crank;
pub mod portfolio;
pub mod scheduler;
pub mod settlement;
pub mod trading;

pub use admin::*;
pub use closures::*;
pub use collateral::*;
pub use delegation::*;
pub use greeks::*;
pub use margin::*;
pub use oracle_crank::*;
pub use portfolio::*;
pub use scheduler::*;
pub use settlement::*;
pub use trading::*;

/// Transfers `amount` out of the market vault, signed by the market PDA.
/// Token-interface `transfer_checked` so SPL and Token-2022 (incl. hooks) work.
pub(crate) fn transfer_from_vault<'info>(
    market: &Account<'info, Market>,
    mint: &InterfaceAccount<'info, Mint>,
    vault: &InterfaceAccount<'info, TokenAccount>,
    dest: &InterfaceAccount<'info, TokenAccount>,
    token_program: &Interface<'info, TokenInterface>,
    amount: u64,
    hook_accounts: &[AccountInfo<'info>],
) -> Result<()> {
    let (strike_le, expiry_le, kind_b, bump_b) = market.seed_parts();
    let seeds: [&[u8]; 6] = [
        MARKET_SEED,
        market.underlying.as_ref(),
        &strike_le,
        &expiry_le,
        &kind_b,
        &bump_b,
    ];
    let signer: &[&[&[u8]]] = &[&seeds];
    token_interface::transfer_checked(
        CpiContext::new_with_signer(
            token_program.to_account_info(),
            TransferChecked {
                from: vault.to_account_info(),
                mint: mint.to_account_info(),
                to: dest.to_account_info(),
                authority: market.to_account_info(),
            },
            signer,
        )
        .with_remaining_accounts(hook_accounts.to_vec()),
        amount,
        mint.decimals,
    )
}
