"use client";

import { useEffect } from "react";

import { connectGateway } from "@/lib/cleave/gateway";

/**
 * Bootstraps the single gateway WebSocket on app mount.
 * No-op when NEXT_PUBLIC_CLEAVE_GATEWAY_WS is unset.
 */
export function GatewayProvider({ children }: { children: React.ReactNode }) {
  useEffect(() => {
    connectGateway();
  }, []);
  return <>{children}</>;
}
