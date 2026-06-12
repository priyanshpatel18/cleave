"use client";

import { useState } from "react";
import { useWallet } from "@solana/wallet-adapter-react";
import { toast } from "sonner";

import { Button } from "@/components/ui/button";
import { useActiveBookMarket } from "@/lib/cleave/markets";
import { TRADING_ENABLED } from "@/lib/cleave/config";
import { submitInitTraderAccount, useTraderReadiness } from "@/lib/cleave/order";
import { useTokenBalances } from "@/app/trade/terminal/hooks/useTokenBalances";

/**
 * Compact onboarding strip above the order form: a single "Enable trading"
 * button that initializes the Position, deposits collateral, and delegates
 * it to the ER in one signature. Test-USDC minting lives in the navbar
 * faucet menu; this collapses to null once the wallet is ready to trade.
 */
export function InitTraderBanner() {
  const wallet = useWallet();
  // The real on-chain market the book panel is streaming - null until the
  // gateway registry loads (don't onboard against stale/static market defs).
  const marketAddress = useActiveBookMarket()?.address ?? null;
  const readiness = useTraderReadiness(wallet, marketAddress);
  const { quoteBalance } = useTokenBalances();
  const [submitting, setSubmitting] = useState(false);

  if (!TRADING_ENABLED) return null;
  if (!wallet.connected || !wallet.publicKey) return null;
  if (readiness.isLoading || readiness.data?.ready) return null;

  const funded = quoteBalance !== null && quoteBalance > 0;

  async function onClick() {
    if (!marketAddress) {
      toast.error("No live market yet - wait for the gateway to connect");
      return;
    }
    setSubmitting(true);
    try {
      const sig = await submitInitTraderAccount(wallet, marketAddress);
      toast.success("Trading enabled on this market", { description: sig });
      void readiness.refetch();
    } catch (err) {
      toast.error("Onboarding failed", {
        description: err instanceof Error ? err.message : String(err),
      });
    } finally {
      setSubmitting(false);
    }
  }

  return (
    <Button
      variant="outline"
      size="sm"
      className="w-full"
      onClick={() => void onClick()}
      disabled={submitting || !funded || !marketAddress}
      title={
        !funded
          ? "Get test USDC from the faucet (top right) first"
          : !marketAddress
            ? "Waiting for a live market"
            : "Deposits 1,000 USDC and delegates your position - one signature"
      }
    >
      {submitting
        ? "Setting up…"
        : !funded
          ? "Enable trading - faucet first ↗"
          : "Enable trading"}
    </Button>
  );
}
