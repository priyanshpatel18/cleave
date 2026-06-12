// CLEAVE live MagicBlock ER end-to-end: delegate -> place/match on the ER ->
// commit -> undelegate. Env-gated: CLEAVE_RUN_ER=1 mocha tests/er.ts

import { expect } from "chai";
import {
  type Address,
  type IInstruction,
  type TransactionSigner,
  AccountRole,
  address,
  generateKeyPairSigner,
} from "@solana/kit";
import { getTransferSolInstruction } from "@solana-program/system";
import {
  TOKEN_PROGRAM_ADDRESS,
  getCloseAccountInstruction,
  getCreateAssociatedTokenIdempotentInstruction,
  getTransferInstruction,
} from "@solana-program/token";
import {
  OptionKind,
  OrderType,
  Side,
  fetchOrderBook,
  fetchPosition,
  getCloseMarkInstruction,
  getCloseMarketInstruction,
  getCloseObservationsInstruction,
  getCloseOrderBookInstruction,
  getClosePositionInstruction,
  getCloseSettlementInstruction,
  getCommitBookInstruction,
  getDelegateBookInstruction,
  getDelegatePositionInstruction,
  getDepositInstruction,
  getInitializeMarkInstruction,
  getInitializeMarketInstruction,
  getInitializeOrderBookInstruction,
  getInitializePositionInstruction,
  getInitializeSettlementInstruction,
  getMatchOrderInstruction,
  getPlaceOrderInstruction,
  getUndelegateBookInstruction,
  getUndelegatePositionInstruction,
  getUpdateGreeksInstruction,
  getWriteMarginInstruction,
} from "@cleave/sdk-ts";

import {
  DELEGATION_PROGRAM,
  DEVNET_USDC,
  MAGIC_CONTEXT,
  MAGIC_PROGRAM,
  NATIVE_MINT,
  PROGRAM,
  PYTH_SOL_USD,
  accountExists,
  ataFor,
  baseRpc,
  bookPda,
  delegationAccounts,
  erRpc,
  feedIdBytes,
  lamportsOf,
  loadPayer,
  markPda,
  marketPda,
  nowSec,
  oraclePda,
  ownerOf,
  positionPda,
  positionRentLamports,
  printMetricsSummary,
  resetMetrics,
  rpcSend,
  send,
  settlementPda,
  sleep,
  tokenBalance,
  vaultPda,
  waitForOwner,
} from "./utils";

const RENT = address("SysvarRent111111111111111111111111111111111");
const SCALE = 1_000_000n;
const USDC = (n: number) => BigInt(Math.round(n * 1_000_000));
const VALIDATOR = address(
  process.env.CLEAVE_ER_VALIDATOR ?? "MAS1Dt9qreoRMQ14YQuhg8UTZMMzDdKhmkZMECCzk57"
);

const run = process.env.CLEAVE_RUN_ER === "1";

function withValidator(ix: IInstruction): IInstruction {
  return {
    ...ix,
    accounts: [
      ...(ix.accounts ?? []),
      { address: VALIDATOR, role: AccountRole.READONLY },
    ],
  };
}

(run ? describe : describe.skip)("CLEAVE ER E2E (live MagicBlock devnet)", function () {
  this.timeout(600_000);

  const base = baseRpc();
  const er = erRpc();
  let payer: TransactionSigner;
  let mint: Address;

  let market: Address, vault: Address, book: Address, settlement: Address, mark: Address;
  let observations: Address;
  let writer: TransactionSigner, buyer: TransactionSigner;
  let writerPos: Address, buyerPos: Address;
  let writerAta: Address, buyerAta: Address;

  // Sweep rent/tokens back to the funder; blocked closes (open OI, non-empty
  // vault) are logged and skipped, not fatal.
  after(async () => {
    try {
      await reclaimErToFunder();
    } catch (e) {
      console.log(`      ↳ ER reclaim aborted: ${String((e as { message?: string })?.message ?? e)}`);
    }
    printMetricsSummary("ER E2E");
  });

  async function tryClose(label: string, fn: () => Promise<unknown>): Promise<boolean> {
    try {
      await fn();
      return true;
    } catch (e) {
      const msg = String((e as { message?: string })?.message ?? e).split("\n")[0];
      console.log(`      ↳ skip ${label}: ${msg}`);
      return false;
    }
  }

  async function reclaimErToFunder(): Promise<void> {
    if (!writer || !buyer) return;
    const payerAta = await ataFor(payer.address, mint);
    let lamports = 0n;
    let usdc = 0n;

    // ---- Trader USDC + ATA + SOL drain (best-effort) ----
    for (const t of [
      { signer: writer, ata: writerAta },
      { signer: buyer, ata: buyerAta },
    ]) {
      try {
        const ixs: IInstruction[] = [];
        let bal = 0n;
        try { bal = await tokenBalance(base, t.ata); } catch { /* no ATA */ }
        if (bal > 0n) {
          ixs.push(getTransferInstruction({ source: t.ata, destination: payerAta, authority: t.signer, amount: bal }));
        }
        ixs.push(getCloseAccountInstruction({ account: t.ata, destination: payer.address, owner: t.signer }));
        const { value: solBal } = await base.getBalance(t.signer.address).send();
        if (solBal > 0n) {
          ixs.push(getTransferSolInstruction({ source: t.signer, destination: payer.address, amount: solBal }));
        }
        await send(base, payer, ixs, { label: "reclaim_trader" });
        lamports += solBal;
        usdc += bal;
      } catch (e) {
        const msg = String((e as { message?: string })?.message ?? e).split("\n")[0];
        console.log(`      ↳ trader reclaim partial: ${msg}`);
        try {
          const { value: bal } = await base.getBalance(t.signer.address).send();
          if (bal > 0n) {
            await send(base, payer, [
              getTransferSolInstruction({ source: t.signer, destination: payer.address, amount: bal }),
            ], { label: "reclaim_sol" });
            lamports += bal;
          }
        } catch { /* give up */ }
      }
    }

    // ---- Position closes (only flat positions; ER test usually leaves OI) ----
    for (const [signer, pos] of [[writer, writerPos], [buyer, buyerPos]] as const) {
      if (!(await accountExists(base, pos))) continue;
      const rent = await lamportsOf(base, pos);
      if (await tryClose("close_position", () =>
        send(base, payer, [
          getClosePositionInstruction({ owner: signer, market, destination: payer.address, position: pos }),
        ], { label: "close_position" })
      )) lamports += rent;
    }

    // ---- Per-market PDA closes ----
    for (const [label, pda, ix] of [
      ["close_mark", mark, () =>
        getCloseMarkInstruction({ admin: payer, market, mark })],
      ["close_observations", observations, () =>
        getCloseObservationsInstruction({ admin: payer, market, observations })],
      ["close_settlement", settlement, () =>
        getCloseSettlementInstruction({ admin: payer, market, settlement })],
      ["close_order_book", book, () =>
        getCloseOrderBookInstruction({ admin: payer, market, orderBook: book })],
    ] as const) {
      if (!(await accountExists(base, pda))) continue;
      const rent = await lamportsOf(base, pda);
      if (await tryClose(label, () => send(base, payer, [ix()], { label }))) {
        lamports += rent;
      }
    }

    // close_market shuts the vault + Market PDA. Requires zero balance / OI;
    // skipped automatically by tryClose otherwise.
    if (await accountExists(base, market)) {
      const rent = (await lamportsOf(base, market)) + (await lamportsOf(base, vault));
      if (await tryClose("close_market", () =>
        send(base, payer, [getCloseMarketInstruction({ admin: payer, market, vault })],
          { label: "close_market" })
      )) lamports += rent;
    }

    console.log(
      `      ↳ ER reclaim → ${(Number(lamports) / 1e9).toFixed(6)} SOL + ` +
        `${(Number(usdc) / 1e6).toFixed(2)} USDC to funder`
    );
  }

  // One tx: fund trader SOL + USDC ATA + USDC + init Position + deposit.
  async function setupTrader(dep: bigint): Promise<[TransactionSigner, Address, Address]> {
    const t = await generateKeyPairSigner();
    const pos = await positionPda(market, t.address);
    const ata = await ataFor(t.address, mint);
    // ER traders also pay delegation fees + record/buffer/metadata rents, so
    // they need more headroom than a base-layer trader.
    const solLamports = (await positionRentLamports(base)) + 20_000_000n; // rent + ~0.02 SOL
    await send(
      base,
      payer,
      [
        getTransferSolInstruction({ source: payer, destination: t.address, amount: solLamports }),
        getCreateAssociatedTokenIdempotentInstruction({ payer, owner: t.address, mint, ata, tokenProgram: TOKEN_PROGRAM_ADDRESS }),
        getTransferInstruction({ source: await ataFor(payer.address, mint), destination: ata, authority: payer, amount: dep }),
        getInitializePositionInstruction({ owner: t, market, position: pos }),
        getDepositInstruction({ owner: t, market, position: pos, collateralMint: mint, ownerToken: ata, vault, amount: dep }),
      ],
      { label: "setup_trader" }
    );
    return [t, pos, ata];
  }

  before(async () => {
    resetMetrics();
    payer = await loadPayer();
    mint = DEVNET_USDC;
    const expiry = BigInt(nowSec() + 6 * 3600);
    market = await marketPda(NATIVE_MINT, USDC(0.05), expiry, OptionKind.Call);
    vault = await vaultPda(market);
    book = await bookPda(market);
    settlement = await settlementPda(market);
    mark = await markPda(market);
    observations = await oraclePda(market);

    // market + book + settlement + mark in one tx; seed the mark so the ER
    // remargin path has live greeks to price against.
    await send(base, payer, [
      getInitializeMarketInstruction({
        admin: payer, collateralMint: mint, market, vault, oracle: PYTH_SOL_USD, rent: RENT,
        underlying: NATIVE_MINT, strike: USDC(0.05), expiryTs: expiry, kind: OptionKind.Call,
        oracleFeedId: feedIdBytes(), contractSize: SCALE, twapWindow: 3600n,
        oracleMaxConfidenceBps: 1000, feeBps: 0,
      }),
      getInitializeOrderBookInstruction({ admin: payer, market, orderBook: book }),
      getInitializeSettlementInstruction({ admin: payer, market, settlement }),
      getInitializeMarkInstruction({ admin: payer, market, mark }),
      getUpdateGreeksInstruction({ cranker: payer, market, mark, spot: USDC(0.05), ivBps: 2000 }),
    ], { label: "create_market" });

    [writer, writerPos, writerAta] = await setupTrader(USDC(0.3));
    [buyer, buyerPos, buyerAta] = await setupTrader(USDC(0.1));

    // Leveraged (SPAN-lite) short so the ER fill's remargin actually recomputes
    // the writer's maintenance margin instead of no-opping on full collateral.
    await send(base, writer, [
      getWriteMarginInstruction({ owner: writer, market, mark, position: writerPos, amount: 3n }),
    ], { label: "write_margin" });
  });

  it("delegates book + positions to the ER", async () => {
    const db = await delegationAccounts(book);
    await send(base, payer, [
      withValidator(
        getDelegateBookInstruction({
          admin: payer, market, orderBook: book,
          bufferOrderBook: db.buffer, delegationRecordOrderBook: db.record,
          delegationMetadataOrderBook: db.metadata,
          ownerProgram: PROGRAM, delegationProgram: DELEGATION_PROGRAM,
        })
      ),
    ], { label: "delegate_book" });
    for (const [t, pos] of [[writer, writerPos], [buyer, buyerPos]] as const) {
      const d = await delegationAccounts(pos);
      await send(base, t, [
        withValidator(
          getDelegatePositionInstruction({
            owner: t, market, position: pos,
            bufferPosition: d.buffer, delegationRecordPosition: d.record,
            delegationMetadataPosition: d.metadata,
            ownerProgram: PROGRAM, delegationProgram: DELEGATION_PROGRAM,
          })
        ),
      ], { label: "delegate_position" });
    }
    await waitForOwner(base, book, DELEGATION_PROGRAM as unknown as string);
    await waitForOwner(base, writerPos, DELEGATION_PROGRAM as unknown as string);
    await waitForOwner(base, buyerPos, DELEGATION_PROGRAM as unknown as string);
    expect(await ownerOf(base, book)).to.eq(DELEGATION_PROGRAM);
  });

  it("places + matches on the ER (~10-50ms hot path)", async () => {
    await sleep(3000);
    const price = USDC(0.01);
    await send(er, writer, [
      getPlaceOrderInstruction({
        trader: writer, orderBook: book, position: writerPos,
        side: Side.Sell, orderType: OrderType.Limit, amount: 2n, price, clientOrderId: 1n,
      }),
    ], { skipPreflight: true, label: "ER place_sell" });
    await send(er, buyer, [
      getPlaceOrderInstruction({
        trader: buyer, orderBook: book, position: buyerPos,
        side: Side.Buy, orderType: OrderType.Limit, amount: 2n, price, clientOrderId: 1n,
      }),
    ], { skipPreflight: true, label: "ER place_buy" });
    // Pass (market, mark) so the match remargins the writer's leveraged short
    // on the ER; both are undelegated, so the ER clones them read-only.
    await send(er, payer, [
      getMatchOrderInstruction({
        cranker: payer, orderBook: book, bidPosition: buyerPos, askPosition: writerPos,
        market, mark,
      }),
    ], { skipPreflight: true, label: "ER match_order" });

    const erBook = await rpcSend(() => fetchOrderBook(er, book));
    expect(erBook.data.openInterestLong).to.eq(2n);
    const erBuyer = await rpcSend(() => fetchPosition(er, buyerPos));
    expect(erBuyer.data.longSize).to.eq(2n);

    // Remargin ran on the ER fill: lock is positive and below full collateral
    // (strike * size = 0.05 * 3 = 0.15).
    const erWriter = await rpcSend(() => fetchPosition(er, writerPos));
    expect(erWriter.data.isMargin).to.eq(true);
    expect(erWriter.data.committedShort).to.eq(2n);
    expect(erWriter.data.locked > 0n && erWriter.data.locked < USDC(0.15)).to.eq(true);
  });

  it("commits + undelegates, landing state on the base layer", async () => {
    await send(er, payer, [
      getCommitBookInstruction({ payer, orderBook: book, magicProgram: MAGIC_PROGRAM, magicContext: MAGIC_CONTEXT }),
    ], { skipPreflight: true, label: "ER commit_book" });

    await send(er, payer, [
      getUndelegateBookInstruction({ payer, orderBook: book, magicProgram: MAGIC_PROGRAM, magicContext: MAGIC_CONTEXT }),
    ], { skipPreflight: true, label: "ER undelegate_book" });
    for (const pos of [writerPos, buyerPos]) {
      await send(er, payer, [
        getUndelegatePositionInstruction({ payer, position: pos, magicProgram: MAGIC_PROGRAM, magicContext: MAGIC_CONTEXT }),
      ], { skipPreflight: true, label: "ER undelegate_position" });
    }

    await waitForOwner(base, book, PROGRAM as unknown as string);
    await waitForOwner(base, buyerPos, PROGRAM as unknown as string);

    const baseBook = await rpcSend(() => fetchOrderBook(base, book));
    expect(baseBook.data.openInterestLong).to.eq(2n);
    expect(baseBook.data.openInterestShort).to.eq(2n);
    const baseBuyer = await rpcSend(() => fetchPosition(base, buyerPos));
    expect(baseBuyer.data.longSize).to.eq(2n);
  });
});
