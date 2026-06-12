"use client";

import { useMemo } from "react";
import { ConnectionProvider, WalletProvider } from "@solana/wallet-adapter-react";
import { WalletModalProvider } from "@solana/wallet-adapter-react-ui";
import {
  PhantomWalletAdapter,
  SolflareWalletAdapter,
  CoinbaseWalletAdapter,
  TrustWalletAdapter,
  Coin98WalletAdapter,
  MathWalletAdapter,
  CloverWalletAdapter,
  LedgerWalletAdapter,
  NightlyWalletAdapter,
  SafePalWalletAdapter,
  TokenPocketWalletAdapter,
  SalmonWalletAdapter,
  SolongWalletAdapter,
  HuobiWalletAdapter,
} from "@solana/wallet-adapter-wallets";
import type { Adapter } from "@solana/wallet-adapter-base";

import { clusterEndpoints } from "@/lib/solana/cluster";

// The wallet-adapter UI stylesheet is imported in the root layout before
// globals.css so the CLEAVE theme overrides win the cascade.

/**
 * Wallet adapter against the BASE layer connection (ER is a separate context).
 * Legacy adapters are enumerated so Phantom/Solflare expose mobile deep links.
 */
export function SolanaProvider({ children }: { children: React.ReactNode }) {
  const wallets = useMemo<Adapter[]>(
    () => [
      new PhantomWalletAdapter(),
      new SolflareWalletAdapter(),
      new CoinbaseWalletAdapter(),
      new TrustWalletAdapter(),
      new Coin98WalletAdapter(),
      new MathWalletAdapter(),
      new CloverWalletAdapter(),
      new LedgerWalletAdapter(),
      new NightlyWalletAdapter(),
      new SafePalWalletAdapter(),
      new TokenPocketWalletAdapter(),
      new SalmonWalletAdapter(),
      new SolongWalletAdapter(),
      new HuobiWalletAdapter(),
    ],
    []
  );

  const wsEndpoint = clusterEndpoints.baseWsUrl;

  return (
    <ConnectionProvider
      endpoint={clusterEndpoints.baseRpcUrl}
      config={wsEndpoint ? { wsEndpoint, commitment: "confirmed" } : { commitment: "confirmed" }}
    >
      <WalletProvider wallets={wallets} autoConnect>
        <WalletModalProvider>{children}</WalletModalProvider>
      </WalletProvider>
    </ConnectionProvider>
  );
}
