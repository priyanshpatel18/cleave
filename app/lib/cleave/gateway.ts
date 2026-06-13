"use client";

/**
 * Gateway WebSocket manager: ONE singleton socket outside React, frames routed
 * by wire market index. Decode paths are try/caught; bad frames drop, never throw.
 */

import { useSyncExternalStore } from "react";

import {
  readHeader,
  MsgType,
  Channel,
  encodeSubscribe,
  encodePing,
  decodeSnapshot,
  decodeDelta,
  decodeTicker,
  decodeTrade,
  type Level,
  type Ticker,
  type Trade as WireTrade,
} from "@/lib/cleave/wire";

export type { Trade as WireTrade } from "@/lib/cleave/wire";

const HEARTBEAT_MS = 15_000;
const RECONNECT_MS = 3_000;

// ---------- config ----------

/** Gateway WS URL from env, or `null` when unconfigured (offline-dev). */
export function gatewayWsUrl(): string | null {
  return process.env.NEXT_PUBLIC_CLEAVE_GATEWAY_WS ?? null;
}

/**
 * Gateway REST base: explicit `NEXT_PUBLIC_CLEAVE_GATEWAY_HTTP`, else derived
 * from the WS url (ws->http, strip trailing /ws). `null` when unconfigured.
 */
export function gatewayHttpBase(): string | null {
  const explicit = process.env.NEXT_PUBLIC_CLEAVE_GATEWAY_HTTP?.replace(/\/$/, "");
  if (explicit) return explicit;
  const ws = gatewayWsUrl();
  return (
    ws?.replace(/^wss:/, "https:").replace(/^ws:/, "http:").replace(/\/ws\/?$/, "") ??
    null
  );
}

/** Fallback market index from env (defaults to 0). */
export function gatewayMarketIdx(): number {
  const raw = process.env.NEXT_PUBLIC_CLEAVE_GATEWAY_MARKET_IDX ?? "0";
  const n = Number.parseInt(raw, 10);
  return Number.isFinite(n) ? n : 0;
}

// ---------- connection status store ----------

export type GatewayStatus = "unconfigured" | "connecting" | "live" | "down";

type StatusState = { status: GatewayStatus; lastFrameAt: number | null };

let statusState: StatusState = {
  status: gatewayWsUrl() ? "connecting" : "unconfigured",
  lastFrameAt: null,
};
const statusListeners = new Set<() => void>();

function setStatus(next: Partial<StatusState>) {
  statusState = { ...statusState, ...next };
  for (const l of statusListeners) l();
}

const subscribeStatus = (l: () => void) => {
  statusListeners.add(l);
  return () => {
    statusListeners.delete(l);
  };
};
const getStatus = () => statusState;
const SERVER_STATUS: StatusState = { status: "connecting", lastFrameAt: null };
const getServerStatus = () => SERVER_STATUS;

export function useGatewayStatus(): StatusState {
  return useSyncExternalStore(subscribeStatus, getStatus, getServerStatus);
}

// ---------- per-market data + listeners ----------

export interface GatewayBook {
  bids: Level[];
  asks: Level[];
  mid: bigint | null;
}

export type BookListener = (book: GatewayBook) => void;
export type TickerListener = (ticker: Ticker) => void;
export type SpotListener = (spotMicro: bigint) => void;

type MarketState = {
  bids: Map<string, bigint>;
  asks: Map<string, bigint>;
  book: GatewayBook;
  ticker: Ticker | null;
};

const markets = new Map<number, MarketState>();
const bookListeners = new Map<number, Set<BookListener>>();
const tickerListeners = new Map<number, Set<TickerListener>>();
const spotListeners = new Set<SpotListener>();
let latestSpot: bigint | null = null;

function marketState(idx: number): MarketState {
  let s = markets.get(idx);
  if (!s) {
    s = {
      bids: new Map(),
      asks: new Map(),
      book: { bids: [], asks: [], mid: null },
      ticker: null,
    };
    markets.set(idx, s);
  }
  return s;
}

export function subscribeBook(idx: number, listener: BookListener): () => void {
  let set = bookListeners.get(idx);
  if (!set) {
    set = new Set();
    bookListeners.set(idx, set);
  }
  set.add(listener);
  const s = markets.get(idx);
  if (s && (s.book.bids.length || s.book.asks.length)) listener(s.book);
  return () => {
    set!.delete(listener);
  };
}

export function subscribeTicker(idx: number, listener: TickerListener): () => void {
  let set = tickerListeners.get(idx);
  if (!set) {
    set = new Set();
    tickerListeners.set(idx, set);
  }
  set.add(listener);
  const s = markets.get(idx);
  if (s?.ticker) listener(s.ticker);
  return () => {
    set!.delete(listener);
  };
}

/** Spot is venue-wide (same underlying); fed by every ticker frame. */
type TradeListener = (t: WireTrade) => void;
const tradeListeners = new Map<number, Set<TradeListener>>();

/** Realtime trade prints for one market (wire Trade frames, push). */
export function subscribeTrades(idx: number, listener: TradeListener): () => void {
  let set = tradeListeners.get(idx);
  if (!set) {
    set = new Set();
    tradeListeners.set(idx, set);
  }
  set.add(listener);
  return () => {
    set.delete(listener);
  };
}

export function subscribeSpot(listener: SpotListener): () => void {
  spotListeners.add(listener);
  if (latestSpot !== null) listener(latestSpot);
  return () => {
    spotListeners.delete(listener);
  };
}

// ---------- REST: spot candle history ----------

export interface SpotCandle {
  /** Bucket start, unix seconds (UTC-aligned). */
  time: number;
  open: number;
  high: number;
  low: number;
  close: number;
}

/**
 * Spot OHLC backfill from the gateway `/candles` (micro-USD text -> USD floats).
 * Returns [] when the gateway is unconfigured so the chart degrades to live-only.
 */
export async function fetchCandles(
  periodSecs: number,
  sinceTs = 0
): Promise<SpotCandle[]> {
  const base = gatewayHttpBase();
  if (!base) return [];
  const res = await fetch(
    `${base}/candles?period_secs=${periodSecs}&since=${sinceTs}`,
    { cache: "no-store" }
  );
  if (!res.ok) throw new Error(`/candles: ${res.status}`);
  const rows = (await res.json()) as {
    time: number;
    open: string | null;
    high: string | null;
    low: string | null;
    close: string | null;
  }[];
  if (!Array.isArray(rows)) return [];
  return rows
    .map((r) => ({
      time: r.time,
      open: Number(r.open) / 1e6,
      high: Number(r.high) / 1e6,
      low: Number(r.low) / 1e6,
      close: Number(r.close) / 1e6,
    }))
    .filter(
      (c) =>
        Number.isFinite(c.time) &&
        [c.open, c.high, c.low, c.close].every((v) => Number.isFinite(v) && v > 0)
    );
}

// ---------- the socket ----------

let ws: WebSocket | null = null;
let heartbeat: ReturnType<typeof setInterval> | null = null;
let reconnectTimer: ReturnType<typeof setTimeout> | null = null;
let pingNonce = 0n;
let started = false;

/**
 * Idempotent: the GatewayProvider calls this once on mount; reconnects are
 * internal. No-op when NEXT_PUBLIC_CLEAVE_GATEWAY_WS is unset.
 */
export function connectGateway(): void {
  if (started) return;
  started = true;
  openSocket();
}

function openSocket(): void {
  const url = gatewayWsUrl();
  if (!url) {
    setStatus({ status: "unconfigured" });
    return;
  }

  console.log("[ws] connecting to gateway:", url);
  setStatus({ status: "connecting" });

  let socket: WebSocket;
  try {
    socket = new WebSocket(url);
  } catch (e) {
    console.warn("[ws] failed to open:", e);
    scheduleReconnect();
    return;
  }
  socket.binaryType = "arraybuffer";
  ws = socket;

  socket.onopen = () => {
    console.log("[ws] connected, subscribing to all markets");
    setStatus({ status: "live" });
    try {
      // Wildcard subscribe; frames are routed by idx client-side, so no
      // re-subscription on instrument switch.
      socket.send(
        encodeSubscribe({
          channels: [Channel.Orderbook, Channel.Ticker, Channel.Oi, Channel.Trades],
          markets: [],
        })
      );
    } catch {
      /* ignore */
    }
    heartbeat = setInterval(() => {
      try {
        pingNonce += 1n;
        socket.send(encodePing(pingNonce));
      } catch {
        /* ignore */
      }
    }, HEARTBEAT_MS);
  };

  socket.onmessage = (ev) => {
    if (!(ev.data instanceof ArrayBuffer)) return;
    handleFrame(new Uint8Array(ev.data));
  };

  socket.onclose = () => {
    console.log(`[ws] disconnected, reconnecting in ${RECONNECT_MS / 1000}s`);
    if (heartbeat) {
      clearInterval(heartbeat);
      heartbeat = null;
    }
    setStatus({ status: "down" });
    scheduleReconnect();
  };

  socket.onerror = () => {
    try {
      socket.close(); // onclose handles reconnection
    } catch {
      /* ignore */
    }
  };
}

function scheduleReconnect(): void {
  if (reconnectTimer) return;
  reconnectTimer = setTimeout(() => {
    reconnectTimer = null;
    openSocket();
  }, RECONNECT_MS);
}

// ---------- frame routing ----------

function handleFrame(buf: Uint8Array): void {
  let type: MsgType;
  try {
    ({ type } = readHeader(buf));
  } catch {
    return;
  }
  setStatus({ lastFrameAt: Date.now() });
  try {
    switch (type) {
      case MsgType.OrderbookSnapshot: {
        const snap = decodeSnapshot(buf);
        const s = marketState(snap.marketIdx);
        s.bids.clear();
        s.asks.clear();
        for (const l of snap.bids) s.bids.set(l.price.toString(), l.qty);
        for (const l of snap.asks) s.asks.set(l.price.toString(), l.qty);
        rebuildBook(snap.marketIdx, s);
        break;
      }
      case MsgType.OrderbookDelta: {
        const delta = decodeDelta(buf);
        const s = marketState(delta.marketIdx);
        for (const c of delta.changes) {
          const side = c.side === 0 ? s.bids : s.asks;
          const key = c.price.toString();
          if (c.qty === 0n) side.delete(key);
          else side.set(key, c.qty);
        }
        rebuildBook(delta.marketIdx, s);
        break;
      }
      case MsgType.Ticker: {
        const ticker = decodeTicker(buf);
        const s = marketState(ticker.marketIdx);
        s.ticker = ticker;
        for (const l of tickerListeners.get(ticker.marketIdx) ?? []) l(ticker);
        if (ticker.spot > 0n) {
          latestSpot = ticker.spot;
          for (const l of spotListeners) l(ticker.spot);
        }
        break;
      }
      case MsgType.Trade: {
        const trade = decodeTrade(buf);
        for (const l of tradeListeners.get(trade.marketIdx) ?? []) l(trade);
        break;
      }
      default:
        // Oi / Pong / Error: not consumed by the UI yet.
        break;
    }
  } catch {
    /* malformed frame, drop it */
  }
}

function rebuildBook(idx: number, s: MarketState): void {
  const bids: Level[] = [...s.bids.entries()]
    .map(([price, qty]) => ({ price: BigInt(price), qty }))
    .sort((a, b) => (b.price > a.price ? 1 : b.price < a.price ? -1 : 0));
  const asks: Level[] = [...s.asks.entries()]
    .map(([price, qty]) => ({ price: BigInt(price), qty }))
    .sort((a, b) => (a.price > b.price ? 1 : a.price < b.price ? -1 : 0));
  const bestBid = bids[0]?.price ?? null;
  const bestAsk = asks[0]?.price ?? null;
  const mid = bestBid !== null && bestAsk !== null ? (bestBid + bestAsk) / 2n : null;
  s.book = { bids, asks, mid };
  for (const l of bookListeners.get(idx) ?? []) l(s.book);
}
