"use client";

/** Order-side SDK calls: position reads, trader onboarding, order placement. */

import { useQuery } from "@tanstack/react-query";
import type { WalletContextState } from "@solana/wallet-adapter-react";
import {
  fetchMaybeMarket,
  fetchMaybeOrderBook,
  fetchMaybePosition,
  getDelegatePositionInstruction,
  getDepositInstruction,
  getInitializePositionInstruction,
  getPlaceOrderInstruction,
  getPlaceMarketOrderInstruction,
  getWriteInstruction,
  Side,
  OrderType,
  CLEAVE_PROGRAM_ADDRESS,
  type Position,
} from "@cleave/sdk-ts";
import { AccountRole, address, fetchEncodedAccount, type Address } from "@solana/kit";

import {
  createBaseRpc,
  createErRpc,
  kitSignerFromWallet,
  pkToAddress,
  sendIxsToBase,
  sendIxsToEr,
} from "@/lib/solana/kit";
import {
  findMarketPdaCurrent,
  findBookPda,
  findPositionPda,
  findVaultPda,
  findMarkPda,
  findAtaPda,
  findDelegationAccounts,
  DELEGATION_PROGRAM,
  TOKEN_PROGRAM,
  UNDERLYING_SOL,
} from "@/lib/cleave/program";
import { type MarketDef } from "@/lib/cleave/markets";

/**
 * A `MarketDef` is per-expiry but chain markets are keyed by (underlying,
 * strike, expiry, kind); first strike + call is the canonical account.
 */
async function deriveMarketPda(
  market: MarketDef,
  strikeMicro: bigint,
  kind: 0 | 1
) {
  const [marketPda] = await findMarketPdaCurrent(
    UNDERLYING_SOL,
    strikeMicro,
    market.expiryUnixTs,
    kind
  );
  return marketPda;
}

function canonicalStrikeMicro(market: MarketDef): bigint {
  const strike = market.strikes[0] ?? 0;
  return BigInt(Math.round(strike * 1e6));
}

export function usePosition(wallet: WalletContextState, market: MarketDef) {
  const traderPk = wallet.publicKey;
  return useQuery({
    queryKey: [
      "cleave",
      "position",
      market.id,
      traderPk?.toBase58() ?? null,
    ],
    enabled: traderPk !== null && traderPk !== undefined,
    queryFn: async (): Promise<Position | null> => {
      if (!traderPk) return null;
      const traderAddr = pkToAddress(traderPk);
      const marketPda = await deriveMarketPda(
        market,
        canonicalStrikeMicro(market),
        0
      );
      const [positionPda] = await findPositionPda(marketPda, traderAddr);
      const rpc = createBaseRpc();
      const maybe = await fetchMaybePosition(rpc, positionPda);
      return maybe.exists ? maybe.data : null;
    },
    staleTime: 15_000,
  });
}

/** Back-compat alias: callers historically imported `useTraderAccount`. */
export const useTraderAccount = usePosition;

/**
 * The Position must exist, be DELEGATED to the ER, and hold free collateral;
 * orders fail on-chain when any is missing, so the UI gates on all three.
 */
export type TraderReadiness = {
  exists: boolean;
  delegated: boolean;
  freeMicro: bigint;
  ready: boolean;
};

export function useTraderReadiness(
  wallet: WalletContextState,
  // LIVE on-chain market address (useActiveBookMarket().address), never
  // derived from static UI market defs.
  marketAddress: string | null
) {
  const traderPk = wallet.publicKey;
  return useQuery({
    queryKey: ["cleave", "trader-readiness", marketAddress, traderPk?.toBase58() ?? null],
    enabled: traderPk !== null && traderPk !== undefined && marketAddress !== null,
    refetchInterval: 5_000,
    queryFn: async (): Promise<TraderReadiness> => {
      const none = { exists: false, delegated: false, freeMicro: 0n, ready: false };
      if (!traderPk || !marketAddress) return none;
      const traderAddr = pkToAddress(traderPk);
      const marketPda = address(marketAddress);
      const [positionPda] = await findPositionPda(marketPda, traderAddr);

      const base = createBaseRpc();
      const enc = await fetchEncodedAccount(base, positionPda);
      if (!enc.exists) return none;
      const delegated = enc.programAddress !== CLEAVE_PROGRAM_ADDRESS;

      // Live position state: on the ER once delegated, base before.
      const rpc = delegated ? createErRpc() : base;
      const maybe = await fetchMaybePosition(rpc, positionPda);
      if (!maybe.exists) return { ...none, exists: true, delegated };
      const p = maybe.data;
      const freeMicro =
        p.collateral - p.locked - p.premiumReserved > 0n
          ? p.collateral - p.locked - p.premiumReserved
          : 0n;
      return { exists: true, delegated, freeMicro, ready: delegated && freeMicro > 0n };
    },
  });
}

/**
 * Collateral deposited when a trader onboards (init Position → deposit →
 * delegate). Fixed so the Positions panel can use it as the PnL cost basis
 * (no avg-entry is tracked on-chain). Keep the banner copy in sync.
 */
export const ONBOARDING_DEPOSIT_MICRO = 1_000_000_000n; // 1000 USDC-Dev

/**
 * One base-layer tx: init Position if missing, deposit USDC, delegate to the
 * ER. Skips steps already done, so re-running heals a partial onboarding.
 */
export async function submitInitTraderAccount(
  wallet: WalletContextState,
  // The LIVE on-chain market address (useActiveBookMarket().address).
  marketAddress: string,
  depositMicro: bigint = ONBOARDING_DEPOSIT_MICRO
): Promise<string> {
  if (!wallet.publicKey || !wallet.signTransaction) {
    throw new Error("Wallet is not connected");
  }
  const traderAddr = pkToAddress(wallet.publicKey);
  const marketPda = address(marketAddress);
  const [positionPda] = await findPositionPda(marketPda, traderAddr);
  const signer = kitSignerFromWallet(wallet);
  const base = createBaseRpc();

  const marketAcc = await fetchMaybeMarket(base, marketPda);
  if (!marketAcc.exists) {
    throw new Error(
      "market not found on base; is the gateway streaming a live market?"
    );
  }
  const collateralMint = marketAcc.data.collateralMint;

  const enc = await fetchEncodedAccount(base, positionPda);
  const exists = enc.exists;
  const delegated = exists && enc.programAddress !== CLEAVE_PROGRAM_ADDRESS;
  if (delegated) throw new Error("position already delegated; nothing to onboard");

  const ixs = [];
  if (!exists) {
    ixs.push(
      getInitializePositionInstruction({
        owner: signer,
        market: marketPda,
        position: positionPda,
      })
    );
  }
  if (depositMicro > 0n) {
    const [vaultPda] = await findVaultPda(marketPda);
    const ownerToken = await findAtaPda(traderAddr, collateralMint);
    ixs.push(
      getDepositInstruction({
        owner: signer,
        market: marketPda,
        position: positionPda,
        collateralMint,
        ownerToken,
        vault: vaultPda,
        tokenProgram: TOKEN_PROGRAM,
        amount: depositMicro,
      })
    );
  }
  const d = await findDelegationAccounts(positionPda);
  ixs.push(
    getDelegatePositionInstruction({
      owner: signer,
      market: marketPda,
      bufferPosition: d.buffer,
      delegationRecordPosition: d.record,
      delegationMetadataPosition: d.metadata,
      position: positionPda,
      ownerProgram: CLEAVE_PROGRAM_ADDRESS,
      delegationProgram: DELEGATION_PROGRAM,
    })
  );

  return sendIxsToBase(base, signer, ixs);
}

export type PlaceOrderInput = {
  side: "buy" | "sell";
  optionType: "call" | "put";
  strike: number;
  orderType: "limit" | "market";
  size: number;
  limitPrice?: number;
  // Slippage tolerance in basis points, market orders only. When set, the
  // worst-price bound is recomputed from the live ER top-of-book on each
  // (re)try; `limitPrice` is the fallback when the book read is empty.
  slippageBps?: number;
  validUntilSlot?: bigint;
};

// CleaveError::SlippageExceeded — Anchor custom code 6031 (the 32nd variant in
// programs/cleave/src/errors.rs). On-chain reverts surface from kit.ts as
// `...{"Custom":6031}`. The revert is atomic (no fill persisted), so a slippage
// failure is the one market-order error that's safe to retry with a fresh bound.
const SLIPPAGE_EXCEEDED_CODE = 6031;
function isSlippageRevert(e: unknown): boolean {
  const msg = e instanceof Error ? e.message : String(e);
  return msg.includes(`"Custom":${SLIPPAGE_EXCEEDED_CODE}`);
}

export async function submitPlaceOrder(
  wallet: WalletContextState,
  // LIVE on-chain market address (useActiveBookMarket().address); the order
  // must target the book on screen, not a re-derivation from UI defs.
  marketAddress: string,
  input: PlaceOrderInput
): Promise<string> {
  if (!wallet.publicKey || !wallet.signTransaction) {
    throw new Error("Wallet is not connected");
  }
  const traderAddr = pkToAddress(wallet.publicKey);
  const signer = kitSignerFromWallet(wallet);

  const marketPda = address(marketAddress);
  const [bookPda] = await findBookPda(marketPda);
  const [positionPda] = await findPositionPda(marketPda, traderAddr);

  // Amounts are WHOLE contracts on-chain (1 contract = 1 SOL notional);
  // prices stay micro-USDC.
  const amount = BigInt(Math.max(1, Math.round(input.size)));
  const price = BigInt(Math.round((input.limitPrice ?? 0) * 1e6));
  const side = input.side === "buy" ? Side.Buy : Side.Sell;
  const clientOrderId = BigInt(Date.now());

  const erRpc = createErRpc();

  // Sells are fully collateralized: the trader needs written short capacity to
  // sell beyond any long they already hold. Write the shortfall in the SAME tx
  // (one signature) so a user can actually SELL/short, not just sell pre-written
  // capacity. A market sell nets the long first (on-chain netting) so it only
  // needs capacity for the excess; a resting limit sell needs the full amount.
  let writeIx: ReturnType<typeof getWriteInstruction> | null = null;
  if (side === Side.Sell) {
    const pos = await fetchMaybePosition(erRpc, positionPda);
    const long = pos.exists ? pos.data.longSize : 0n;
    const capacity = pos.exists
      ? pos.data.shortSize - pos.data.committedShort - pos.data.restingSell
      : 0n;
    const need =
      input.orderType === "market"
        ? amount > long
          ? amount - long
          : 0n
        : amount;
    const toWrite = need > capacity ? need - capacity : 0n;
    if (toWrite > 0n) {
      writeIx = getWriteInstruction({
        owner: signer,
        market: marketPda,
        position: positionPda,
        amount: toWrite,
      });
    }
  }

  if (input.orderType === "limit") {
    const ix = getPlaceOrderInstruction({
      trader: signer,
      orderBook: bookPda,
      position: positionPda,
      side,
      orderType: OrderType.Limit,
      amount,
      price,
      clientOrderId,
    });
    return sendIxsToEr(erRpc, signer, writeIx ? [writeIx, ix] : [ix]);
  }

  // Market order. The slippage bound and maker set are recomputed from the
  // FRESH ER book on each attempt, then we retry on SlippageExceeded — that
  // revert is atomic (no fill persisted), so resubmitting is safe. This is what
  // lets an order survive a price move between quote and land: the worst-price
  // the UI passed (computed off the laggy WS book) is only the fallback.
  const [markPda] = await findMarkPda(marketPda);
  const MAX_ATTEMPTS = 3;
  let lastErr: unknown;
  for (let attempt = 0; attempt < MAX_ATTEMPTS; attempt++) {
    // Every consumed maker's position PDA must ride along as a writable account.
    const book = await fetchMaybeOrderBook(erRpc, bookPda);
    if (!book.exists) throw new Error("order book not found on the ER");
    const ladder = side === Side.Buy ? book.data.asks : book.data.bids;

    // Bound off the live top-of-book + tolerance; fall back to the UI's price.
    const top = ladder[0]?.price;
    let worstPrice = price;
    if (top !== undefined && input.slippageBps !== undefined) {
      const bps = BigInt(Math.max(0, Math.round(input.slippageBps)));
      worstPrice =
        side === Side.Buy
          ? (top * (10_000n + bps) + 9_999n) / 10_000n // ceil: buy pays up to
          : (top * (10_000n - bps)) / 10_000n; // floor: sell accepts down to
    }

    let want = amount;
    const makers: Address[] = [];
    for (const o of ladder) {
      if (want <= 0n) break;
      if (o.owner === traderAddr) break; // self-trade is rejected on-chain
      if (!makers.includes(o.owner)) makers.push(o.owner);
      want -= o.qty > want ? want : o.qty;
    }
    if (makers.length === 0) {
      throw new Error("no liquidity on the book for a market order");
    }

    const ix = getPlaceMarketOrderInstruction({
      trader: signer,
      orderBook: bookPda,
      position: positionPda,
      market: marketPda, // optional remargin slots; pass the real accounts
      mark: markPda,
      side,
      amount,
      worstPrice,
    });
    const makerMetas = await Promise.all(
      makers.map(async (owner) => {
        const [pda] = await findPositionPda(marketPda, owner);
        return { address: pda, role: AccountRole.WRITABLE } as const;
      })
    );
    const withMakers = { ...ix, accounts: [...ix.accounts, ...makerMetas] };

    try {
      return await sendIxsToEr(
        erRpc,
        signer,
        writeIx ? [writeIx, withMakers] : [withMakers]
      );
    } catch (e) {
      lastErr = e;
      // Retry only on the slippage revert; every other failure is terminal.
      if (isSlippageRevert(e) && attempt < MAX_ATTEMPTS - 1) continue;
      throw e;
    }
  }
  throw lastErr instanceof Error ? lastErr : new Error("market order failed");
}
