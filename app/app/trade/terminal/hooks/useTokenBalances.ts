"use client";

import { useEffect, useState } from "react";
import { useConnection, useWallet } from "@solana/wallet-adapter-react";
import { PublicKey } from "@solana/web3.js";

const SIZE_SCALE = 1_000_000_000; // lamports (SOL, 9 decimals)

// USDC-Dev — CLEAVE's own devnet collateral mint (see scripts/dev-usdc).
// Overridable via env for other clusters/mints.
const USDC_MINT =
  process.env.NEXT_PUBLIC_QUOTE_MINT ??
  "3ALWMQwozf7Hw77AmqTvgcszPtP49BHB4PJU92fDXgtM";

export interface TokenBalances {
  baseBalance: number | null; // native SOL, in lamports
  quoteBalance: number | null; // USDC, in base units (6 decimals)
}

// Reads native SOL and the USDC token balance via the wallet-adapter base
// connection. USDC is summed across the owner's parsed token accounts for
// the configured mint, so no ATA derivation / spl-token dependency is needed.
export function useTokenBalances(): TokenBalances {
  const { connection } = useConnection();
  const { publicKey, connected } = useWallet();
  const [baseBalance, setBaseBalance] = useState<number | null>(null);
  const [quoteBalance, setQuoteBalance] = useState<number | null>(null);

  useEffect(() => {
    if (!publicKey || !connected) {
      setBaseBalance(null);
      setQuoteBalance(null);
      return;
    }

    let cancelled = false;
    let mint: PublicKey | null = null;
    try {
      mint = new PublicKey(USDC_MINT);
    } catch {
      mint = null;
    }

    const load = async () => {
      const [lamports, usdc] = await Promise.all([
        connection.getBalance(publicKey).catch(() => null),
        mint
          ? connection
              .getParsedTokenAccountsByOwner(publicKey, { mint })
              .then((res) =>
                res.value.reduce(
                  (sum, { account }) =>
                    sum +
                    Number(
                      account.data.parsed?.info?.tokenAmount?.amount ?? 0
                    ),
                  0
                )
              )
              .catch(() => null)
          : Promise.resolve(null),
      ]);
      if (cancelled) return;
      setBaseBalance(lamports ?? 0);
      setQuoteBalance(usdc);
    };

    load();
    // Two RPC calls per tick against a rate-limited RPC: poll slowly,
    // visible tab only.
    const id = setInterval(() => {
      if (document.visibilityState === "visible") load();
    }, 30_000);
    return () => {
      cancelled = true;
      clearInterval(id);
    };
  }, [publicKey, connected, connection]);

  return { baseBalance, quoteBalance };
}

export { SIZE_SCALE };
