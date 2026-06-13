# CLEAVE devnet verification runbook

Step-by-step checks for the risky live paths. These are the things that can't be
proven by `cargo test` / `tsc` — they need a running stack, funded keys, and a
real market with open interest. Run them on **devnet** only.

> Why a runbook and not an automated script: every step here sends real
> transactions with admin/keeper authority (settlement, liquidation, force-close,
> deploy). Per the project's own history those are wedge-prone and some are
> irreversible, so each is gated on a human reading the output before the next.

## 0. Preflight (do this first, every session)

- **Program ID is the live one.** `declare_id!` in `programs/cleave/src/lib.rs`,
  `Anchor.toml`, `sdk/rust`, `sdk/ts`, and **both** `.env`s must all read
  `CLVESRs3BJ2eefB5fwgPQFog7KCxmPYMPZ5TSQNjuBXy`. The dead `CLVnx6…` must appear
  nowhere outside historical notes.
  ```bash
  grep -rn "CLVnx6" . --exclude-dir=node_modules --exclude-dir=target   # expect: no hits
  grep -rn "CLVESRs3" Anchor.toml programs backend/.env app/.env 2>/dev/null
  ```
- **Keeper must not miss its TWAP window.** A market expiring while the host
  sleeps misses samples and bricks (3gW9 lesson). Run the stack under
  `caffeinate -dimsu` on macOS for any market you intend to settle.
- **Bring the stack up** (sources `backend/.env`, starts postgres, builds, runs
  all services with `[svc]`-prefixed logs):
  ```bash
  caffeinate -dimsu bun run backend:all        # gateway indexer monitor keeper pricing settlement liquidator lister
  bun run mm:all                               # market maker(s) — NOT part of backend:all
  ```
  Fresh deploy / clean slate: `CLEAN_DB=true bun run backend:all`. Deploying the
  program is a separate, explicitly-approved step — do not auto-deploy.
- **Admin dashboard** is the live cockpit for all of the below:
  `bun dev` in `app/`, then `/admin` and `/admin/market/<pda>` (TWAP cover, OI,
  per-layer tx stream, 1s clock).

---

## 1. Full settlement lifecycle with real OI  *(the single most important check)*

Goal: an expired market with **OI > 0** reaches `settled` and pays out cleanly,
no wedge.

1. **Get real OI on a near-expiry market.** With the MM running, place a user buy
   (or a second MM) so `open_interest_long == open_interest_short > 0`. Confirm
   on `/admin/market/<pda>` (OI panel) or:
   ```bash
   curl -s "$GATEWAY/oi?market=$MKT" | jq '.[0]'
   ```
2. **Watch TWAP samples land in-window.** Settlement needs
   `MIN_TWAP_SAMPLES = 3` samples with `publish_time ∈ [expiry − twap_window,
   expiry]`. The `[keeper]` log emits `RecordOracleSample` each second; the admin
   page shows TWAP cover. **Do not let the host sleep across expiry.**
   ```bash
   # after expiry, confirm the on-chain count the program will see:
   #   settlement service logs "samples_in_window=N" if N < 3 (and parks the market)
   ```
3. **`settle_expiry` runs automatically** once the book is undelegated and ≥3
   samples exist. Expect `[settlement] … "settling expiry"` then
   `… "settled" final_mark=… payout_per_long=…`.
4. **Solvency invariant fires** (new): right after settle the service logs
   `"solvency ok" total_payout=… available=…`, or **`SOLVENCY: …`** at
   `error`/`warn` level if vault+insurance < payout or the strike cap binds. A
   loud SOLVENCY line means stop and investigate before anyone exercises.
5. **Longs exercise, shorts release** — these are **owner-signed** instructions
   (`exercise_long`, `release_collateral`), not keeper-driven. Each long wallet
   calls exercise; each short calls release. (`cleave-nuke` does this only for the
   admin's own position.) Verify the long's collateral token balance increases by
   `long_size × payout_per_long` and the short gets `collateral − liability`.
6. **Market closes cleanly.** Once OI is retired to 0 and positions/fees are
   drained, the close sequence (settlement → observations → mark → scheduler →
   book → insurance → market+vault) succeeds. Confirm the market drops out of
   `/markets`.

**Pass:** `settled=true`, payouts match `payout_per_long`, `solvency ok`, market
gone from discovery. **Fail signature:** `samples_in_window < 3` (bricked — host
slept or window too short) → it parks for auto-close; do **not** force-close an
*unexpired* market to "fix" it (that wedges it — see §4).

---

## 2. Vault solvency at settlement

The venue is fully collateralised at strike, so it *should* always cover longs.
This is now an **explicit, logged invariant** (`settlement::log_solvency` →
`plan::solvency_report`) rather than an assumption. Verify it actually trips:

- **Happy path:** after any normal settle, expect `"solvency ok"` with
  `available ≥ total_payout`.
- **Strike-cap landmine:** for a CALL that settles deep ITM
  (`final_mark > 2 × strike`), expect
  `WARN SOLVENCY: strike cap binding; deep-ITM longs paid less than intrinsic`
  with `capped_loss_per_long`. This is by design (collateralised at strike) but
  must be *visible*, not silent.
- **Manual cross-check:**
  ```bash
  # total owed vs held
  OI=$(curl -s "$GATEWAY/oi?market=$MKT" | jq -r '.[0].oi_long')
  # payout_per_long from the Settlement account (settlement log prints it)
  # vault balance: spl-token balance of vault PDA; insurance: insurance PDA
  spl-token balance --address $(…vault PDA…)
  spl-token balance --address $(…insurance PDA…)
  # assert vault + insurance >= OI * payout_per_long
  ```

**Pass:** `solvency ok` on every solvent settle; a SOLVENCY error only ever
appears with a real shortfall (which on this collateral model should be never —
if it does, there is OI/accounting drift to chase).

---

## 3. Liquidation actually fires

Goal: an underwater margin short gets liquidated, insurance tops up, keeper fee
pays.

1. Ensure `CLEAVE_KEEPER_TOKEN` is set (the liquidator disables submissions
   without it — it still detects, just won't send).
2. Open a margin short, then push it underwater: move spot against it (on a test
   market, drive `CLEAVE_SPOT_USD`/oracle so the short's mark blows past its
   maintenance margin), or write a short with thin collateral.
3. Watch `[liquidator]` (interval `CLEAVE_LIQUIDATOR_INTERVAL_MS`, default 2s):
   expect a `liquidate` submission when the on-chain margin check says underwater.
   Over-eager submits simply bounce — the on-chain check is authoritative.
4. Confirm: the short position is reduced/closed, the insurance fund balance
   changes as expected, and the keeper token account received the liquidation fee
   (`liq_fee_bps`).

**Pass:** liquidate lands, insurance absorbs the deficit, keeper fee credited.

---

## 4. Wedge escape hatches heal (don't trust "success")

`force_settle` and the close/nuke path exist, but close-market has historically
**reported false success on revert** (it "lies"). Verify recovery, don't trust
the log line.

- **`cleave-close-market`** (one expired market; dry-run by default):
  ```bash
  cargo run -p cleave-lister --bin cleave-close-market -- \
      --market <MKT> --token <ADMIN_TOKEN>            # dry-run
  cargo run -p cleave-lister --bin cleave-close-market -- \
      --market <MKT> --token <ADMIN_TOKEN> --execute  # send
  ```
- **`cleave-janitor`** (the manual close path for parked/unsettleable markets —
  undelegate → withdraw+close admin position → close sequence). Skips markets
  with third-party positions.
  ```bash
  cargo run -p cleave-lister --bin cleave-janitor -- <MKT ...>
  ```
- **`cleave-nuke`** (DESTRUCTIVE, all markets, force_settle at strike; `--confirm`
  required; **never mainnet**):
  ```bash
  cargo run -p cleave-lister --bin cleave-nuke              # dry-run
  cargo run -p cleave-lister --bin cleave-nuke --confirm    # send
  ```

**Verify recovery independently of the tool's own output:**
```bash
# the market must actually be gone / settled, not just "reported closed"
curl -s "$GATEWAY/markets" | jq '.[] | select(.market=="'$MKT'")'   # expect empty
```
**Pitfall:** force-closing an *unexpired* market wedges it. Let the hourly/daily
roll or the parked-market auto-close heal naturally where possible; reserve
nuke/janitor for genuinely stuck series.

---

## 5. End-to-end user trade with a real wallet (ER path)

`TRADING_ENABLED=true` (`NEXT_PUBLIC_TRADING_ENABLED`). Verify the whole loop,
especially the fragile ER signing path.

1. In `app/` with `bun dev`, connect a funded devnet wallet. Onboard
   (init Position → deposit devnet USDC → delegate to ER) via the trader banner.
2. Place a **market buy** and a **limit sell**. The ER requires **legacy
   transactions AND `skipPreflight: true`** in the frontend `signAndSend` — a
   versioned tx or preflight on triggers ER `-32003` sigverify failures.
   Confirm both the kit (`app/lib/solana/kit.ts`) send path and the resulting tx
   land on the ER.
3. Verify slippage protection: a market order carries `worst_price` derived from
   the slippage bound (OrderForm → `submitPlaceOrder` `worstPrice`). Set a tiny
   slippage and a moving book → expect on-chain `SlippageExceeded` rejection.
4. Verify trade history: after a resting limit order of yours gets hit, it appears
   in **My Trades** (gateway `/fills?market=&owner=`). Note: only **maker** fills
   are attributable today — taker (market-order) fills are not recoverable from
   book-diff derivation and need a tx-level indexer (tracked follow-up).
5. Let the position ride to expiry and run §1 with this real wallet as the long.

**Pass:** onboarding, market + limit orders, slippage rejection, maker-side trade
history, and exercise-at-expiry all work against the ER with no `-32003`.

---

## Quick green-path checklist

- [ ] §0 program-ID grep clean, stack up under `caffeinate`, MM running
- [ ] §1 OI>0 market settles with ≥3 in-window TWAP samples, closes cleanly
- [ ] §2 `solvency ok` logged on settle (or expected cap-binding WARN)
- [ ] §3 underwater short liquidated, insurance + keeper fee move
- [ ] §4 a deliberately-wedged market actually recovers (verified via `/markets`)
- [ ] §5 real-wallet ER loop incl. legacy-tx + skipPreflight + slippage reject
