"use client";

import { createContext, useContext, useMemo } from "react";
import { Connection } from "@solana/web3.js";

import { clusterEndpoints } from "@/lib/solana/cluster";

/**
 * Ephemeral Rollup connection (the HOT path), kept separate from the wallet
 * adapter's base-layer `useConnection()` so cancels never hit mainnet.
 */
type ErConnectionCtx = {
  connection: Connection;
  endpoint: string;
  wsEndpoint: string;
};

const ErConnectionContext = createContext<ErConnectionCtx | null>(null);

export function ErConnectionProvider({
  children,
}: {
  children: React.ReactNode;
}) {
  const value = useMemo<ErConnectionCtx>(() => {
    const endpoint = clusterEndpoints.erRpcUrl;
    const wsEndpoint = clusterEndpoints.erWsUrl;
    const connection = new Connection(endpoint, {
      commitment: "confirmed",
      wsEndpoint,
    });
    return { connection, endpoint, wsEndpoint };
  }, []);

  return (
    <ErConnectionContext.Provider value={value}>
      {children}
    </ErConnectionContext.Provider>
  );
}

export function useErConnection(): ErConnectionCtx {
  const ctx = useContext(ErConnectionContext);
  if (!ctx) {
    throw new Error(
      "useErConnection must be used inside <ErConnectionProvider>"
    );
  }
  return ctx;
}
