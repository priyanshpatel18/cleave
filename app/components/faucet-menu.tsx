"use client";

import { useState } from "react";
import { useWallet } from "@solana/wallet-adapter-react";
import { useQueryClient } from "@tanstack/react-query";
import { toast } from "sonner";

function DropletIcon({ className }: { className?: string }) {
  return (
    <svg
      viewBox="0 0 24 24"
      fill="none"
      stroke="currentColor"
      strokeWidth="2"
      strokeLinecap="round"
      strokeLinejoin="round"
      className={className}
      aria-hidden
    >
      <path d="M12 2.7c3.5 4.2 6.5 7.6 6.5 11A6.5 6.5 0 0 1 5.5 13.7c0-3.4 3-6.8 6.5-11z" />
    </svg>
  );
}

import { Button } from "@/components/ui/button";
import {
  DropdownMenu,
  DropdownMenuContent,
  DropdownMenuItem,
  DropdownMenuLabel,
  DropdownMenuSeparator,
  DropdownMenuTrigger,
} from "@/components/ui/dropdown-menu";
import {
  useTokenBalances,
  TOKEN_BALANCES_KEY,
} from "@/app/trade/terminal/hooks/useTokenBalances";

/**
 * Navbar faucet: mints test USDC-Dev to the connected wallet
 * (once per wallet, enforced server-side).
 */
export function FaucetMenu() {
  const wallet = useWallet();
  const queryClient = useQueryClient();
  const { quoteBalance } = useTokenBalances();
  const [fauceting, setFauceting] = useState(false);
  const [claimed, setClaimed] = useState(false);

  // The mint can lag its `confirmed` status on a rate-limited RPC, so nudge the
  // shared balance cache a few times — this flips the order form's
  // Enable-trading gate without waiting for its 30s poll.
  function refreshBalances() {
    const bump = () =>
      void queryClient.invalidateQueries({ queryKey: [TOKEN_BALANCES_KEY] });
    bump();
    setTimeout(bump, 2_000);
    setTimeout(bump, 6_000);
  }

  const funded = claimed || (quoteBalance !== null && quoteBalance > 0);
  const balance =
    quoteBalance !== null ? (quoteBalance / 1e6).toFixed(2) : null;

  async function onFaucet() {
    if (!wallet.publicKey) {
      toast.error("Connect a wallet first");
      return;
    }
    setFauceting(true);
    try {
      const res = await fetch("/api/faucet", {
        method: "POST",
        headers: { "content-type": "application/json" },
        body: JSON.stringify({ wallet: wallet.publicKey.toBase58() }),
      });
      const text = await res.text();
      let data: { amount?: number; signature?: string; error?: string } = {};
      try {
        data = JSON.parse(text);
      } catch {
        throw new Error(`faucet: ${res.status} ${text.slice(0, 120)}`);
      }
      if (res.status === 429) {
        setClaimed(true);
        toast.info(data.error ?? "This wallet has already claimed the faucet");
        return;
      }
      if (!res.ok) throw new Error(data.error ?? `faucet: ${res.status}`);
      setClaimed(true);
      refreshBalances();
      toast.success(`${data.amount} test USDC minted to your wallet`, {
        description: data.signature,
      });
    } catch (err) {
      toast.error("Faucet failed", {
        description: err instanceof Error ? err.message : String(err),
      });
    } finally {
      setFauceting(false);
    }
  }

  return (
    <DropdownMenu>
      <DropdownMenuTrigger asChild>
        <Button variant="ghost" size="sm" className="gap-1.5 font-mono text-xs">
          <DropletIcon className="size-3.5" />
          <span className="hidden sm:inline">Faucet</span>
        </Button>
      </DropdownMenuTrigger>
      <DropdownMenuContent align="end" className="w-60">
        <DropdownMenuLabel className="flex items-center justify-between font-normal">
          <span className="text-xs text-muted-foreground">USDC-Dev balance</span>
          <span className="font-mono text-xs tabular-nums">
            {balance !== null ? `$${balance}` : "-"}
          </span>
        </DropdownMenuLabel>
        <DropdownMenuSeparator />
        <DropdownMenuItem
          disabled={fauceting || funded || !wallet.connected}
          onSelect={(e) => {
            e.preventDefault();
            void onFaucet();
          }}
        >
          {fauceting
            ? "Minting…"
            : funded
              ? "✓ Already claimed"
              : "Get 5,000 test USDC"}
        </DropdownMenuItem>
        <DropdownMenuSeparator />
        <div className="px-2 py-1.5 text-[11px] leading-snug text-muted-foreground">
          Devnet test collateral, one claim per wallet. Use it to enable
          trading on the order form.
        </div>
      </DropdownMenuContent>
    </DropdownMenu>
  );
}
