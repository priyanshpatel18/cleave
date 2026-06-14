//! Dual-connection RPC plumbing: base layer (custody/settlement) + ER (hot path).
//! Delegated accounts are owned by the delegation program; `is_delegated` picks the side.

use std::fs;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::{Duration, Instant};

use anyhow::{anyhow, Context, Result};
use solana_account::Account;
use solana_address::Address;
use solana_commitment_config::CommitmentConfig;
use solana_instruction::Instruction;
use solana_keypair::Keypair;
use solana_rpc_client::nonblocking::rpc_client::RpcClient;
use solana_rpc_client_api::config::RpcSendTransactionConfig;
use solana_signature::Signature;
use solana_signer::Signer;
use solana_transaction::Transaction;

use crate::config::{self, delegation_program_id, endpoints, keypair_path};

/// Run an async RPC call with bounded retry + endpoint failover.
/// Each retry advances to the next endpoint; success sticky-pins the cursor.
macro_rules! with_retry {
    ($self:expr, $ctx:expr, |$c:ident| $call:expr) => {{
        let this = $self;
        let n = this.clients.len();
        let start = this.cursor.load(Ordering::Relaxed);
        let mut last: Option<anyhow::Error> = None;
        let mut out = None;
        for attempt in 0..this.max_attempts {
            let idx = (start + attempt) % n;
            let $c = &this.clients[idx];
            match $call.await {
                Ok(v) => {
                    this.cursor.store(idx, Ordering::Relaxed);
                    out = Some(v);
                    break;
                }
                Err(e) => {
                    last = Some(anyhow::Error::new(e));
                    if attempt + 1 < this.max_attempts {
                        tokio::time::sleep(this.backoff(attempt)).await;
                    }
                }
            }
        }
        match out {
            Some(v) => Ok(v),
            None => Err(last.unwrap_or_else(|| anyhow!("no endpoints"))),
        }
        .with_context(|| $ctx)
    }};
}

/// One logical RPC endpoint (base or ER), backed by a pool of one-or-more
/// concrete clients for failover. All reads/writes go through `with_retry!`.
pub struct Rpc {
    clients: Vec<RpcClient>,
    /// Index of the currently-preferred endpoint (sticky on success).
    cursor: AtomicUsize,
    max_attempts: usize,
    base_delay_ms: u64,
    confirm_timeout_secs: u64,
}

impl Rpc {
    /// Single-endpoint constructor (kept for back-compat / tests).
    pub fn new(url: String) -> Self {
        Self::with_urls(vec![url])
    }

    /// Build from a failover pool. The first url is the primary; later urls are
    /// tried on retry. At least one url is required.
    pub fn with_urls(urls: Vec<String>) -> Self {
        let clients: Vec<RpcClient> = urls
            .into_iter()
            .map(|u| RpcClient::new_with_commitment(u, CommitmentConfig::confirmed()))
            .collect();
        assert!(!clients.is_empty(), "Rpc requires at least one endpoint url");
        Rpc {
            clients,
            cursor: AtomicUsize::new(0),
            max_attempts: (config::env_num("CLEAVE_RPC_MAX_ATTEMPTS", 4.0) as usize).max(1),
            base_delay_ms: config::env_num("CLEAVE_RPC_RETRY_BASE_MS", 250.0) as u64,
            confirm_timeout_secs: config::env_num("CLEAVE_TX_CONFIRM_SECS", 30.0) as u64,
        }
    }

    /// Exponential backoff (capped) for retry attempt `n`.
    fn backoff(&self, attempt: usize) -> Duration {
        Duration::from_millis(self.base_delay_ms << attempt.min(4))
    }

    /// The currently-preferred client (points at the last endpoint that worked).
    fn primary(&self) -> &RpcClient {
        &self.clients[self.cursor.load(Ordering::Relaxed) % self.clients.len()]
    }

    /// Fetch an account, returning None when it does not exist.
    pub async fn account(&self, key: &Address) -> Result<Option<Account>> {
        let res = with_retry!(self, format!("get_account {key}"), |c| c
            .get_account_with_commitment(key, CommitmentConfig::confirmed()))?;
        Ok(res.value)
    }

    /// All accounts owned by `program` (used for discovery; filter client-side).
    pub async fn program_accounts(&self, program: &Address) -> Result<Vec<(Address, Account)>> {
        with_retry!(self, format!("get_program_accounts {program}"), |c| c
            .get_program_accounts(program))
    }

    /// Current slot on this endpoint.
    pub async fn slot(&self) -> Result<u64> {
        with_retry!(self, "get_slot".to_string(), |c| c.get_slot())
    }

    /// Lamport balance of an account.
    pub async fn balance(&self, key: &Address) -> Result<u64> {
        with_retry!(self, format!("get_balance {key}"), |c| c.get_balance(key))
    }

    /// Minimal SPL token-account view (mint / owner / amount), parsed straight
    /// from the raw account data. Returns None when the account doesn't exist.
    pub async fn token_account_info(&self, key: &Address) -> Result<Option<TokenAccountInfo>> {
        let Some(acc) = self.account(key).await? else {
            return Ok(None);
        };
        if acc.data.len() < 72 {
            return Err(anyhow!("{key} is not an SPL token account"));
        }
        Ok(Some(TokenAccountInfo {
            mint: Address::try_from(&acc.data[0..32]).map_err(|e| anyhow!("bad mint: {e}"))?,
            owner: Address::try_from(&acc.data[32..64]).map_err(|e| anyhow!("bad owner: {e}"))?,
            amount: u64::from_le_bytes(acc.data[64..72].try_into().unwrap()),
        }))
    }

    /// Sign, send (skip-preflight), and confirm a set of instructions.
    pub async fn send_ixs(&self, payer: &Keypair, ixs: &[Instruction]) -> Result<Signature> {
        let blockhash = with_retry!(self, "get_latest_blockhash".to_string(), |c| c
            .get_latest_blockhash())?;
        let tx =
            Transaction::new_signed_with_payer(ixs, Some(&payer.pubkey()), &[payer], blockhash);
        let cfg = RpcSendTransactionConfig {
            skip_preflight: true,
            ..Default::default()
        };
        // Re-sending the same signed tx is idempotent (dedup by signature), so cross-endpoint retry is safe.
        let sig = with_retry!(self, "send_transaction".to_string(), |c| c
            .send_transaction_with_config(&tx, cfg.clone()))?;
        // get_signature_status_* surfaces a reverted tx immediately;
        // confirm_transaction() would spin until timeout on every program revert.
        let deadline = Instant::now() + Duration::from_secs(self.confirm_timeout_secs);
        loop {
            match self
                .primary()
                .get_signature_status_with_commitment_and_history(
                    &sig,
                    CommitmentConfig::confirmed(),
                    false,
                )
                .await
            {
                Ok(Some(Ok(()))) => return Ok(sig),
                Ok(Some(Err(e))) => return Err(anyhow!("tx {sig} reverted: {e}")),
                Ok(None) | Err(_) => {} // not yet visible or transient RPC hiccup
            }
            if Instant::now() >= deadline {
                return Err(anyhow!("tx {sig} not confirmed within timeout"));
            }
            tokio::time::sleep(Duration::from_millis(400)).await;
        }
    }
}

/// Minimal SPL token-account view returned by [`Rpc::token_account_info`].
pub struct TokenAccountInfo {
    pub mint: Address,
    pub owner: Address,
    pub amount: u64,
}

/// Base + ER endpoints, ready to use.
pub struct DualRpc {
    pub base: Rpc,
    pub er: Rpc,
}

pub fn dual() -> DualRpc {
    let ep = endpoints();
    DualRpc {
        base: Rpc::with_urls(ep.base_rpcs),
        er: Rpc::with_urls(ep.er_rpcs),
    }
}

/// An account owned by the delegation program is delegated to the ER.
pub fn is_delegated(owner: &Address) -> bool {
    *owner == delegation_program_id()
}

/// Load a signer from CLEAVE_KEYPAIR (a keypair file path or an inline JSON
/// byte array - see [`load_keypair_from_path`]).
pub fn load_keypair() -> Result<Keypair> {
    let src = keypair_path().ok_or_else(|| anyhow!("CLEAVE_KEYPAIR not set"))?;
    load_keypair_from_path(&src)
}

/// Load a keypair from either an inline JSON byte array (the contents of an
/// `id.json`, for hosts without a filesystem) or a path to such a file (`~`
/// expanded). Detected by a leading `[`. Despite the name, the same loader
/// backs CLEAVE_KEYPAIR, the MM keypairs, and the mint-authority keypair.
pub fn load_keypair_from_path(src: &str) -> Result<Keypair> {
    let src = src.trim();
    let raw = if src.starts_with('[') {
        src.to_owned()
    } else {
        let path = if let Some(rest) = src.strip_prefix('~') {
            format!("{}{}", std::env::var("HOME").unwrap_or_default(), rest)
        } else {
            src.to_owned()
        };
        fs::read_to_string(&path).with_context(|| format!("read keypair {path}"))?
    };
    let bytes: Vec<u8> = serde_json::from_str(&raw).context("parse keypair json")?;
    Keypair::try_from(&bytes[..]).map_err(|e| anyhow!("bad keypair: {e}"))
}
