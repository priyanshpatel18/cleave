---
name: cleave
description: CLEAVE venue context - architecture, services, env vars, endpoints, and runbooks for the SOL options venue on MagicBlock ER. Use when working anywhere in this repo (backend crates, app frontend, program, sdk) so sessions don't re-discover the system from scratch.
---

# CLEAVE - hourly SOL options on MagicBlock

On-chain options venue: Anchor program on Solana **devnet** (base layer) with the
hot path (orderbook + mark) **delegated to the MagicBlock Ephemeral Rollup**.
Current phase: stress-testing MagicBlock cranks/validator on **one hourly
market** (ATM call, expiry at x:00 UTC sharp); user trading is disabled
(observation mode), market maker provides the live book.

- Program ID: `CLVnx6TPbXnhiy6exZUMcGFvEZkPieVwZJcs891ffwFn` (declare_id in
  `programs/cleave/src/lib.rs`, mirrored in `sdk/rust` + `sdk/ts` generated code
  and both `.env`s - keep all in sync when redeploying).
- Layers: base = devnet (Helius RPC in backend/.env), ER = `devnet.magicblock.app`
  (frontend uses `devnet-as`). Book + mark + MM position delegate to the ER while
  live; settlement undelegates after expiry.

## Repo layout

- `programs/cleave/` - Anchor program. `sdk/rust`, `sdk/ts` - codama-generated SDKs.
- `backend/` - Rust workspace (all services share `crates/core`: config, db
  schema, market discovery, PDAs, Pyth oracle reader, wire protocol):
  - **gateway** - WS binary wire fan-out (orderbook/ticker/OI by wire idx; spot is
    venue-wide on every ticker frame) + REST from Postgres + SSE
    (`/admin/stream` 1s health frames, `/admin/txs/stream?market=` realtime tx
    events via logsSubscribe on BOTH layers). Port 8787.
  - **indexer** - read-only; derives fills from book diffs, persists everything;
    also: 1s spot-candle sampler (`spot_candles`, periods 1/60/300/900/3600/14400/86400,
    1s rows pruned after 24h) and close-time compaction (`compact_loop`: tick
    tables of expired markets downsampled to 1 row/min, ledger `compacted_markets`).
  - **lister** - market creation crank (admin key). Single-market mode:
    `CLEAVE_LISTER_SINGLE=1` + `KINDS=call` + `AHEAD=1` + hourly cadence = exactly
    one live ATM call, sticky to an existing market for the expiry.
  - **keeper** - RecordOracleSample (base) + UpdateGreeks + CrankTick + CommitBook
    (ER) per the on-chain Scheduler. Settlement needs ≥3 TWAP samples
    (MIN_TWAP_SAMPLES) or the market bricks.
  - **pricing** - Pyth spot → Black-Scholes mark/greeks → ER MarkState every 1s.
    IV is a fixed env (`CLEAVE_PRICING_IV=0.65`) - known limitation.
  - **settlement** - undelegate + settle after expiry. **liquidator** - margin watch.
  - **mm** - reference quoter: 3-level ladder around mark, 40bps spread, 1s
    cancel/replace epochs, inventory skew. Auto init+deposit+delegate Position per
    market (`CLEAVE_MM_DEPOSIT_MICRO` + `CLEAVE_MM_TOKEN`). Kill: `CLEAVE_MM_PAUSED=1`.
  - **monitor** - per-market `venue_health` row + per-service liveness, 1s.
- `app/` - Next.js 16 (bun, shadcn/ui mandatory, see app/AGENTS.md). Trade
  terminal (`app/trade/terminal`), admin dashboard (`app/admin`).

## Conventions

- Prices micro-USD (1e6); NUMERIC columns travel as decimal strings in JSON.
- Wire protocol: binary frames, byte-identical Rust (`core/src/wire.rs`) ↔ TS
  (`app/lib/cleave/wire.ts`). Wire market indices are append-only per gateway run.
- DB: Postgres in docker (`cleave-postgres`, host port 5433). Schema lives in
  `core/src/db.rs::SCHEMA`, applied idempotently by every service on boot.
- Frontend gateway client: one eager WS singleton (`lib/cleave/gateway.ts`),
  REST base derived from `NEXT_PUBLIC_CLEAVE_GATEWAY_WS`.
- Trading kill-switch: `TRADING_ENABLED` in `app/lib/cleave/config.ts`
  (`NEXT_PUBLIC_TRADING_ENABLED`, default OFF).
- Admin auth: wallet **signs** a login message → `/api/admin/verify` (Next route,
  ed25519 + `CLEAVE_ADMIN_WALLETS` whitelist, server-side env in app/.env) →
  httpOnly HMAC cookie (`CLEAVE_ADMIN_SESSION_SECRET`) → `/api/admin/session`.
  Gateway data itself is public read-only by design.

## Runbooks

- Full stack: `bun run backend:all` (= `backend/run-all.sh`; sources backend/.env,
  starts postgres + builds + runs all services with `[svc]`-prefixed logs).
- Fresh start after redeploy: `CLEAN_DB=true bun run backend:all` (drops schema;
  services recreate it).
- Frontend: `bun dev` in `app/` (localhost:3000). Admin at `/admin`,
  per-market live page at `/admin/market/<pda>` (100vh, SSE txs, 1s clock).
- Load test: `backend/run-soak.sh`; synthetic gateway feed via `CLEAVE_GATEWAY_SYNTH=N`.
- Typecheck app: `bunx tsc --noEmit` in `app/` (repo-root `tests/` has known
  pre-existing errors - ignore those). Backend: `cargo build && cargo test` in `backend/`.

## Known sharp edges

- Keeper "no oracle samples on live markets" → market cannot settle; check
  `[keeper]` logs first. TWAP cover is on the admin dashboard.
- MM quotes fail without Position collateral - deposit happens only at position
  INIT; each hourly market consumes a fresh deposit (devnet USDC from
  faucet.circle.com, mint `4zMMC9srt5Ri5X14GAgXhaHii3GnPAEERYPJgZJDncDU`).
- Services read env at boot - env changes need a restart.
- Chart has no external data: history from gateway `/candles`, live from spot ticks.
