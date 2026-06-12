/**
 * Dual-RPC topology: base layer (durable state) + MagicBlock ER (hot path).
 * Env-var driven; single source of truth for cluster endpoints.
 */

export type ClusterEndpoints = {
  baseRpcUrl: string;
  baseWsUrl: string | undefined;
  erRpcUrl: string;
  erWsUrl: string;
  cleaveProgramId: string | undefined;
  /**
   * Pyth Lazer SOL/USD push feed endpoint; independent of `erRpcUrl`,
   * which may point at another region.
   */
  pythRpcUrl: string;
  pythWsUrl: string;
  pythSolUsdAccount: string;
};

const DEFAULT_BASE_RPC = "https://api.devnet.solana.com";
const DEFAULT_ER_RPC = "https://devnet-as.magicblock.app";
const DEFAULT_ER_WS = "wss://devnet-as.magicblock.app";
const DEFAULT_PYTH_RPC = "https://devnet.magicblock.app";
const DEFAULT_PYTH_WS = "wss://devnet.magicblock.app";
const DEFAULT_PYTH_SOL_USD = "ENYwebBThHzmzwPLAQvCucUTsjyfBSZdD9ViXksS4jPu";

export const clusterEndpoints: ClusterEndpoints = {
  baseRpcUrl: process.env.NEXT_PUBLIC_BASE_RPC_URL ?? DEFAULT_BASE_RPC,
  baseWsUrl: process.env.NEXT_PUBLIC_BASE_WS_URL,
  erRpcUrl: process.env.NEXT_PUBLIC_ER_RPC_URL ?? DEFAULT_ER_RPC,
  erWsUrl: process.env.NEXT_PUBLIC_ER_WS_URL ?? DEFAULT_ER_WS,
  cleaveProgramId: process.env.NEXT_PUBLIC_CLEAVE_PROGRAM_ID,
  pythRpcUrl: process.env.NEXT_PUBLIC_PYTH_RPC_URL ?? DEFAULT_PYTH_RPC,
  pythWsUrl: process.env.NEXT_PUBLIC_PYTH_WS_URL ?? DEFAULT_PYTH_WS,
  pythSolUsdAccount:
    process.env.NEXT_PUBLIC_PYTH_SOL_USD_ACCOUNT ?? DEFAULT_PYTH_SOL_USD,
};
