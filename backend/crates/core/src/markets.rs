//! Market discovery + a stable u16 index per market for the wire layer.
//! Uses CLEAVE_MARKETS allowlist if set; undecodable accounts are skipped, not fatal.

use std::env;

use anyhow::Result;
use cleave_sdk::accounts::Market;
use solana_address::Address;

use crate::config::program_id;
use crate::pda::{derive_pdas, MarketPdas};
use crate::rpc::Rpc;

#[derive(Clone)]
pub struct MarketEntry {
    pub idx: u16,
    pub market: Address,
    pub data: Market,
    pub pdas: MarketPdas,
}

pub async fn discover(rpc: &Rpc) -> Result<Vec<MarketEntry>> {
    let explicit: Vec<String> = env::var("CLEAVE_MARKETS")
        .unwrap_or_default()
        .split(',')
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .collect();

    let mut entries = Vec::new();

    if !explicit.is_empty() {
        for s in explicit {
            let Ok(key) = s.parse::<Address>() else {
                tracing::warn!(market = %s, "bad CLEAVE_MARKETS entry; skipping");
                continue;
            };
            if let Some(acc) = rpc.account(&key).await? {
                if let Some(m) = try_decode(&key, &acc.data) {
                    entries.push(MarketEntry {
                        idx: entries.len() as u16,
                        market: key,
                        data: m,
                        pdas: derive_pdas(&key),
                    });
                }
            }
        }
        return Ok(entries);
    }

    let mut accounts = rpc.program_accounts(&program_id()).await?;
    accounts.sort_by(|a, b| a.0.to_string().cmp(&b.0.to_string()));

    // Far-future expiries are debris from old deploys/tests with junk marks;
    // skip them (an explicit CLEAVE_MARKETS list bypasses this filter).
    let horizon_secs =
        (crate::config::env_num("CLEAVE_MAX_EXPIRY_DAYS", 30.0) * 86_400.0) as i64;
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0);

    for (key, acc) in accounts {
        if let Some(m) = try_decode(&key, &acc.data) {
            if m.expiry_ts > now + horizon_secs {
                tracing::debug!(market = %key, expiry = m.expiry_ts, "skipping far-future market");
                continue;
            }
            entries.push(MarketEntry {
                idx: entries.len() as u16,
                market: key,
                data: m,
                pdas: derive_pdas(&key),
            });
        }
    }
    Ok(entries)
}

fn try_decode(key: &Address, data: &[u8]) -> Option<Market> {
    match Market::from_bytes(data) {
        Ok(m) if data.len() == Market::LEN => Some(m),
        _ => {
            tracing::debug!(market = %key, bytes = data.len(), "skipping undecodable market");
            None
        }
    }
}
