//! Environment-driven config shared by every service: dual-connection endpoints,
//! program + delegation ids, DB url, and tuning knobs.

use solana_address::{address, Address};
use std::env;

/// Program id. Source of truth is `cleave_sdk::programs::CLEAVE_ID`; overridable via env
/// for non-default deploys.
pub fn program_id() -> Address {
    match env::var("CLEAVE_PROGRAM_ID") {
        Ok(s) if !s.is_empty() => s.parse().expect("CLEAVE_PROGRAM_ID is not a valid address"),
        _ => cleave_sdk::programs::CLEAVE_ID,
    }
}

/// MagicBlock delegation program: an account owned by this is "delegated to ER".
pub fn delegation_program_id() -> Address {
    match env::var("CLEAVE_DELEGATION_PROGRAM_ID") {
        Ok(s) if !s.is_empty() => s.parse().expect("bad CLEAVE_DELEGATION_PROGRAM_ID"),
        _ => address!("DELeGGvXpWV2fqJUhqcF5ZSYMS4JTLjteaAMARRSaeSh"),
    }
}

#[derive(Debug, Clone)]
pub struct Endpoints {
    /// Primary base-layer RPC (first entry of `base_rpcs`); used for WS derivation.
    pub base_rpc: String,
    /// Primary ER RPC (first entry of `er_rpcs`); used for WS derivation.
    pub er_rpc: String,
    pub base_ws: String,
    pub er_ws: String,
    /// Full base-layer failover pool, in priority order.
    pub base_rpcs: Vec<String>,
    /// Full ER failover pool, in priority order.
    pub er_rpcs: Vec<String>,
}

fn to_ws(http: &str) -> String {
    if let Some(rest) = http.strip_prefix("https") {
        format!("wss{rest}")
    } else if let Some(rest) = http.strip_prefix("http") {
        format!("ws{rest}")
    } else {
        http.to_string()
    }
}

/// Split a comma-separated endpoint list, trimming blanks. `a, b ,c` -> [a, b, c].
fn rpc_list(raw: &str, default: &str) -> Vec<String> {
    let list: Vec<String> = raw
        .split(',')
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .collect();
    if list.is_empty() {
        vec![default.to_string()]
    } else {
        list
    }
}

pub fn endpoints() -> Endpoints {
    let base_raw =
        env::var("CLEAVE_BASE_RPC").unwrap_or_else(|_| "https://api.devnet.solana.com".into());
    let er_raw =
        env::var("CLEAVE_ER_RPC").unwrap_or_else(|_| "https://devnet.magicblock.app".into());
    let base_rpcs = rpc_list(&base_raw, "https://api.devnet.solana.com");
    let er_rpcs = rpc_list(&er_raw, "https://devnet.magicblock.app");
    let base_rpc = base_rpcs[0].clone();
    let er_rpc = er_rpcs[0].clone();
    Endpoints {
        base_ws: env::var("CLEAVE_BASE_WS").unwrap_or_else(|_| to_ws(&base_rpc)),
        er_ws: env::var("CLEAVE_ER_WS").unwrap_or_else(|_| to_ws(&er_rpc)),
        base_rpc,
        er_rpc,
        base_rpcs,
        er_rpcs,
    }
}

pub fn database_url() -> String {
    env::var("CLEAVE_DATABASE_URL")
        .or_else(|_| env::var("DATABASE_URL"))
        .unwrap_or_else(|_| "postgres://cleave:cleave@localhost:5433/cleave".into())
}

pub fn keypair_path() -> Option<String> {
    env::var("CLEAVE_KEYPAIR").ok()
}

pub fn env_num(key: &str, fallback: f64) -> f64 {
    env::var(key).ok().and_then(|s| s.parse().ok()).unwrap_or(fallback)
}

pub fn env_u16(key: &str, fallback: u16) -> u16 {
    env::var(key).ok().and_then(|s| s.parse().ok()).unwrap_or(fallback)
}

/// Collateral/quote token decimals (USDC = 6); matches on-chain COLLATERAL_DECIMALS.
pub const COLLATERAL_DECIMALS: i32 = 6;
/// `contract_size == SCALE_UNIT` => one contract equals one unit of underlying.
pub const SCALE_UNIT: u64 = 1_000_000;
/// WAD greeks scale (1e9).
pub const WAD: i128 = 1_000_000_000;

#[derive(Debug, Clone)]
pub struct GatewayConfig {
    pub host: String,
    pub port: u16,
    pub depth: usize,
}

pub fn gateway_config() -> GatewayConfig {
    GatewayConfig {
        host: env::var("CLEAVE_GATEWAY_HOST").unwrap_or_else(|_| "0.0.0.0".into()),
        port: env_u16("CLEAVE_GATEWAY_PORT", 8787),
        depth: env_u16("CLEAVE_GATEWAY_DEPTH", 20) as usize,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ws_derivation() {
        assert_eq!(to_ws("https://x.io"), "wss://x.io");
        assert_eq!(to_ws("http://x.io"), "ws://x.io");
    }

    #[test]
    fn defaults_present() {
        assert!(!database_url().is_empty());
        assert_eq!(SCALE_UNIT, 1_000_000);
        let _ = program_id(); // must parse the sdk default
    }
}
