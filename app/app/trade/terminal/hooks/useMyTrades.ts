"use client";

import { useWallet } from "@solana/wallet-adapter-react";
import { useQuery } from "@tanstack/react-query";
import { useActiveMarket } from "@/lib/cleave/markets";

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

export function useMyTrades(): MyTradesState {
  const { publicKey } = useWallet();
  const { market } = useActiveMarket();
  const owner = publicKey?.toBase58() ?? null;

  const q = useQuery({
    queryKey: ["cleave", "myTrades", market.id, owner],
    enabled: owner !== null,
    staleTime: 10_000,
    queryFn: async (): Promise<MyTrade[]> => {
      // TODO: read this trader's on-chain fills for the active market once
      // the protocol exposes a fills / trade-history account. That lands
      // with `place_order` + the matching engine (weeks 3-4, see
      // lib/cleave/order.ts). Until then there is no per-user history to
      // show - return empty rather than surfacing market-wide prints.
      return [];
    },
  });

  return {
    trades: q.data ?? [],
    loading: owner !== null && q.isLoading,
  };
}
