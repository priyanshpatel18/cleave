"use client";

/**
 * Static SOL-USDC weekly market definitions: the offline-dev fallback behind
 * `useActiveMarket()`. Expiry timestamps are real so PDA derivation stays stable.
 */

import { useCallback, useEffect, useMemo, useSyncExternalStore } from "react";
import { useQuery } from "@tanstack/react-query";
import { fetchMaybeMarket, type Market } from "@cleave/sdk-ts";
import type { Address } from "@solana/kit";

import { findMarketPda, assetBytes } from "@/lib/cleave/program";
import { createBaseRpc } from "@/lib/solana/kit";
import {
  fetchWireIndices,
  gatewayHttpUrl,
  type RestMarket,
} from "@/lib/cleave/admin";

// ---------- Market constants ----------

export type MarketDef = {
  /** UI id. */
  id: string;
  /** UI label, e.g. "SOL-USDC · 26 Dec 25". */
  label: string;
  /** 8-byte ASCII asset code (e.g. "SOLUSDC "). */
  assetCode: string;
  /** Expiry, seconds since epoch (UTC noon). */
  expiryUnixTs: bigint;
  /** Strike count for the chain. */
  numStrikes: number;
  /** Mocked strike list, USDC. Will route through the on-chain market. */
  strikes: number[];
};

const noonUtc = (year: number, monthIdx0: number, day: number): bigint => {
  return BigInt(Math.floor(Date.UTC(year, monthIdx0, day, 12, 0, 0) / 1000));
};

export const MARKETS: readonly MarketDef[] = [
  {
    id: "SOL-USDC-DEC26",
    label: "SOL-USDC · 26 Dec 25",
    assetCode: "SOLUSDC",
    expiryUnixTs: noonUtc(2025, 11, 26),
    numStrikes: 5,
    strikes: [160, 180, 200, 220, 240],
  },
  {
    id: "SOL-USDC-JAN02",
    label: "SOL-USDC · 02 Jan 26",
    assetCode: "SOLUSDC",
    expiryUnixTs: noonUtc(2026, 0, 2),
    numStrikes: 5,
    strikes: [160, 180, 200, 220, 240],
  },
  {
    id: "SOL-USDC-JAN09",
    label: "SOL-USDC · 09 Jan 26",
    assetCode: "SOLUSDC",
    expiryUnixTs: noonUtc(2026, 0, 9),
    numStrikes: 5,
    strikes: [160, 180, 200, 220, 240],
  },
  {
    id: "SOL-USDC-JAN16",
    label: "SOL-USDC · 16 Jan 26",
    assetCode: "SOLUSDC",
    expiryUnixTs: noonUtc(2026, 0, 16),
    numStrikes: 5,
    strikes: [160, 180, 200, 220, 240],
  },
  {
    id: "SOL-USDC-JAN30",
    label: "SOL-USDC · 30 Jan 26",
    assetCode: "SOLUSDC",
    expiryUnixTs: noonUtc(2026, 0, 30),
    numStrikes: 5,
    strikes: [160, 180, 200, 220, 240],
  },
] as const;

export function findMarketById(id: string): MarketDef | undefined {
  return MARKETS.find((m) => m.id === id);
}

// ---------- Live market registry ----------
//
// Gateway /markets rows (one per on-chain strike × kind) grouped per expiry
// into `MarketDef`; the static `MARKETS` constant is the offline-dev fallback.

const MONTHS = [
  "Jan", "Feb", "Mar", "Apr", "May", "Jun",
  "Jul", "Aug", "Sep", "Oct", "Nov", "Dec",
] as const;

// Hourly cadence lists several expiries per day, so the label always carries
// the UTC time; date alone would render identical entries.
function expiryLabel(expiryTs: number): string {
  const d = new Date(expiryTs * 1000);
  const dd = String(d.getUTCDate()).padStart(2, "0");
  const hh = String(d.getUTCHours()).padStart(2, "0");
  const mm = String(d.getUTCMinutes()).padStart(2, "0");
  return `${dd} ${MONTHS[d.getUTCMonth()]} · ${hh}:${mm} UTC`;
}

export function groupRestMarkets(rows: RestMarket[]): MarketDef[] {
  const byExpiry = new Map<number, Set<number>>();
  const now = Math.floor(Date.now() / 1000);
  for (const r of rows) {
    if (r.expiry_ts <= now) continue; // expired series belong to history
    const strike = Number(r.strike) / 1e6;
    if (!Number.isFinite(strike) || strike <= 0) continue;
    const set = byExpiry.get(r.expiry_ts) ?? new Set<number>();
    set.add(strike);
    byExpiry.set(r.expiry_ts, set);
  }
  return [...byExpiry.entries()]
    .sort(([a], [b]) => a - b)
    .map(([expiryTs, strikes]) => ({
      id: `SOL-USDC-${expiryTs}`,
      label: `SOL-USDC · ${expiryLabel(expiryTs)}`,
      assetCode: "SOLUSDC",
      expiryUnixTs: BigInt(expiryTs),
      numStrikes: strikes.size,
      strikes: [...strikes].sort((a, b) => a - b),
    }));
}

/**
 * Raw live market rows from the gateway (one per on-chain strike × kind),
 * shared by every consumer through one react-query cache entry.
 */
export function useLiveMarketRows(): RestMarket[] | undefined {
  const configured = gatewayHttpUrl() !== null;
  const { data } = useQuery({
    queryKey: ["cleave", "live-markets"],
    queryFn: fetchWireIndices,
    refetchInterval: 60_000,
    enabled: configured,
  });
  return data;
}

/**
 * Live market list from the gateway, falling back to the static `MARKETS`
 * constant when the gateway is unconfigured, unreachable, or empty.
 */
export function useMarkets(): readonly MarketDef[] {
  const data = useLiveMarketRows();
  return useMemo(() => {
    if (!data) return MARKETS;
    const live = groupRestMarkets(data);
    return live.length > 0 ? live : MARKETS;
  }, [data]);
}

// ---------- Active market store ----------
// Module-scoped store so trading components share the selection without prop drilling.

type Listener = () => void;
const listeners = new Set<Listener>();
let activeId: string = MARKETS[0]!.id;

function setActiveMarketId(id: string) {
  if (id === activeId) return;
  activeId = id;
  for (const l of listeners) l();
}

function subscribeActiveMarket(listener: Listener): () => void {
  listeners.add(listener);
  return () => {
    listeners.delete(listener);
  };
}
function getActiveMarketIdSnapshot(): string {
  return activeId;
}
// Server snapshot is the initial id; no SSR mutation path, so it's stable.
function getActiveMarketIdServerSnapshot(): string {
  return MARKETS[0]!.id;
}

export function useActiveMarket(): {
  market: MarketDef;
  markets: readonly MarketDef[];
  setMarketId: (id: string) => void;
} {
  const id = useSyncExternalStore(
    subscribeActiveMarket,
    getActiveMarketIdSnapshot,
    getActiveMarketIdServerSnapshot
  );
  const markets = useMarkets();

  const setMarketId = useCallback((next: string) => {
    setActiveMarketId(next);
  }, []);

  // Stale or pre-hydration ids fall back to the nearest live expiry, then static defs.
  const market = useMemo(
    () =>
      markets.find((m) => m.id === id) ??
      markets[0] ??
      findMarketById(id) ??
      MARKETS[0]!,
    [markets, id]
  );

  return { market, markets, setMarketId };
}

// ---------- Active instrument store ----------
// (strike, kind) within the active expiry; published by the order ticket so
// the gateway book/ticker streams the instrument actually on screen.

export type OptionKindUi = "call" | "put";

type Instrument = { strike: number | null; kind: OptionKindUi };

const instrumentListeners = new Set<Listener>();
let activeInstrument: Instrument = { strike: null, kind: "call" };

export function setActiveInstrument(next: Instrument) {
  if (
    next.strike === activeInstrument.strike &&
    next.kind === activeInstrument.kind
  ) {
    return;
  }
  activeInstrument = next;
  for (const l of instrumentListeners) l();
}

function subscribeInstrument(listener: Listener): () => void {
  instrumentListeners.add(listener);
  return () => {
    instrumentListeners.delete(listener);
  };
}
const getInstrumentSnapshot = () => activeInstrument;
const INSTRUMENT_SERVER: Instrument = { strike: null, kind: "call" };
const getInstrumentServerSnapshot = () => INSTRUMENT_SERVER;

export function useActiveInstrument(): Instrument {
  return useSyncExternalStore(
    subscribeInstrument,
    getInstrumentSnapshot,
    getInstrumentServerSnapshot
  );
}

/**
 * Gateway wire index of the on-chain market matching the active instrument.
 * Null when unknown; callers fall back to the env default.
 */
export function useActiveBookMarket(): {
  idx: number;
  address: string;
} | null {
  const rows = useLiveMarketRows();
  const { market } = useActiveMarket();
  const { strike, kind } = useActiveInstrument();
  return useMemo(() => {
    if (!rows || rows.length === 0) return null;
    const expiry = Number(market.expiryUnixTs);
    const wantKind = kind === "call" ? 0 : 1;
    const inExpiry = rows.filter((r) => r.expiry_ts === expiry);
    if (inExpiry.length === 0) return null;
    const wantStrike = strike ?? Number(inExpiry[0]!.strike) / 1e6;
    const hit =
      inExpiry.find(
        (r) =>
          r.kind === wantKind &&
          Math.abs(Number(r.strike) / 1e6 - wantStrike) < 1e-6
      ) ?? inExpiry[0]!;
    return typeof hit.market_idx === "number"
      ? { idx: hit.market_idx, address: hit.market }
      : null;
  }, [rows, market.expiryUnixTs, strike, kind]);
}

export function useActiveBookIdx(): number | null {
  return useActiveBookMarket()?.idx ?? null;
}

/**
 * Until the user picks a strike, publish the active expiry's first live row as
 * the instrument so the header matches the book `useActiveBookMarket` streams.
 */
export function useSeedInstrument(): void {
  const rows = useLiveMarketRows();
  const { market } = useActiveMarket();
  const { strike } = useActiveInstrument();
  useEffect(() => {
    if (strike !== null || !rows || rows.length === 0) return;
    const expiry = Number(market.expiryUnixTs);
    const row = rows.find((r) => r.expiry_ts === expiry && r.strike !== null);
    if (!row) return;
    setActiveInstrument({
      strike: Number(row.strike) / 1e6,
      kind: row.kind === 0 ? "call" : "put",
    });
  }, [rows, market.expiryUnixTs, strike]);
}

// ---------- Market PDA + account hook ----------

export function useMarketPda(market: MarketDef) {
  return useQuery({
    queryKey: ["cleave", "marketPda", market.id],
    queryFn: async () => {
      const [pda] = await findMarketPda(
        assetBytes(market.assetCode),
        market.expiryUnixTs
      );
      return pda;
    },
    staleTime: Infinity,
  });
}

export function useMarketAccount(marketPda: Address | undefined) {
  return useQuery({
    queryKey: ["cleave", "marketAccount", marketPda ?? null],
    enabled: marketPda !== undefined,
    queryFn: async (): Promise<Market | null> => {
      if (!marketPda) return null;
      const rpc = createBaseRpc();
      const maybe = await fetchMaybeMarket(rpc, marketPda);
      return maybe.exists ? maybe.data : null;
    },
    // Markets only mutate on init; cache aggressively but allow manual invalidate.
    staleTime: 60_000,
  });
}
