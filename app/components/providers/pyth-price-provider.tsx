"use client";

import {
  createContext,
  useContext,
  useEffect,
  useState,
} from "react";
import { Connection, PublicKey } from "@solana/web3.js";

import { clusterEndpoints } from "@/lib/solana/cluster";
import { decodePythLazerPrice } from "@/lib/solana/pyth";
import { gatewayWsUrl, subscribeSpot } from "@/lib/cleave/gateway";

/**
 * Live SOL/USD spot from the Pyth Lazer push feed; one shared subscription
 * via context. Read-only, nothing here signs or sends.
 */
export type PythPriceState = {
  price: number | null;
  status: "connecting" | "live" | "error";
  updatedAt: number | null;
};

const INITIAL: PythPriceState = {
  price: null,
  status: "connecting",
  updatedAt: null,
};

const PythPriceContext = createContext<PythPriceState | null>(null);

export function PythPriceProvider({
  children,
}: {
  children: React.ReactNode;
}) {
  const [state, setState] = useState<PythPriceState>(INITIAL);

  useEffect(() => {
    // With a gateway configured, spot rides its ticker stream; the browser
    // must not open its own connection to the rate-limited MagicBlock RPC.
    if (gatewayWsUrl()) {
      return subscribeSpot((spotMicro) => {
        const price = Number(spotMicro) / 1e6;
        if (price > 0) {
          setState({ price, status: "live", updatedAt: Date.now() });
        }
      });
    }

    let cancelled = false;
    const account = new PublicKey(clusterEndpoints.pythSolUsdAccount);
    const connection = new Connection(clusterEndpoints.pythRpcUrl, {
      commitment: "confirmed",
      wsEndpoint: clusterEndpoints.pythWsUrl,
    });

    const apply = (data: Uint8Array) => {
      const price = decodePythLazerPrice(data);
      if (cancelled || price === null) return;
      setState({ price, status: "live", updatedAt: Date.now() });
    };

    // Seed with the current value so the UI isn't blank until the next
    // push lands, then stream subsequent updates.
    connection
      .getAccountInfo(account, "confirmed")
      .then((info) => {
        if (info) apply(info.data);
      })
      .catch(() => {
        if (!cancelled) setState((s) => ({ ...s, status: "error" }));
      });

    const subId = connection.onAccountChange(
      account,
      (info) => apply(info.data),
      { commitment: "confirmed" }
    );

    return () => {
      cancelled = true;
      void connection.removeAccountChangeListener(subId).catch(() => {});
    };
  }, []);

  return (
    <PythPriceContext.Provider value={state}>
      {children}
    </PythPriceContext.Provider>
  );
}

export function usePythPrice(): PythPriceState {
  const ctx = useContext(PythPriceContext);
  if (!ctx) {
    throw new Error("usePythPrice must be used inside <PythPriceProvider>");
  }
  return ctx;
}
