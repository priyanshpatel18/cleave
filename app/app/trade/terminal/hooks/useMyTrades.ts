"use client";

import { useWallet } from "@solana/wallet-adapter-react";
import { useQuery } from "@tanstack/react-query";
import { useActiveBookMarket } from "@/lib/cleave/markets";
import { gatewayHttpBase } from "@/lib/cleave/gateway";

// The connected wallet's own fills on the cleave protocol for the active
// market. This is intentionally NOT the public market tape - a perp/options
// trade-history view must be per-user, never all participants' trades.
export interface MyTrade {
  id: string;
  side: "buy" | "sell";
  price: number; // USD
  size: number; // contracts / SOL
  ts: number; // ms since epoch
  signature?: string;
}

export interface MyTradesState {
  trades: MyTrade[];
  loading: boolean;
}

// Raw shape from the gateway `/fills` endpoint (rest.rs::get_fills).
interface FillRow {
  market: string;
  slot: number;
  seq: number;
  price: string | null; // micro-USD
  qty: string | null; // whole contracts
  maker: string; // base58 owner of the resting order
  taker_side: number; // 0 = taker bought (maker sold), 1 = taker sold (maker bought)
  ts: number; // unix seconds
}

export function useMyTrades(): MyTradesState {
  const { publicKey } = useWallet();
  // Per-user history keys off the LIVE on-chain market the book streams, not the
  // static UI market def (gateway /fills is keyed by the on-chain address).
  const book = useActiveBookMarket();
  const marketAddress = book?.address ?? null;
  const owner = publicKey?.toBase58() ?? null;

  const q = useQuery({
    queryKey: ["cleave", "myTrades", marketAddress, owner],
    enabled: owner !== null && marketAddress !== null,
    staleTime: 10_000,
    refetchInterval: 10_000,
    queryFn: async (): Promise<MyTrade[]> => {
      const base = gatewayHttpBase();
      if (!base || !owner || !marketAddress) return [];
      // The indexer derives fills from book diffs, so only the resting MAKER is
      // attributable. This returns the user's maker fills (their limit orders
      // that got hit); taker fills aren't recoverable from book-diff data and
      // need tx-level indexing (a separate follow-up).
      const url = `${base}/fills?market=${encodeURIComponent(
        marketAddress
      )}&owner=${encodeURIComponent(owner)}`;
      const res = await fetch(url, { cache: "no-store" });
      if (!res.ok) throw new Error(`/fills: ${res.status}`);
      const rows = (await res.json()) as FillRow[];
      if (!Array.isArray(rows)) return [];
      return rows
        .map((r): MyTrade => {
          const price = Number(r.price) / 1e6;
          const size = Number(r.qty);
          return {
            id: `${r.market}-${r.slot}-${r.seq}`,
            // From the MAKER's perspective: taker bought => maker sold, and
            // taker sold => maker bought (inverse of taker_side).
            side: r.taker_side === 1 ? "buy" : "sell",
            price,
            size,
            ts: r.ts * 1000,
          };
        })
        .filter((t) => Number.isFinite(t.price) && Number.isFinite(t.size));
    },
  });

  return {
    trades: q.data ?? [],
    loading: owner !== null && marketAddress !== null && q.isLoading,
  };
}
