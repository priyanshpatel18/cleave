"use client";

/** Order-side SDK calls: position reads, trader onboarding, order placement. */

import { useQuery } from "@tanstack/react-query";
import type { WalletContextState } from "@solana/wallet-adapter-react";
import {
  fetchMaybeMarket,
  fetchMaybeOrderBook,
  fetchMaybePosition,
  getAllocateInstruction,
  getDelegatePositionInstruction,
  getDepositInstruction,
  getInitializeLedgerInstruction,
  getInitializePlatformInstruction,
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
  findLedgerPda,
  findPlatformPda,
  findPlatformVaultPda,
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
 * Default collateral funded when a trader onboards. A *suggestion* the UI
 * prefills into an editable deposit field — the program accepts any amount.
 * Also reused by the Positions panel as a PnL cost-basis fallback.
 */
export const ONBOARDING_DEPOSIT_MICRO = 1_000_000_000n; // 1000 USDC-Dev

/**
 * One base-layer tx that onboards a trader under the cross-market collateral
 * model:
 *   - ensure the platform custody vault exists for the mint (venue infra),
 *   - ensure the user's cross-market `UserLedger` exists,
 *   - ensure the per-market `Position` exists,
 *   - `deposit(amount)` USDC into the platform vault (credits `ledger.free`),
 *   - `allocate(amount)` from the ledger into this market's position,
 *   - delegate the position to the ER.
 * Each step is skipped when already done, so re-running heals a partial
 * onboarding. `depositMicro` is user-chosen; pass 0 to only allocate existing
 * ledger balance (allocates `ONBOARDING_DEPOSIT_MICRO` of the pool by default).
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

  const [platformPda] = await findPlatformPda(collateralMint);
  const [platformVaultPda] = await findPlatformVaultPda(collateralMint);
  const [ledgerPda] = await findLedgerPda(collateralMint, traderAddr);

  const enc = await fetchEncodedAccount(base, positionPda);
  const exists = enc.exists;
  const delegated = exists && enc.programAddress !== CLEAVE_PROGRAM_ADDRESS;
  if (delegated) throw new Error("position already delegated; nothing to onboard");

  const [platformEnc, ledgerEnc] = await Promise.all([
    fetchEncodedAccount(base, platformPda),
    fetchEncodedAccount(base, ledgerPda),
  ]);

  const ixs = [];
  // Platform custody vault for this mint (venue-wide; created once, self-heals).
  if (!platformEnc.exists) {
    ixs.push(
      getInitializePlatformInstruction({
        payer: signer,
        collateralMint,
        platform: platformPda,
        platformVault: platformVaultPda,
        tokenProgram: TOKEN_PROGRAM,
      })
    );
  }
  // The user's cross-market collateral ledger.
  if (!ledgerEnc.exists) {
    ixs.push(
      getInitializeLedgerInstruction({
        owner: signer,
        collateralMint,
        ledger: ledgerPda,
      })
    );
  }
  // Per-market position (working-margin mirror, delegated to the ER).
  if (!exists) {
    ixs.push(
      getInitializePositionInstruction({
        owner: signer,
        market: marketPda,
        position: positionPda,
      })
    );
  }
  // Deposit USDC into the platform vault → credits ledger.free.
  if (depositMicro > 0n) {
    const ownerToken = await findAtaPda(traderAddr, collateralMint);
    ixs.push(
      getDepositInstruction({
        owner: signer,
        collateralMint,
        platform: platformPda,
        ledger: ledgerPda,
        ownerToken,
        platformVault: platformVaultPda,
        tokenProgram: TOKEN_PROGRAM,
        amount: depositMicro,
      })
    );
  }
  // Allocate the freshly funded collateral into this market's position so it
  // can back orders once delegated.
  const allocMicro = depositMicro > 0n ? depositMicro : ONBOARDING_DEPOSIT_MICRO;
  ixs.push(
    getAllocateInstruction({
      owner: signer,
      market: marketPda,
      position: positionPda,
      ledger: ledgerPda,
      amount: allocMicro,
    })
  );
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
  validUntilSlot?: bigint;
};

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

  // Market order: every consumed maker's position PDA must ride along as a
  // writable remaining account.
  const book = await fetchMaybeOrderBook(erRpc, bookPda);
  if (!book.exists) throw new Error("order book not found on the ER");
  const ladder = side === Side.Buy ? book.data.asks : book.data.bids;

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

  const [markPda] = await findMarkPda(marketPda);
  const ix = getPlaceMarketOrderInstruction({
    trader: signer,
    orderBook: bookPda,
    position: positionPda,
    market: marketPda, // optional remargin slots; pass the real accounts
    mark: markPda,
    side,
    amount,
    worstPrice: price,
  });

  const makerMetas = await Promise.all(
    makers.map(async (owner) => {
      const [pda] = await findPositionPda(marketPda, owner);
      return { address: pda, role: AccountRole.WRITABLE } as const;
    })
  );
  const withMakers = {
    ...ix,
    accounts: [...ix.accounts, ...makerMetas],
  };
  return sendIxsToEr(erRpc, signer, writeIx ? [writeIx, withMakers] : [withMakers]);
}
