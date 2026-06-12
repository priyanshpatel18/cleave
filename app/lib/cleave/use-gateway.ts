"use client";

/**
 * React hooks over the shared gateway WS socket; hooks return `null` when the
 * gateway is unconfigured. Sizes are rescaled 1e6 (wire) -> 1e9 (UI SIZE_SCALE).
 */

import { useEffect, useState } from "react";

import {
  gatewayMarketIdx,
  gatewayWsUrl,
  subscribeBook,
  subscribeTicker,
  type GatewayBook,
} from "@/lib/cleave/gateway";
import type { Ticker } from "@/lib/cleave/wire";

const SIZE_RESCALE = 1_000; // micro-contracts (1e6) -> UI SIZE_SCALE (1e9)

export interface GatewayRawLevel {
  price: number;
  size: number;
}

export interface GatewayOrderbook {
  asks: GatewayRawLevel[];
  bids: GatewayRawLevel[];
  mid: number | null;
}

function mapBook(book: GatewayBook): GatewayOrderbook {
  const bids = book.bids.map((l) => ({
    price: Number(l.price),
    size: Number(l.qty) * SIZE_RESCALE,
  }));
  const asks = book.asks.map((l) => ({
    price: Number(l.price),
    size: Number(l.qty) * SIZE_RESCALE,
  }));
  const mid = book.mid !== null ? Number(book.mid) : null;
  return { bids, asks, mid };
}

/**
 * Live order book for one wire market index, or `null` when the gateway is
 * unconfigured / no frames have arrived (callers fall back).
 */
export function useGatewayOrderbook(
  marketIdx?: number | null
): GatewayOrderbook | null {
  const [data, setData] = useState<GatewayOrderbook | null>(null);
  // null = instrument not resolved yet -> subscribe to NOTHING (an explicit
  // null must never fall back to idx 0, which may be a stale legacy market).
  const idx = marketIdx === undefined ? gatewayMarketIdx() : marketIdx;

  useEffect(() => {
    if (idx === null || !gatewayWsUrl()) return;
    setData(null); // drop the previous instrument's book on switch
    return subscribeBook(idx, (book) => setData(mapBook(book)));
  }, [idx]);

  return data;
}

export interface GatewayTicker {
  /** Spot price, micro-USDC. */
  spot: bigint;
  /** Option mark price, micro-USDC. */
  markPrice: bigint;
  ivBps: number;
}

/** Live ticker for one wire market index, or `null` when unconfigured. */
export function useGatewayTicker(
  marketIdx?: number | null
): GatewayTicker | null {
  const [data, setData] = useState<GatewayTicker | null>(null);
  const idx = marketIdx === undefined ? gatewayMarketIdx() : marketIdx;

  useEffect(() => {
    if (idx === null || !gatewayWsUrl()) return;
    setData(null);
    return subscribeTicker(idx, (t: Ticker) =>
      setData({ spot: t.spot, markPrice: t.markPrice, ivBps: t.ivBps })
    );
  }, [idx]);

  return data;
}
