"use client";

import { useEffect, useMemo, useState } from "react";
import { useQuery } from "@tanstack/react-query";

import { gatewayHttpUrl } from "@/lib/cleave/admin";
import { subscribeTrades } from "@/lib/cleave/gateway";
import { useActiveBookMarket } from "@/lib/cleave/markets";

/**
 * Recent fills of the SELECTED instrument — venue data only.
 *
 * Two sources merged: the indexer's REST backfill (`/fills`, polled slowly)
 * seeds history, and the gateway's binary WS Trade frames stream new prints
 * the moment they happen, so the Trades panel ticks in realtime.
 */

const TRADES_LIMIT = 50;
const POLL_MS = 10_000;

export interface Trade {
  id: number;
  /** micro-USDC (UI divides by 1e6). */
  price: number;
  /** WHOLE contracts (1 contract = 1 SOL notional). */
  size: number;
  side: "bid" | "ask";
  taker: string;
  created_at: string;
}

export interface TradesState {
  trades: Trade[];
  loading: boolean;
}

interface FillRow {
  slot: number;
  seq: number;
  price: string | null;
  qty: string | null;
  maker: string;
  taker_side: number;
  ts: number;
}

export function useRecentTrades(): TradesState {
  const bookMarket = useActiveBookMarket();
  const base = gatewayHttpUrl();
  const idx = bookMarket?.idx ?? null;

  // Live prints, pushed over the WS the instant a fill lands.
  const [live, setLive] = useState<Trade[]>([]);
  useEffect(() => {
    setLive([]); // market switched — drop the old market's prints
    if (idx === null) return;
    return subscribeTrades(idx, (t) => {
      const trade: Trade = {
        id: Number(t.seq),
        price: Number(t.price),
        size: Number(t.qty),
        side: t.takerSide === 0 ? "bid" : "ask",
        taker: "",
        created_at: new Date(Number(t.ts) * 1000).toISOString(),
      };
      setLive((prev) => [trade, ...prev].slice(0, TRADES_LIMIT));
    });
  }, [idx]);

  // Slow REST backfill (history before the socket connected).
  const { data, isLoading } = useQuery({
    queryKey: ["cleave", "fills", bookMarket?.address ?? null],
    enabled: base !== null && bookMarket !== null,
    refetchInterval: POLL_MS,
    queryFn: async (): Promise<Trade[]> => {
      const res = await fetch(
        `${base}/fills?market=${encodeURIComponent(bookMarket!.address)}&since=0`,
        { cache: "no-store" }
      );
      if (!res.ok) throw new Error(`fills: ${res.status}`);
      const rows: FillRow[] = await res.json();
      if (!Array.isArray(rows)) return [];
      return rows.slice(0, TRADES_LIMIT).map((f) => ({
        id: f.seq,
        price: Number(f.price ?? 0),
        size: Number(f.qty ?? 0), // whole contracts
        side: (f.taker_side === 0 ? "bid" : "ask") as "bid" | "ask",
        taker: f.maker,
        created_at: new Date(f.ts * 1000).toISOString(),
      }));
    },
  });

  // Live first, backfill behind it, deduped by fill sequence number.
  const trades = useMemo(() => {
    const seen = new Set(live.map((t) => t.id));
    const merged = [...live, ...(data ?? []).filter((t) => !seen.has(t.id))];
    return merged.slice(0, TRADES_LIMIT);
  }, [live, data]);

  return { trades, loading: isLoading && live.length === 0 };
}
