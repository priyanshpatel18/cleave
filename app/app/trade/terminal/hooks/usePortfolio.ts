"use client";

/**
 * Live portfolio reads for the connected wallet on the active market —
 * straight off the chain (ER when delegated, base before), no indexer
 * round-trip, so the Positions/Open Orders tabs move within a refetch
 * interval of a fill.
 */

import { useQuery } from "@tanstack/react-query";
import { useWallet } from "@solana/wallet-adapter-react";
import {
  fetchMaybeOrderBook,
  fetchMaybePosition,
  CLEAVE_PROGRAM_ADDRESS,
  type Position,
} from "@cleave/sdk-ts";
import { fetchEncodedAccount, address, type Address } from "@solana/kit";

import { createBaseRpc, createErRpc, pkToAddress } from "@/lib/solana/kit";
import { useActiveBookMarket } from "@/lib/cleave/markets";
import { findBookPda, findPositionPda } from "@/lib/cleave/program";

export type LivePosition = {
  position: Position;
  delegated: boolean;
  market: Address;
};

/** The wallet's Position on the active market, ER-first. Null = none yet. */
export function useLivePosition() {
  const wallet = useWallet();
  const active = useActiveBookMarket();
  const marketAddr = active?.address ?? null;
  const pk = wallet.publicKey;

  return useQuery({
    queryKey: ["cleave", "live-position", marketAddr, pk?.toBase58() ?? null],
    enabled: pk !== null && pk !== undefined && marketAddr !== null,
    refetchInterval: 3_000,
    queryFn: async (): Promise<LivePosition | null> => {
      if (!pk || !marketAddr) return null;
      const market = address(marketAddr);
      const [positionPda] = await findPositionPda(market, pkToAddress(pk));
      const base = createBaseRpc();
      const enc = await fetchEncodedAccount(base, positionPda);
      if (!enc.exists) return null;
      const delegated = enc.programAddress !== CLEAVE_PROGRAM_ADDRESS;
      const rpc = delegated ? createErRpc() : base;
      const maybe = await fetchMaybePosition(rpc, positionPda);
      if (!maybe.exists) return null;
      return { position: maybe.data, delegated, market };
    },
  });
}

export type OpenOrder = {
  side: "buy" | "sell";
  priceMicro: bigint;
  qtyMicro: bigint;
  orderId: bigint;
};

/** The wallet's resting orders on the active market's live (ER) book. */
export function useOpenOrders() {
  const wallet = useWallet();
  const active = useActiveBookMarket();
  const marketAddr = active?.address ?? null;
  const pk = wallet.publicKey;

  return useQuery({
    queryKey: ["cleave", "open-orders", marketAddr, pk?.toBase58() ?? null],
    enabled: pk !== null && pk !== undefined && marketAddr !== null,
    refetchInterval: 3_000,
    queryFn: async (): Promise<OpenOrder[]> => {
      if (!pk || !marketAddr) return [];
      const owner = pkToAddress(pk);
      const [bookPda] = await findBookPda(address(marketAddr));
      const book = await fetchMaybeOrderBook(createErRpc(), bookPda);
      if (!book.exists) return [];
      const mine = (side: "buy" | "sell", orders: typeof book.data.bids) =>
        orders
          .filter((o) => o.owner === owner)
          .map((o) => ({
            side,
            priceMicro: o.price,
            qtyMicro: o.qty,
            orderId: o.orderId,
          }));
      return [...mine("buy", book.data.bids), ...mine("sell", book.data.asks)];
    },
  });
}
