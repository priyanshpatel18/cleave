/**
 * Flash Trade execution leg of the CLEAVE delta hedger.
 *
 * Polls the Rust hedger (backend/crates/hedger) for the target perp hedge,
 * maintains a SOL-PERP position to match it, and reports the venue-side leg
 * back via POST /flash-state so the hedger's /status shows both legs.
 *
 *   paper (default)      simulated fills at the hedger's spot — zero deps,
 *                        nothing leaves this process.
 *   FLASH_HEDGE_LIVE=1   routes fills through flash-sdk (see flash-live.ts);
 *                        any failure downgrades that fill to paper and the
 *                        error is reported in /flash-state. The CLEAVE flow
 *                        is never blocked on Flash.
 *
 * Env:
 *   CLEAVE_HEDGER_URL          hedger base url      (http://localhost:8790)
 *   FLASH_HEDGE_LIVE           1 = live execution   (0)
 *   FLASH_HEDGE_POLL_MS        rebalance cadence    (2000)
 *   FLASH_MAX_POSITION_SOL     |position| hard cap  (5)
 */

type HedgerStatus = {
  ts: number;
  net_delta_sol?: number;
  target_hedge_sol?: number;
  min_hedge_sol?: number;
  spot_usd?: number;
  error?: string;
};

const HEDGER_URL = (process.env.CLEAVE_HEDGER_URL ?? "http://localhost:8790").replace(/\/$/, "");
const LIVE = process.env.FLASH_HEDGE_LIVE === "1";
const POLL_MS = Number(process.env.FLASH_HEDGE_POLL_MS ?? 2000);
const MAX_POSITION_SOL = Number(process.env.FLASH_MAX_POSITION_SOL ?? 5);

// Venue-side book (one net SOL-PERP position).
let positionSol = 0;
let entryUsd = 0;
let realizedUsd = 0;
let fills = 0;
let lastFill: Record<string, unknown> | null = null;
let liveError: string | null = null;

// Lazily-initialized live executor; stays null in paper mode or after a
// failed init (we keep paper-hedging either way).
let live: import("./flash-live.ts").FlashLive | null = null;

function applyFill(sizeSol: number, priceUsd: number, venue: string) {
  // Closing part of the position realizes PnL; the rest re-averages entry.
  if (positionSol !== 0 && Math.sign(sizeSol) !== Math.sign(positionSol)) {
    const closed = Math.min(Math.abs(sizeSol), Math.abs(positionSol)) * Math.sign(sizeSol);
    realizedUsd += -closed * (priceUsd - entryUsd);
  }
  const next = positionSol + sizeSol;
  if (positionSol === 0 || Math.sign(next) !== Math.sign(positionSol)) {
    entryUsd = next === 0 ? 0 : priceUsd;
  } else if (Math.abs(next) > Math.abs(positionSol)) {
    entryUsd = (entryUsd * Math.abs(positionSol) + priceUsd * Math.abs(sizeSol)) / Math.abs(next);
  }
  positionSol = next;
  fills += 1;
  lastFill = { ts: Math.floor(Date.now() / 1000), size_sol: sizeSol, price_usd: priceUsd, venue };
  console.log(
    `[fill] ${venue} ${sizeSol > 0 ? "buy" : "sell"} ${Math.abs(sizeSol).toFixed(4)} SOL-PERP ` +
      `@ $${priceUsd.toFixed(2)} -> position ${positionSol.toFixed(4)} SOL`
  );
}

async function rebalance(status: HedgerStatus) {
  const spot = status.spot_usd ?? 0;
  if (!spot || status.target_hedge_sol === undefined) return; // no live market / no mark yet

  const cap = MAX_POSITION_SOL;
  const target = Math.max(-cap, Math.min(cap, status.target_hedge_sol));
  const diff = target - positionSol;
  const minSize = status.min_hedge_sol ?? 0.05;
  if (Math.abs(diff) < minSize) return; // inside the no-trade band

  if (LIVE) {
    if (!live) {
      try {
        const mod = await import("./flash-live.ts");
        live = await mod.connect();
        liveError = null;
        console.log(`[live] connected to Flash pool ${live.pool}`);
      } catch (e) {
        liveError = `flash-sdk init failed: ${(e as Error).message}`;
        console.error(`[live] ${liveError} — hedging on paper`);
      }
    }
    if (live) {
      try {
        const fill = await live.placeMarketOrder(diff, spot);
        applyFill(fill.sizeSol, fill.priceUsd, "flash-trade");
        liveError = null;
        return;
      } catch (e) {
        liveError = `order failed: ${(e as Error).message}`;
        console.error(`[live] ${liveError} — falling back to paper for this fill`);
      }
    }
  }

  applyFill(diff, spot, "paper");
}

async function report(status: HedgerStatus) {
  const spot = status.spot_usd ?? 0;
  const body = {
    live: LIVE && live !== null && liveError === null,
    venue: "flash-trade",
    pool:
      live?.pool ??
      process.env.FLASH_POOL ??
      (process.env.FLASH_CLUSTER === "mainnet-beta" ? "Crypto.1" : "devnet.1"),
    position_sol: positionSol,
    entry_price_usd: entryUsd,
    mark_price_usd: spot,
    unrealized_pnl_usd: positionSol === 0 || !spot ? 0 : positionSol * (spot - entryUsd),
    realized_pnl_usd: realizedUsd,
    fills,
    last_fill: lastFill,
    live_error: liveError,
  };
  await fetch(`${HEDGER_URL}/flash-state`, {
    method: "POST",
    headers: { "content-type": "application/json" },
    body: JSON.stringify(body),
  });
}

console.log(
  `cleave-hedger-flash: ${LIVE ? "LIVE" : "paper"} mode, hedger at ${HEDGER_URL}, ` +
    `cap ${MAX_POSITION_SOL} SOL, poll ${POLL_MS}ms`
);

let warned = false;
while (true) {
  try {
    const res = await fetch(`${HEDGER_URL}/status`);
    const status = (await res.json()) as HedgerStatus;
    if (!status.error) await rebalance(status);
    await report(status);
    warned = false;
  } catch (e) {
    if (!warned) {
      console.error(`hedger unreachable at ${HEDGER_URL} (${(e as Error).message}) — retrying`);
      warned = true;
    }
  }
  await new Promise((r) => setTimeout(r, POLL_MS));
}
