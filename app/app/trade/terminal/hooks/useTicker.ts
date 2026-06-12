"use client";

import { useEffect, useState } from "react";

import { subscribeSpot } from "@/lib/cleave/gateway";

/**
 * Venue ticker derived ENTIRELY from our own realtime spot stream: price is
 * the live gateway spot, change/high/low are session figures accumulated
 * since page load. No external exchange data, no backfill.
 */
export interface TickerData {
  price: string;
  change: string;
  changePct: string;
  positive: boolean;
  lastPrice: string;
  oracle: string;
  volume: string;
  oi: string;
  funding: string;
  high: string;
  low: string;
}

function fmt(n: number): string {
  if (n >= 1000)
    return n.toLocaleString("en-US", {
      minimumFractionDigits: 2,
      maximumFractionDigits: 2,
    });
  return n.toFixed(2);
}

type Session = { open: number; high: number; low: number; last: number };

export function useTicker(_symbol: string): TickerData | null {
  const [s, setS] = useState<Session | null>(null);

  useEffect(() => {
    return subscribeSpot((spotMicro) => {
      const price = Number(spotMicro) / 1e6;
      if (!Number.isFinite(price) || price <= 0) return;
      setS((prev) =>
        prev === null
          ? { open: price, high: price, low: price, last: price }
          : {
              ...prev,
              high: Math.max(prev.high, price),
              low: Math.min(prev.low, price),
              last: price,
            }
      );
    });
  }, []);

  if (s === null) return null;
  const change = s.last - s.open;
  const positive = change >= 0;
  const sign = positive ? "+" : "";
  return {
    price: fmt(s.last),
    // Change carries 5dp so micro-moves (5th decimal) register even while
    // prices display at 2dp. Pct renders at 2dp; the leading "-" falls out of
    // the signed value (no "+" on gains — color already signals direction).
    change: sign + change.toFixed(5),
    changePct:
      s.open > 0 ? `${((change / s.open) * 100).toFixed(2)}%` : "-",
    positive,
    lastPrice: fmt(s.last),
    oracle: fmt(s.last),
    volume: "-",
    oi: "-",
    funding: "-",
    high: fmt(s.high),
    low: fmt(s.low),
  };
}
