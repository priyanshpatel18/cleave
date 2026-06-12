# CLEAVE Rust backend — service author spec

Build ONE crate under `backend/crates/<name>` (the crate dir + a stub `Cargo.toml`
+ `src/main.rs` already exist — replace them). The shared lib `cleave-backend-core`
is built and green. **Reuse it — do not re-implement wire/bs/decode/pda/rpc/db.**
Hard gate: `cargo test -p cleave-<name>` AND `cargo build -p cleave-<name>` both green,
run from `backend/`. A Postgres is up at `postgres://cleave:cleave@localhost:5433/cleave`.

## Reference implementation
`backend/crates/keeper/` is a complete, working example: pure tested logic in
`src/policy.rs`, thin async loop in `src/main.rs` using SDK instruction builders +
`rpc.send_ixs`. Mirror its structure and Cargo.toml. Keep pure decision logic in a
module with `#[cfg(test)] mod tests`, network/loop behind `#[tokio::main] async fn main`.

## `cleave_backend_core` API
- `init_tracing("name")`, `config::{program_id, endpoints, database_url, env_num, env_u16, gateway_config, SCALE_UNIT, WAD, COLLATERAL_DECIMALS}`.
- `rpc::{dual() -> DualRpc{base,er}, Rpc, load_keypair() -> Keypair, is_delegated(&Address)->bool}`.
  `Rpc::account(&Address) -> Result<Option<Account>>`, `Rpc::program_accounts(&Address)`,
  `Rpc::send_ixs(&Keypair, &[Instruction]) -> Result<Signature>`, field `.client` is the nonblocking RpcClient.
- `markets::{discover(&Rpc) -> Result<Vec<MarketEntry>>, MarketEntry{idx:u16, market:Address, data:Market, pdas:MarketPdas}}`.
  `MarketPdas{book,mark,settlement,oracle,scheduler,vault}` (all `Address`).
- `pda::{market_pda(&underlying,strike,expiry_ts,kind), position_pda(&market,&owner), book_pda, mark_pda, settlement_pda, oracle_pda, scheduler_pda, vault_pda, insurance_pda, portfolio_pda, derive_pdas}`.
- `book::{aggregate(&OrderBook,depth)->AggBook{seq,bids,asks}, diff_levels(&[Level],&[Level],side)->Vec<LevelChange>, derive_fills(&OrderBook,&OrderBook)->Vec<DerivedFill{price,qty,maker:String,taker_side}>}`.
- `wire::{...}` binary protocol: `encode_snapshot/delta/trade/ticker/oi/subscribe/ping/pong/error`,
  `decode_*`, `read_header`, types `OrderbookSnapshot{market_idx,seq,ts,bids,asks}`, `Level{price,qty}`,
  `Ticker{market_idx,spot,mark_price,iv_bps,delta,gamma,vega,theta,slot}`, `Oi`, `Trade`, `MsgType`, `Channel`. Decoders return `Result<_,WireError>` (never panic).
- `bs::{bs(BsInputs{spot,strike,t,vol,rate,kind})->Greeks{price,delta,gamma,vega,theta}, implied_vol(price,spot,strike,t,kind,rate)->Option<f64>, fit_svi(forward,t,&[SmilePoint{strike,iv}])->SviParams, svi_vol(&p,k,t), Kind::{Call,Put}}`.
- `db::{connect()->Result<PgPool>, connect_url(&str), migrate(&PgPool), PgPool}`. sqlx 0.8.
- `sdk` re-export = `cleave_sdk`. Account types: `cleave_backend_core::sdk::accounts::{Market,Position,OrderBook,MarkState,Settlement,Scheduler,Portfolio,OracleObservations}` (each derives BorshDeserialize and has `from_bytes(&[u8])` and a `discriminator` first field). Types: `sdk::types::{Side,OrderType,OptionKind,Order,Obs}`. Instruction builders: `sdk::instructions::*`.

## SDK instruction builders (struct of `Address` account fields + `.instruction()` or `.instruction(Args)`)
Build like keeper: `Liquidate{ keeper, market, mark, position, collateral_mint, insurance, vault, keeper_token, token_program }.instruction()`.
Account fields (all `Address`; pass `signer.pubkey()` for the signer field — `use solana_signer::Signer`):
- `UndelegateBook{ payer, order_book, magic_program, magic_context }.instruction()`
- `SettleExpiry{ caller, market, settlement, order_book, observations }.instruction()`
- `Liquidate{ keeper, market, mark, position, collateral_mint, insurance, vault, keeper_token, token_program }.instruction()`
- `PlaceOrder{ trader, order_book, position }.instruction(PlaceOrderInstructionArgs{ side, order_type, amount:u64, price:u64, client_order_id:u64 })`
- `PlaceMarketOrder{ trader, order_book, position }.instruction(PlaceMarketOrderInstructionArgs{ side, amount, worst_price })`  (optional market/mark fields default via builder; the plain struct has only trader/order_book/position — read the file)
- `CancelOrder{ trader, order_book, position }.instruction(CancelOrderInstructionArgs{ client_order_id })`
- `UpdateGreeks{ cranker, market, mark }.instruction(UpdateGreeksInstructionArgs{ spot:u64, iv_bps:u32 })`
- `CommitMark{ payer, mark, magic_program, magic_context }.instruction()`
MagicBlock consts: `Magic11111111111111111111111111111111111111`, `MagicContext1111111111111111111111111111111` (use `solana_address::address!(...)`).
Submit ER hot-path (place/cancel/match/commit/undelegate/crank/update_greeks) on `rpc.er`; settle_expiry/liquidate/record_oracle_sample on `rpc.base`.

## Cargo.toml deps (copy keeper's, add what you use)
`cleave-backend-core`, `cleave-sdk`, `solana-address`, `solana-instruction`, `solana-keypair`, `solana-signer`, `borsh`, `tokio`, `anyhow`, `tracing` (all `.workspace = true`). Gateway also: `axum`, `futures-util`, `serde_json`, `serde`. Indexer also: `sqlx`, `bs58`.
Decode an account in main: bound `T: borsh::BorshDeserialize`, `T::try_from_slice(&acc.data)` (the struct's first field is the 8-byte discriminator, so this round-trips).

## Account field reference (snake_case, all integers u64/i64/i128/u32/u16, Addresses)
- Position: market, owner, collateral, locked, premium_reserved, resting_sell, long_size, short_size, committed_short, is_margin(bool), bump. (free = collateral - locked - premium_reserved, saturating.)
- Market: admin, underlying, collateral_mint, oracle, oracle_feed_id([u8;32]), strike, expiry_ts, kind(OptionKind), paused(bool), contract_size, twap_window, oracle_max_confidence_bps, fee_bps, liq_shock_bps, liq_fee_bps, open_interest_long, open_interest_short, created_ts, bump.
- MarkState: market, spot, iv_bps, mark_price, delta, gamma, vega, theta, last_update_slot, bump.
- Settlement: market, final_mark, payout_per_long, twap_sample_count, settled(bool), settled_ts, bump.
- OrderBook: see book module; key fields open_interest_long/short, last_commit_slot, fills_since_last_commit, etc.
