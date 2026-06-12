"use client";

import { useGatewayOrderbook } from "@/lib/cleave/use-gateway";
import { useActiveBookIdx } from "@/lib/cleave/markets";

export interface RawPriceLevel {
  price: number;
  size: number;
}

export interface OrderbookRaw {
  asks: RawPriceLevel[];
  bids: RawPriceLevel[];
  mid: number | null;
}

export interface OrderbookState extends OrderbookRaw {
  loading: boolean;
}

const EMPTY: OrderbookState = { asks: [], bids: [], mid: null, loading: true };

/**
 * The selected instrument's REAL on-chain book from the gateway - nothing
 * else. No spot-exchange stand-in: until the instrument resolves and frames
 * arrive, the book is simply loading/empty, which is the truth.
 */
export function useOrderbook(): OrderbookState {
  const bookIdx = useActiveBookIdx();
  const gateway = useGatewayOrderbook(bookIdx);

  if (!gateway) return EMPTY;
  return { asks: gateway.asks, bids: gateway.bids, mid: gateway.mid, loading: false };
}
