# CLEAVE backend (Rust)

Off-chain services for the CLEAVE on-chain options venue. A Cargo workspace
sharing one library (`cleave-backend-core`) so decoders, the binary wire protocol,
pricing math, the DB schema, and the dual-RPC plumbing have a single source of
truth. Rust throughout for throughput and predictable latency on the hot path.

```
backend/
  Cargo.toml            workspace (separate from the on-chain program workspace)
  crates/
    core/               cleave-backend-core — wire, bs, book, pda, config, rpc, db, markets
    indexer/            ER+base polling -> Postgres (fills/OI/IV/positions/settlement)
    gateway/            axum binary WS fan-out + REST history + /risk dashboard
    keeper/             crank operator (oracle samples, greeks, commit cadence)
    liquidator/         watches margin on the ER, fires liquidations
    settlement/         expiry state machine: undelegate -> settle_expiry
    pricing/            implied-vol + SVI surface, greeks feeder -> update_greeks
    mm/                 market-maker quoting + reference bot
    lister/             daily market creation: strike ladder, init, schedule, delegate
    monitor/            venue-health sampler -> venue_health table -> /admin/health
    hedger/             MM net-delta watcher -> target Flash Trade perp hedge (:8790)
  hedger-flash/         TS executor for the hedger: paper fills by default,
                        flash-sdk live fills behind FLASH_HEDGE_LIVE=1
  docker-compose.yml    Postgres only (services are native binaries)
  RUST_SPEC.md          service-author contract against cleave-backend-core
  AUDIT.md              security & robustness audit
```

## Architecture

Two chains, one program ([`../programs/cleave`](../programs/cleave)). The **base layer** owns custody and
settlement; the **MagicBlock ER** owns the hot path. Accounts delegated to the ER
are owned by the delegation program — `rpc::is_delegated` decides which side to use.

- **Reads** use the nonblocking `solana-rpc-client`. **Writes** build instructions
  with the generated `cleave-sdk` (split-crate Solana) and submit via
  `rpc::send_ixs` (sign + send skip-preflight + confirm).
- **The gateway streams binary** (`crates/core/src/wire.rs`): an aggregated 20-level
  book snapshot is ~340 bytes vs ~1.5 KB of JSON; deltas are a few bytes per changed
  level. The protocol is **byte-identical to the browser client**
  (`app/lib/cleave/wire.ts`) — proven by a TS wire client round-tripping against the
  live Rust gateway (see AUDIT.md).
- **Fills without events.** The program emits no events, so the indexer derives fills
  by diffing committed `OrderBook` snapshots (`book::derive_fills`); the monotonic OI
  delta is the volume ground truth.

## Run it

```bash
cp backend/.env.example backend/.env   # CLEAVE_KEYPAIR, RPCs, CLEAVE_MARKETS
bun run backend:all                # ONE GO: Postgres + build + every service
                                   # (prefixed logs, Ctrl-C stops everything;
                                   #  CLEAVE_RUN_MM=1 adds the reference MM)
```

Or piecemeal:

```bash
bun run backend:up                 # Postgres (only container), host :5433
bun run backend:build              # cargo build (whole workspace)
bun run backend:test               # cargo test (includes DB-backed integration tests)

bun run gateway                    # binary WS + REST on :8787
bun run indexer
bun run keeper
bun run liquidator
bun run settlement
bun run pricing
bun run mm
bun run lister                     # daily series creation (admin key)
bun run monitor                    # venue-health sampler for /admin
# (each maps to `cargo run -p cleave-<name>`)
```

## Key handling

**Keys never leave self-hosted boxes.** The signing cranks (keeper, settlement,
pricing, liquidator, mm, lister) read `CLEAVE_KEYPAIR` from local disk and run
on infrastructure you control — never on Vercel or any other shared cloud, and
never in the frontend bundle. The app signs exclusively through the user's
wallet adapter; admin-gated instructions (`initialize_market`, `set_schedule`,
delegation) are open to *attempt* from any wallet and the program rejects
non-admin signers on-chain (`has_one = admin`) — authorization lives in the
program, not in where a key file sits. The gateway and monitor are read-only
and hold no key material at all (the monitor watches the cranker balance via
`CLEAVE_CRANKER_PUBKEY`, a public address). Per AUDIT.md, the crank key should
be a dedicated low-privilege wallet; only the lister needs the market admin key.

## Market lifecycle (hourly now, daily/weekly later)

With the full service set running, the venue is hands-off on any cadence —
`CLEAVE_LISTER_CADENCE=hourly` (default) lists a fresh series at every top of
hour; switch to `daily` / `weekly` (with `CLEAVE_LISTER_EXPIRY_HOUR_UTC` /
`CLEAVE_LISTER_EXPIRY_WEEKDAY`) when the venue matures — no code changes:

1. **List** — the lister maintains `CLEAVE_LISTER_AHEAD` upcoming expiries on
   the cadence. Per expiry it reads spot from the Pyth
   pull account, derives a `CLEAVE_LISTER_STRIKES`-strike ladder
   (`CLEAVE_LISTER_STEP_USD` spacing), and for each missing (strike, kind)
   sends one tx: `initialize_market` + book + settlement + oracle + mark +
   scheduler + `set_schedule`, then delegates book + mark to the ER.
   Idempotent and self-healing (a zeroed schedule or missing delegation is
   fixed on the next tick). `CLEAVE_KEYPAIR` must be the market admin.
2. **Trade** — keeper records oracle samples / refreshes greeks / commits the
   book on cadence; pricing pushes mark+IV from live Pyth spot; mm quotes;
   liquidator watches margin. Crank services re-run market discovery every
   `CLEAVE_DISCOVERY_INTERVAL_MS` (default 60s) so new series are picked up
   without restarts. (The gateway assigns wire market indices at startup —
   restart it after listing if WS clients need the new series; REST sees them
   immediately via the indexer.)
3. **Settle** — at expiry the settlement service undelegates the book and calls
   `settle_expiry`; the program TWAPs the keeper's recorded samples on-chain.
   Traders then claim with `exercise_long` / `release_collateral` (owner-signed
   by design — no crank involved).
4. **Watch** — the monitor writes per-market `venue_health` rows (delegation,
   commit lag, oracle age, TWAP sample coverage, OI, settlement, cranker SOL);
   the gateway serves them at `/admin/health`; the app renders them at `/admin`.

## Run your own market maker

The reference MM (`bun run mm`, or `CLEAVE_RUN_MM=1 bun run backend:all`)
quotes a symmetric ladder around each live market's mark and now bootstraps
itself: on first sight of a live series it initializes its Position, deposits
collateral when configured, and delegates the Position to the ER. To go from
zero to quoting:

1. Fund the `CLEAVE_KEYPAIR` wallet with devnet SOL (fees) and devnet USDC
   (`4zMMC9srt5Ri5X14GAgXhaHii3GnPAEERYPJgZJDncDU`) in a token account.
2. Set `CLEAVE_MM_DEPOSIT_MICRO` (e.g. `100000000` = 100 USDC per market) and
   `CLEAVE_MM_TOKEN` (the wallet's USDC token account) in `backend/.env`.
3. `bun run mm`. Ladder shape via `CLEAVE_MM_SPREAD_BPS` / `CLEAVE_MM_LEVELS` /
   `CLEAVE_MM_SIZE_MICRO`; `CLEAVE_MM_PAUSED=1` is the kill switch (cancels
   everything, places nothing).

Once it quotes, the order book / depth / fills in the app fill in — they
render only real venue data.

### Delta hedging on Flash Trade (MM-only, optional)

`CLEAVE_RUN_MM=1` also starts the hedger pair. `cleave-hedger` (read-only:
takes `CLEAVE_MM_PUBKEY`, never a keypair) sums the MM's net option delta
across live markets each tick and serves the offsetting perp target at
`:8790/status`; `hedger-flash/` polls it and maintains a SOL-PERP position on
Flash Trade to match — **paper fills by default** (zero deps, nothing leaves
the process). `FLASH_HEDGE_LIVE=1` + a funded `FLASH_KEYPAIR` routes fills
through `flash-sdk`; any live failure downgrades that fill to paper and shows
as "live leg degraded" on `/admin`, so the CLEAVE flow never blocks on Flash.
`FLASH_MAX_POSITION_SOL` hard-caps the venue-side position in both modes.

**TWAP cadence invariant:** `settle_expiry` requires ≥ 3 samples
(`MIN_TWAP_SAMPLES`) inside `twap_window` (lister default: 10min for hourly
markets, 1h for daily/weekly), filtered by confidence. The lister writes a 60s
oracle interval into each scheduler → 10–60 samples/window against a 96-slot
on-chain ring (`MAX_OBS`). Don't raise `CLEAVE_LISTER_ORACLE_INTERVAL_SECS`
above `twap_window / MIN_TWAP_SAMPLES` or settlement can brick with
`OracleTooStale`. The monitor's "TWAP cover" column shows the live in-window
sample count per market.

## Frontend wiring

- **Live market data** over the binary gateway, decoded in the browser by
  `app/lib/cleave/wire.ts` (the JS twin of the Rust protocol). Set
  `NEXT_PUBLIC_CLEAVE_GATEWAY_WS` to switch the order book / ticker off the
  Binance/CoinGecko dev fallback onto real program data.
- **Order placement** via the generated SDK + wallet adapter
  (`app/lib/cleave/order.ts`): limit -> `place_order`, market -> `place_market_order`.

## Gateway API

REST: `GET /markets`, `/fills?market=&since=`, `/oi`, `/iv`, `/settlement`,
`/risk` (global internal dashboard: OI, commit lag, oracle staleness, settled flag;
add `?market=` for one market), `/admin/health` (monitor's venue_health — latest
row per market, or `?market=&since=` for the time series), `/health`.

WebSocket (`/ws`, binary): client sends `Subscribe` + `Ping`; server streams
`OrderbookSnapshot` on subscribe, then `Delta`/`Ticker`/`Oi` frames, and `Pong`.
Malformed frames get a bounded `Error` frame — the server never panics on input.
