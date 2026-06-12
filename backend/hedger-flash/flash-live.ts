/**
 * Live execution against Flash Trade via flash-sdk. Loaded only when
 * FLASH_HEDGE_LIVE=1; every export is awaited inside try/catch by index.ts,
 * so any failure here (missing deps, no devnet pool, RPC trouble) downgrades
 * the hedger to paper mode instead of breaking anything.
 *
 * Requires: bun add flash-sdk @coral-xyz/anchor @solana/web3.js
 *
 * Env:
 *   FLASH_KEYPAIR        path to the funded Flash trading keypair (json)
 *   FLASH_RPC_URL        cluster RPC                  (devnet public RPC)
 *   FLASH_POOL           PoolConfig name              (Crypto.1)
 *   FLASH_CLUSTER        PoolConfig cluster           (devnet)
 *   FLASH_SLIPPAGE_BPS   max slippage per market fill (50)
 */

export interface FlashLive {
  pool: string;
  /** Adjust the net SOL-PERP position by sizeSol (sign = direction). */
  placeMarketOrder(sizeSol: number, spotUsd: number): Promise<{ sizeSol: number; priceUsd: number }>;
}

export async function connect(): Promise<FlashLive> {
  const [{ PerpetualsClient, PoolConfig }, anchor, web3, fs] = await Promise.all([
    import("flash-sdk"),
    import("@coral-xyz/anchor"),
    import("@solana/web3.js"),
    import("node:fs"),
  ]);

  const cluster = process.env.FLASH_CLUSTER ?? "devnet";
  // Pool names are cluster-specific in flash-sdk's PoolConfig.json: the
  // SOL+USDC pools are devnet.1 (devnet) and Crypto.1 (mainnet-beta).
  const poolName =
    process.env.FLASH_POOL ?? (cluster === "mainnet-beta" ? "Crypto.1" : "devnet.1");
  const rpcUrl = process.env.FLASH_RPC_URL ?? "https://api.devnet.solana.com";
  const keypairPath = process.env.FLASH_KEYPAIR;
  if (!keypairPath) throw new Error("FLASH_KEYPAIR not set");

  const keypair = web3.Keypair.fromSecretKey(
    Uint8Array.from(JSON.parse(fs.readFileSync(keypairPath, "utf8")))
  );
  const connection = new web3.Connection(rpcUrl, "confirmed");
  const provider = new anchor.AnchorProvider(connection, new anchor.Wallet(keypair), {
    commitment: "confirmed",
    preflightCommitment: "confirmed",
    skipPreflight: true,
  });

  const poolConfig = PoolConfig.fromIdsByName(poolName, cluster);
  const client = new PerpetualsClient(provider, poolConfig.programId);
  await client.loadAddressLookupTable(poolConfig);

  const slippageBps = Number(process.env.FLASH_SLIPPAGE_BPS ?? 50);
  const sol = poolConfig.tokens.find((t: { symbol: string }) => t.symbol === "SOL");
  const usdc = poolConfig.tokens.find((t: { symbol: string }) => t.symbol === "USDC");
  if (!sol || !usdc) throw new Error(`pool ${poolName} has no SOL/USDC token config`);

  return {
    pool: poolName,
    async placeMarketOrder(sizeSol, spotUsd) {
      const side = sizeSol > 0 ? "long" : "short";
      const limit = spotUsd * (1 + (Math.sign(sizeSol) * slippageBps) / 10_000);
      // flash-sdk sizes are token-native (SOL = 9 decimals), prices 6 decimals.
      const sizeAmount = new anchor.BN(Math.round(Math.abs(sizeSol) * 1e9));
      const priceWithSlippage = new anchor.BN(Math.round(limit * 1e6));

      const { instructions, additionalSigners } = await client.openPosition(
        "SOL",
        "USDC",
        priceWithSlippage,
        sizeAmount,
        side,
        poolConfig,
        web3.PublicKey.default // privilege: none
      );
      const { addressLookupTables } = await client.getOrLoadAddressLookupTable(poolConfig);
      const txid = await client.sendTransaction(instructions, {
        additionalSigners,
        alts: addressLookupTables,
      });
      console.log(`[live] ${side} ${Math.abs(sizeSol)} SOL-PERP on ${poolName}: ${txid}`);
      return { sizeSol, priceUsd: spotUsd };
    },
  };
}
