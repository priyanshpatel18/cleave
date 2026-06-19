"use client";

import { useQuery } from "@tanstack/react-query";
import { useConnection, useWallet } from "@solana/wallet-adapter-react";
import { PublicKey } from "@solana/web3.js";

const SIZE_SCALE = 1_000_000_000; // lamports (SOL, 9 decimals)

// USDC-Dev - CLEAVE's own devnet collateral mint (see scripts/dev-usdc).
// Overridable via env for other clusters/mints.
const USDC_MINT =
  process.env.NEXT_PUBLIC_QUOTE_MINT ??
  "3ALWMQwozf7Hw77AmqTvgcszPtP49BHB4PJU92fDXgtM";

// Shared react-query key so every consumer (order form, faucet menu) reads ONE
// cache entry. Lets the faucet invalidate it after a claim and have the
// Enable-trading gate refresh immediately instead of waiting for the 30s poll.
export const TOKEN_BALANCES_KEY = "cleave-token-balances";

export interface TokenBalances {
  baseBalance: number | null; // native SOL, in lamports
  quoteBalance: number | null; // USDC, in base units (6 decimals)
  refetch: () => void;
}

// Reads native SOL and the USDC token balance via the wallet-adapter base
// connection. USDC is summed across the owner's parsed token accounts for
// the configured mint, so no ATA derivation / spl-token dependency is needed.
export function useTokenBalances(): TokenBalances {
  const { connection } = useConnection();
  const { publicKey, connected } = useWallet();
  const owner = publicKey?.toBase58() ?? null;

  const q = useQuery({
    queryKey: [TOKEN_BALANCES_KEY, owner],
    enabled: connected && owner !== null,
    // Two RPC calls per tick against a rate-limited RPC: poll slowly, and not
    // while the tab is hidden (react-query pauses background intervals).
    refetchInterval: 30_000,
    refetchIntervalInBackground: false,
    queryFn: async (): Promise<{
      baseBalance: number;
      quoteBalance: number | null;
    }> => {
      if (!publicKey) return { baseBalance: 0, quoteBalance: null };
      let mint: PublicKey | null = null;
      try {
        mint = new PublicKey(USDC_MINT);
      } catch {
        mint = null;
      }
      const [lamports, usdc] = await Promise.all([
        connection.getBalance(publicKey).catch(() => null),
        mint
          ? connection
              .getParsedTokenAccountsByOwner(publicKey, { mint })
              .then((res) =>
                res.value.reduce(
                  (sum, { account }) =>
                    sum +
                    Number(account.data.parsed?.info?.tokenAmount?.amount ?? 0),
                  0
                )
              )
              .catch(() => null)
          : Promise.resolve(null),
      ]);
      return { baseBalance: lamports ?? 0, quoteBalance: usdc };
    },
  });

  return {
    baseBalance: q.data?.baseBalance ?? null,
    quoteBalance: q.data?.quoteBalance ?? null,
    refetch: () => void q.refetch(),
  };
}

export { SIZE_SCALE };
