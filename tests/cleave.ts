// CLEAVE live protocol test suite (Solana devnet, real Pyth) via @cleave/sdk-ts.
// Book + matching run on the base layer here; the ER hot path is in tests/er.ts.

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
  getCreateAssociatedTokenIdempotentInstruction,
  getCloseAccountInstruction,
  getTransferInstruction,
} from "@solana-program/token";
import {
  OptionKind,
  OrderType,
  Side,
  fetchMarket,
  fetchMarkState,
  fetchOrderBook,
  fetchPortfolio,
  fetchPosition,
  fetchScheduler,
  fetchSettlement,
  getCrankTickInstruction,
  getInitializePortfolioInstruction,
  getInitializeSchedulerInstruction,
  getSetCommitPolicyInstruction,
  getSetScheduleInstruction,
  getUpdatePortfolioMarginInstruction,
  getFundInsuranceInstruction,
  getInitializeInsuranceInstruction,
  getInitializeMarkInstruction,
  getLiquidateInstruction,
  getUpdateGreeksInstruction,
  getWriteMarginInstruction,
  getCancelOrderInstruction,
  getClaimFeesInstruction,
  getCloseInsuranceInstruction,
  getCloseMarkInstruction,
  getCloseMarketInstruction,
  getCloseObservationsInstruction,
  getCloseOrderBookInstruction,
  getClosePortfolioInstruction,
  getClosePositionInstruction,
  getCloseSchedulerInstruction,
  getCloseSettlementInstruction,
  getCloseWriteInstruction,
  getDepositInstruction,
  getExerciseLongInstruction,
  getInitializeMarketInstruction,
  getInitializeOracleInstruction,
  getInitializeOrderBookInstruction,
  getInitializePositionInstruction,
  getInitializeSettlementInstruction,
  getMatchOrderInstruction,
  getPlaceMarketOrderInstruction,
  getPlaceOrderInstruction,
  getRecordOracleSampleInstruction,
  getReleaseCollateralInstruction,
  getSetPausedInstruction,
  getSettleExpiryInstruction,
  getUpdateMarketInstruction,
  getWithdrawInstruction,
  getWriteInstruction,
} from "@cleave/sdk-ts";

import {
  DEVNET_USDC,
  NATIVE_MINT,
  PYTH_SOL_USD,
  accountExists,
  ataFor,
  baseRpc,
  bookPda,
  errCode,
  feedIdBytes,
  fundSigner,
  insurancePda,
  lamportsOf,
  loadPayer,
  markPda,
  marketPda,
  nowSec,
  oraclePda,
  PORTFOLIO_ACCOUNT_SPACE,
  portfolioPda,
  positionPda,
  positionRentLamports,
  schedulerPda,
  printMetricsSummary,
  readPyth,
  resetMetrics,
  rpcSend,
  send,
  settlementPda,
  simulateErr,
  sleep,
  tokenBalance,
  vaultPda,
} from "./utils";

const RENT = address("SysvarRent111111111111111111111111111111111");
const SCALE = 1_000_000n; // contract_size unit
const USDC = (n: number) => BigInt(Math.round(n * 1_000_000)); // $ -> micro

// Route SDK account fetches through the throttle/retry gate.
const g = <T>(fn: () => Promise<T>): Promise<T> => rpcSend(fn);

type Rpc = ReturnType<typeof baseRpc>;

// Traders pay their own position rent and must stay rent-exempt afterwards, so
// fund with position rent + empty-account rent-exempt minimum + a fee buffer.
const TRADER_FEE_BUFFER = 500_000n; // ~0.0005 SOL headroom on top of rent exemption

let rpc: Rpc;
let payer: TransactionSigner; // admin + fee payer + USDC source
let mint: Address;

type Market = {
  market: Address;
  vault: Address;
  book: Address;
  settlement: Address;
  observations: Address;
  strike: bigint;
  expiry: bigint;
  kind: number;
};

// One transaction: create the market, its order book, and its settlement PDA.
// init_book/settlement reference the market created earlier in the same tx.
async function makeMarket(opts: {
  strike: bigint;
  expiry: bigint;
  kind?: number;
  feeBps?: number;
  twapWindow?: bigint;
  maxConfBps?: number;
  contractSize?: bigint;
}): Promise<Market> {
  const kind = opts.kind ?? OptionKind.Call;
  const underlying = NATIVE_MINT;
  const market = await marketPda(underlying, opts.strike, opts.expiry, kind);
  const vault = await vaultPda(market);
  const book = await bookPda(market);
  const settlement = await settlementPda(market);
  const observations = await oraclePda(market);

  await send(
    rpc,
    payer,
    [
      getInitializeMarketInstruction({
        admin: payer,
        collateralMint: mint,
        market,
        vault,
        oracle: PYTH_SOL_USD,
        rent: RENT,
        underlying,
        strike: opts.strike,
        expiryTs: opts.expiry,
        kind,
        oracleFeedId: feedIdBytes(),
        contractSize: opts.contractSize ?? SCALE,
        twapWindow: opts.twapWindow ?? 3600n,
        oracleMaxConfidenceBps: opts.maxConfBps ?? 1000,
        feeBps: opts.feeBps ?? 0,
      }),
      getInitializeOrderBookInstruction({ admin: payer, market, orderBook: book }),
      getInitializeSettlementInstruction({ admin: payer, market, settlement }),
      getInitializeOracleInstruction({ admin: payer, market, observations }),
    ],
    { label: "create_market" }
  );
  const m: Market = { market, vault, book, settlement, observations, strike: opts.strike, expiry: opts.expiry, kind };
  spawnedMarkets.push(m);
  return m;
}

// Every market the suite creates; rent-reclaimed in the after hook.
const spawnedMarkets: Market[] = [];
// Every portfolio PDA initialized by a test; rent-reclaimed in the after hook.
const spawnedPortfolios: Array<{ owner: TransactionSigner; portfolio: Address }> = [];

// One transaction: fund a fresh trader with SOL, create+fund their USDC ATA,
// init their Position, and deposit. payer is fee payer; the trader co-signs.
async function makeTrader(
  m: Market,
  depositUsdc: bigint,
  fundUsdcBalance?: bigint
): Promise<{ signer: TransactionSigner; position: Address; ata: Address }> {
  const signer = await generateKeyPairSigner();
  const position = await positionPda(m.market, signer.address);
  const ata = await ataFor(signer.address, mint);
  const fundAmt = fundUsdcBalance ?? depositUsdc;
  // Position rent is consumed by init_position; the rest stays in the trader
  // account, which must remain rent-exempt (>= the empty-account minimum).
  const emptyAccountRent = await rpc.getMinimumBalanceForRentExemption(0n).send();
  const solLamports = (await positionRentLamports(rpc)) + emptyAccountRent + TRADER_FEE_BUFFER;

  const ixs: IInstruction[] = [
    getTransferSolInstruction({ source: payer, destination: signer.address, amount: solLamports }),
    getCreateAssociatedTokenIdempotentInstruction({
      payer,
      owner: signer.address,
      mint,
      ata,
      tokenProgram: TOKEN_PROGRAM_ADDRESS,
    }),
  ];
  if (fundAmt > 0n) {
    ixs.push(
      getTransferInstruction({
        source: await ataFor(payer.address, mint),
        destination: ata,
        authority: payer,
        amount: fundAmt,
      })
    );
  }
  ixs.push(getInitializePositionInstruction({ owner: signer, market: m.market, position }));
  if (depositUsdc > 0n) {
    ixs.push(
      getDepositInstruction({
        owner: signer,
        market: m.market,
        position,
        collateralMint: mint,
        ownerToken: ata,
        vault: m.vault,
        amount: depositUsdc,
      })
    );
  }
  await send(rpc, payer, ixs, { label: "setup_trader" });
  const trader = { signer, position, ata, market: m };
  spawnedTraders.push(trader);
  return trader;
}

// Every throwaway trader created during the run, swept back to the funder in
// the after hook so SOL/USDC isn't stranded in disposable keys.
const spawnedTraders: Array<{
  signer: TransactionSigner;
  position: Address;
  ata: Address;
  market: Market;
}> = [];

// Best-effort close: one failed invariant (e.g. open shorts) is logged and
// skipped so it doesn't abort the rest of the reclaim sweep.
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

// Sum the lamports parked in a PDA right now (0 if it's gone). Used to credit
// recovered rent to the running total before the close ix lands.
async function pendingRent(rpc: Rpc, pdas: Address[]): Promise<bigint> {
  let total = 0n;
  for (const a of pdas) total += await lamportsOf(rpc, a);
  return total;
}

// Return all rent + tokens to the main funder: trader sweeps, then Position /
// Portfolio closes, then per-market PDA closes. Best-effort, never fails the suite.
async function reclaimToFunder(): Promise<void> {
  const payerAta = await ataFor(payer.address, mint);
  let okCount = 0;
  let lamports = 0n;
  let usdc = 0n;

  // ---- Pass 1: traders ----
  for (const t of spawnedTraders) {
    const drainSol = async (): Promise<bigint> => {
      const { value: bal } = await rpc.getBalance(t.signer.address).send();
      if (bal > 0n) {
        await send(
          rpc,
          payer,
          [getTransferSolInstruction({ source: t.signer, destination: payer.address, amount: bal })],
          { label: "reclaim_sol" }
        );
      }
      return bal;
    };
    try {
      const ixs: IInstruction[] = [];
      let free = 0n;
      try {
        const p = await fetchPosition(rpc, t.position);
        free = p.data.collateral - p.data.locked;
      } catch {
        /* delegated / closed / unreadable: skip the collateral leg */
      }
      if (free > 0n) {
        ixs.push(
          getWithdrawInstruction({
            owner: t.signer, market: t.market.market, position: t.position,
            collateralMint: mint, ownerToken: t.ata, vault: t.market.vault, amount: free,
          })
        );
      }
      let bal = 0n;
      try {
        bal = await tokenBalance(rpc, t.ata);
      } catch {
        /* no ATA */
      }
      const sweep = bal + free;
      if (sweep > 0n) {
        ixs.push(
          getTransferInstruction({ source: t.ata, destination: payerAta, authority: t.signer, amount: sweep })
        );
      }
      ixs.push(getCloseAccountInstruction({ account: t.ata, destination: payer.address, owner: t.signer }));
      const { value: solBal } = await rpc.getBalance(t.signer.address).send();
      if (solBal > 0n) {
        ixs.push(getTransferSolInstruction({ source: t.signer, destination: payer.address, amount: solBal }));
      }
      await send(rpc, payer, ixs, { label: "reclaim_trader" });
      okCount += 1;
      lamports += solBal;
      usdc += sweep;
    } catch {
      // Full reclaim failed (open short, committed/delegated position, etc.);
      // fall back to at least draining the trader wallet's SOL.
      try {
        lamports += await drainSol();
        okCount += 1;
      } catch {
        /* give up on this trader */
      }
    }
  }

  // ---- Pass 2: per-trader Position PDA closes (only flat positions) ----
  let posClosed = 0;
  for (const t of spawnedTraders) {
    if (!(await accountExists(rpc, t.position))) continue;
    const rent = await lamportsOf(rpc, t.position);
    const ok = await tryClose("close_position", () =>
      send(rpc, payer, [
        getClosePositionInstruction({
          owner: t.signer, market: t.market.market,
          destination: payer.address, position: t.position,
        }),
      ], { label: "close_position" })
    );
    if (ok) { posClosed += 1; lamports += rent; }
  }

  // ---- Pass 2b: per-trader Portfolio PDA closes ----
  let pfClosed = 0;
  for (const p of spawnedPortfolios) {
    if (!(await accountExists(rpc, p.portfolio))) continue;
    const rent = await lamportsOf(rpc, p.portfolio);
    const ok = await tryClose("close_portfolio", () =>
      send(rpc, payer, [
        getClosePortfolioInstruction({
          owner: p.owner, destination: payer.address, portfolio: p.portfolio,
        }),
      ], { label: "close_portfolio" })
    );
    if (ok) { pfClosed += 1; lamports += rent; }
  }

  // ---- Pass 3: per-market PDA closes ----
  let mktClosed = 0;
  for (const m of spawnedMarkets) {
    const mark = await markPda(m.market);
    const scheduler = await schedulerPda(m.market);
    const insurance = await insurancePda(m.market);

    // Optional sub-PDAs first (only attempt if initialized).
    if (await accountExists(rpc, insurance)) {
      const rent = await lamportsOf(rpc, insurance);
      if (await tryClose("close_insurance", () =>
        send(rpc, payer, [
          getCloseInsuranceInstruction({
            admin: payer, market: m.market, collateralMint: mint,
            adminToken: payerAta, insurance,
          }),
        ], { label: "close_insurance" })
      )) lamports += rent;
    }
    if (await accountExists(rpc, mark)) {
      const rent = await lamportsOf(rpc, mark);
      if (await tryClose("close_mark", () =>
        send(rpc, payer, [getCloseMarkInstruction({ admin: payer, market: m.market, mark })],
          { label: "close_mark" })
      )) lamports += rent;
    }
    if (await accountExists(rpc, scheduler)) {
      const rent = await lamportsOf(rpc, scheduler);
      if (await tryClose("close_scheduler", () =>
        send(rpc, payer, [getCloseSchedulerInstruction({ admin: payer, market: m.market, scheduler })],
          { label: "close_scheduler" })
      )) lamports += rent;
    }

    // Mandatory per-market PDAs (always initialized by makeMarket).
    const mandatory = await pendingRent(rpc, [m.observations, m.settlement, m.book]);
    let closedAllMandatory = true;
    if (await accountExists(rpc, m.observations)) {
      closedAllMandatory = (await tryClose("close_observations", () =>
        send(rpc, payer, [getCloseObservationsInstruction({ admin: payer, market: m.market, observations: m.observations })],
          { label: "close_observations" })
      )) && closedAllMandatory;
    }
    if (await accountExists(rpc, m.settlement)) {
      closedAllMandatory = (await tryClose("close_settlement", () =>
        send(rpc, payer, [getCloseSettlementInstruction({ admin: payer, market: m.market, settlement: m.settlement })],
          { label: "close_settlement" })
      )) && closedAllMandatory;
    }
    if (await accountExists(rpc, m.book)) {
      closedAllMandatory = (await tryClose("close_order_book", () =>
        send(rpc, payer, [getCloseOrderBookInstruction({ admin: payer, market: m.market, orderBook: m.book })],
          { label: "close_order_book" })
      )) && closedAllMandatory;
    }

    // close_market is last: it shuts the vault SPL account and the Market PDA,
    // and only succeeds when the vault is empty + OI is zero.
    if (closedAllMandatory) {
      const mktRent = await pendingRent(rpc, [m.market, m.vault]);
      if (await tryClose("close_market", () =>
        send(rpc, payer, [getCloseMarketInstruction({ admin: payer, market: m.market, vault: m.vault })],
          { label: "close_market" })
      )) { lamports += mandatory + mktRent; mktClosed += 1; }
    }
  }

  console.log(
    `      ↳ reclaimed ${okCount}/${spawnedTraders.length} traders, ` +
      `${posClosed}/${spawnedTraders.length} positions, ` +
      `${pfClosed}/${spawnedPortfolios.length} portfolios, ` +
      `${mktClosed}/${spawnedMarkets.length} markets → ` +
      `${(Number(lamports) / 1e9).toFixed(6)} SOL + ${(Number(usdc) / 1e6).toFixed(2)} USDC to funder`
  );
}

describe("CLEAVE protocol (live devnet)", function () {
  this.timeout(600_000);

  let trading: Market;

  before(async () => {
    resetMetrics();
    rpc = baseRpc();
    payer = await loadPayer();
    mint = DEVNET_USDC; // fund test traders by transfer (we lack mint authority)
    // Far-future expiry so order-book tests are never blocked by expiry.
    trading = await makeMarket({
      strike: USDC(0.05),
      expiry: BigInt(nowSec() + 24 * 3600),
      kind: OptionKind.Call,
    });
  });

  after(async () => {
    await reclaimToFunder();
    printMetricsSummary("base layer");
  });

  describe("initialize_market", () => {
    it("stores the configured series", async () => {
      const m = await g(() => fetchMarket(rpc, trading.market));
      expect(m.data.admin).to.eq(payer.address);
      expect(m.data.collateralMint).to.eq(mint);
      expect(m.data.strike).to.eq(USDC(0.05));
      expect(m.data.kind).to.eq(OptionKind.Call);
      expect(m.data.paused).to.eq(false);
      expect(m.data.oracle).to.eq(PYTH_SOL_USD);
    });

    it("rejects strike = 0", async () => {
      const expiry = BigInt(nowSec() + 24 * 3600);
      const market = await marketPda(NATIVE_MINT, 0n, expiry, OptionKind.Call);
      const { code } = await simulateErr(rpc, payer, [
        getInitializeMarketInstruction({
          admin: payer, collateralMint: mint, market,
          vault: await vaultPda(market), oracle: PYTH_SOL_USD, rent: RENT,
          underlying: NATIVE_MINT, strike: 0n, expiryTs: expiry, kind: OptionKind.Call,
          oracleFeedId: feedIdBytes(), contractSize: SCALE, twapWindow: 3600n,
          oracleMaxConfidenceBps: 1000, feeBps: 0,
        }),
      ]);
      expect(code).to.eq(errCode("InvalidStrike"));
    });

    it("rejects contract_size = 0", async () => {
      const expiry = BigInt(nowSec() + 24 * 3600);
      const market = await marketPda(NATIVE_MINT, USDC(7), expiry, OptionKind.Put);
      const { code } = await simulateErr(rpc, payer, [
        getInitializeMarketInstruction({
          admin: payer, collateralMint: mint, market,
          vault: await vaultPda(market), oracle: PYTH_SOL_USD, rent: RENT,
          underlying: NATIVE_MINT, strike: USDC(7), expiryTs: expiry, kind: OptionKind.Put,
          oracleFeedId: feedIdBytes(), contractSize: 0n, twapWindow: 3600n,
          oracleMaxConfidenceBps: 1000, feeBps: 0,
        }),
      ]);
      expect(code).to.eq(errCode("InvalidContractSize"));
    });

    it("rejects expiry in the past", async () => {
      const expiry = BigInt(nowSec() - 10);
      const market = await marketPda(NATIVE_MINT, USDC(9), expiry, OptionKind.Call);
      const { code } = await simulateErr(rpc, payer, [
        getInitializeMarketInstruction({
          admin: payer, collateralMint: mint, market,
          vault: await vaultPda(market), oracle: PYTH_SOL_USD, rent: RENT,
          underlying: NATIVE_MINT, strike: USDC(9), expiryTs: expiry, kind: OptionKind.Call,
          oracleFeedId: feedIdBytes(), contractSize: SCALE, twapWindow: 3600n,
          oracleMaxConfidenceBps: 1000, feeBps: 0,
        }),
      ]);
      expect(code).to.eq(errCode("InvalidExpiry"));
    });

    it("rejects fee_bps > 10000", async () => {
      const expiry = BigInt(nowSec() + 24 * 3600);
      const market = await marketPda(NATIVE_MINT, USDC(11), expiry, OptionKind.Call);
      const { code } = await simulateErr(rpc, payer, [
        getInitializeMarketInstruction({
          admin: payer, collateralMint: mint, market,
          vault: await vaultPda(market), oracle: PYTH_SOL_USD, rent: RENT,
          underlying: NATIVE_MINT, strike: USDC(11), expiryTs: expiry, kind: OptionKind.Call,
          oracleFeedId: feedIdBytes(), contractSize: SCALE, twapWindow: 3600n,
          oracleMaxConfidenceBps: 1000, feeBps: 10001,
        }),
      ]);
      expect(code).to.eq(errCode("InvalidFeeBps"));
    });
  });

  describe("collateral: deposit / write / withdraw", () => {
    it("deposit credits position collateral", async () => {
      const t = await makeTrader(trading, USDC(0.2));
      const p = await g(() => fetchPosition(rpc, t.position));
      expect(p.data.collateral).to.eq(USDC(0.2));
      expect(p.data.locked).to.eq(0n);
    });

    it("write locks strike*amount and grows short_size", async () => {
      const t = await makeTrader(trading, USDC(0.2));
      await send(rpc, t.signer, [
        getWriteInstruction({ owner: t.signer, market: trading.market, position: t.position, amount: 3n }),
      ], { label: "write" });
      const p = await g(() => fetchPosition(rpc, t.position));
      expect(p.data.shortSize).to.eq(3n);
      expect(p.data.locked).to.eq(USDC(0.05) * 3n);
    });

    it("rejects write beyond free collateral", async () => {
      const t = await makeTrader(trading, USDC(0.03)); // < one contract ($0.05)
      const { code } = await simulateErr(rpc, t.signer, [
        getWriteInstruction({ owner: t.signer, market: trading.market, position: t.position, amount: 1n }),
      ]);
      expect(code).to.eq(errCode("InsufficientCollateral"));
    });

    it("withdraw beyond free collateral is rejected", async () => {
      const t = await makeTrader(trading, USDC(0.2));
      await send(rpc, t.signer, [
        getWriteInstruction({ owner: t.signer, market: trading.market, position: t.position, amount: 1n }),
      ], { label: "write" });
      // free = 0.2 - 0.05 = 0.15; withdrawing 0.18 must fail.
      const { code } = await simulateErr(rpc, t.signer, [
        getWithdrawInstruction({
          owner: t.signer, market: trading.market, position: t.position,
          collateralMint: mint, ownerToken: t.ata, vault: trading.vault, amount: USDC(0.18),
        }),
      ]);
      expect(code).to.eq(errCode("InsufficientCollateral"));
    });

    it("withdraw of free collateral returns tokens", async () => {
      const t = await makeTrader(trading, USDC(0.2));
      const before = await tokenBalance(rpc, t.ata);
      await send(rpc, t.signer, [
        getWithdrawInstruction({
          owner: t.signer, market: trading.market, position: t.position,
          collateralMint: mint, ownerToken: t.ata, vault: trading.vault, amount: USDC(0.1),
        }),
      ], { label: "withdraw" });
      const after = await tokenBalance(rpc, t.ata);
      expect(after - before).to.eq(USDC(0.1));
    });

    it("close_write releases collateral for uncommitted shorts", async () => {
      const t = await makeTrader(trading, USDC(0.2));
      await send(rpc, t.signer, [
        getWriteInstruction({ owner: t.signer, market: trading.market, position: t.position, amount: 2n }),
      ], { label: "write" });
      await send(rpc, t.signer, [
        getCloseWriteInstruction({ owner: t.signer, market: trading.market, position: t.position, amount: 1n }),
      ], { label: "close_write" });
      const p = await g(() => fetchPosition(rpc, t.position));
      expect(p.data.shortSize).to.eq(1n);
      expect(p.data.locked).to.eq(USDC(0.05));
    });
  });

  describe("order book: place / cancel / match (base layer)", () => {
    it("matches a buy against a writer's sell and moves premium internally", async () => {
      const m = await makeMarket({
        strike: USDC(0.05),
        expiry: BigInt(nowSec() + 24 * 3600),
        kind: OptionKind.Call,
      });
      const writer = await makeTrader(m, USDC(0.3));
      const buyer = await makeTrader(m, USDC(0.1));
      const price = USDC(0.01); // premium per contract

      await send(rpc, writer.signer, [
        getWriteInstruction({ owner: writer.signer, market: m.market, position: writer.position, amount: 4n }),
      ], { label: "write" });
      await send(rpc, writer.signer, [
        getPlaceOrderInstruction({
          trader: writer.signer, orderBook: m.book, position: writer.position,
          side: Side.Sell, orderType: OrderType.Limit, amount: 2n, price, clientOrderId: 1n,
        }),
      ], { label: "place_sell" });
      await send(rpc, buyer.signer, [
        getPlaceOrderInstruction({
          trader: buyer.signer, orderBook: m.book, position: buyer.position,
          side: Side.Buy, orderType: OrderType.Limit, amount: 2n, price, clientOrderId: 1n,
        }),
      ], { label: "place_buy" });

      const buyerBefore = await g(() => fetchPosition(rpc, buyer.position));
      expect(buyerBefore.data.premiumReserved).to.eq(price * 2n);

      await send(rpc, payer, [
        getMatchOrderInstruction({
          cranker: payer, orderBook: m.book,
          bidPosition: buyer.position, askPosition: writer.position,
        }),
      ]);

      const buyerPos = await g(() => fetchPosition(rpc, buyer.position));
      const writerPos = await g(() => fetchPosition(rpc, writer.position));
      const book = await g(() => fetchOrderBook(rpc, m.book));

      expect(buyerPos.data.longSize).to.eq(2n);
      expect(buyerPos.data.premiumReserved).to.eq(0n);
      expect(buyerPos.data.collateral).to.eq(USDC(0.1) - price * 2n);
      expect(writerPos.data.committedShort).to.eq(2n);
      expect(writerPos.data.collateral).to.eq(USDC(0.3) + price * 2n);
      // OI conservation: longs created == shorts committed.
      expect(book.data.openInterestLong).to.eq(book.data.openInterestShort);
      expect(book.data.openInterestLong).to.eq(2n);
    });

    it("market buy sweeps a resting ask in one taker tx", async () => {
      const m = await makeMarket({
        strike: USDC(0.05),
        expiry: BigInt(nowSec() + 24 * 3600),
        kind: OptionKind.Call,
      });
      const writer = await makeTrader(m, USDC(0.3));
      const taker = await makeTrader(m, USDC(0.1));
      const ask = USDC(0.01);

      await send(rpc, writer.signer, [
        getWriteInstruction({ owner: writer.signer, market: m.market, position: writer.position, amount: 4n }),
      ], { label: "write" });
      await send(rpc, writer.signer, [
        getPlaceOrderInstruction({
          trader: writer.signer, orderBook: m.book, position: writer.position,
          side: Side.Sell, orderType: OrderType.Limit, amount: 2n, price: ask, clientOrderId: 1n,
        }),
      ], { label: "place_sell" });

      const base = getPlaceMarketOrderInstruction({
        trader: taker.signer, orderBook: m.book, position: taker.position,
        side: Side.Buy, amount: 2n, worstPrice: USDC(0.02), // slippage cap above the ask
      });
      const ix = {
        ...base,
        accounts: [...base.accounts, { address: writer.position, role: AccountRole.WRITABLE }],
      } as IInstruction;
      await send(rpc, taker.signer, [ix], { label: "market_buy" });

      const takerPos = await g(() => fetchPosition(rpc, taker.position));
      const writerPos = await g(() => fetchPosition(rpc, writer.position));
      const book = await g(() => fetchOrderBook(rpc, m.book));

      expect(takerPos.data.longSize).to.eq(2n);
      expect(takerPos.data.collateral).to.eq(USDC(0.1) - ask * 2n);
      expect(takerPos.data.premiumReserved).to.eq(0n); // taker never reserved
      expect(writerPos.data.committedShort).to.eq(2n);
      expect(writerPos.data.collateral).to.eq(USDC(0.3) + ask * 2n);
      expect(book.data.asks.length).to.eq(0); // fully consumed, nothing left resting
      expect(book.data.openInterestLong).to.eq(book.data.openInterestShort);
      expect(book.data.openInterestLong).to.eq(2n);
    });

    it("market sell sweeps a resting bid in one taker tx", async () => {
      const m = await makeMarket({
        strike: USDC(0.05),
        expiry: BigInt(nowSec() + 24 * 3600),
        kind: OptionKind.Call,
      });
      const buyer = await makeTrader(m, USDC(0.1));
      const taker = await makeTrader(m, USDC(0.3));
      const bid = USDC(0.01);

      await send(rpc, buyer.signer, [
        getPlaceOrderInstruction({
          trader: buyer.signer, orderBook: m.book, position: buyer.position,
          side: Side.Buy, orderType: OrderType.Limit, amount: 2n, price: bid, clientOrderId: 1n,
        }),
      ], { label: "place_buy" });
      await send(rpc, taker.signer, [
        getWriteInstruction({ owner: taker.signer, market: m.market, position: taker.position, amount: 2n }),
      ], { label: "write" });

      const base = getPlaceMarketOrderInstruction({
        trader: taker.signer, orderBook: m.book, position: taker.position,
        side: Side.Sell, amount: 2n, worstPrice: USDC(0.005), // min acceptable, below the bid
      });
      const ix = {
        ...base,
        accounts: [...base.accounts, { address: buyer.position, role: AccountRole.WRITABLE }],
      } as IInstruction;
      await send(rpc, taker.signer, [ix], { label: "market_sell" });

      const takerPos = await g(() => fetchPosition(rpc, taker.position));
      const buyerPos = await g(() => fetchPosition(rpc, buyer.position));
      const book = await g(() => fetchOrderBook(rpc, m.book));

      expect(takerPos.data.committedShort).to.eq(2n);
      expect(takerPos.data.collateral).to.eq(USDC(0.3) + bid * 2n);
      expect(buyerPos.data.longSize).to.eq(2n);
      expect(buyerPos.data.premiumReserved).to.eq(0n);
      expect(buyerPos.data.collateral).to.eq(USDC(0.1) - bid * 2n);
      expect(book.data.bids.length).to.eq(0);
      expect(book.data.openInterestLong).to.eq(2n);
    });

    it("market buy past the slippage bound is rejected", async () => {
      const m = await makeMarket({
        strike: USDC(0.05),
        expiry: BigInt(nowSec() + 24 * 3600),
        kind: OptionKind.Call,
      });
      const writer = await makeTrader(m, USDC(0.3));
      const taker = await makeTrader(m, USDC(0.2));
      await send(rpc, writer.signer, [
        getWriteInstruction({ owner: writer.signer, market: m.market, position: writer.position, amount: 2n }),
      ], { label: "write" });
      await send(rpc, writer.signer, [
        getPlaceOrderInstruction({
          trader: writer.signer, orderBook: m.book, position: writer.position,
          side: Side.Sell, orderType: OrderType.Limit, amount: 2n, price: USDC(0.02), clientOrderId: 1n,
        }),
      ], { label: "place_sell" });

      const base = getPlaceMarketOrderInstruction({
        trader: taker.signer, orderBook: m.book, position: taker.position,
        side: Side.Buy, amount: 1n, worstPrice: USDC(0.01), // below the ask → must reject
      });
      const ix = {
        ...base,
        accounts: [...base.accounts, { address: writer.position, role: AccountRole.WRITABLE }],
      } as IInstruction;
      const { code } = await simulateErr(rpc, taker.signer, [ix]);
      expect(code).to.eq(errCode("SlippageExceeded"));
    });

    it("market order against an empty book is rejected (NoLiquidity)", async () => {
      const m = await makeMarket({
        strike: USDC(0.05),
        expiry: BigInt(nowSec() + 24 * 3600),
        kind: OptionKind.Call,
      });
      const taker = await makeTrader(m, USDC(0.2));
      const ix = getPlaceMarketOrderInstruction({
        trader: taker.signer, orderBook: m.book, position: taker.position,
        side: Side.Buy, amount: 1n, worstPrice: 0n,
      });
      const { code } = await simulateErr(rpc, taker.signer, [ix]);
      expect(code).to.eq(errCode("NoLiquidity"));
    });

    it("place buy beyond free collateral is rejected", async () => {
      const buyer = await makeTrader(trading, USDC(0.05));
      const { code } = await simulateErr(rpc, buyer.signer, [
        getPlaceOrderInstruction({
          trader: buyer.signer, orderBook: trading.book, position: buyer.position,
          side: Side.Buy, orderType: OrderType.Limit, amount: 10n, price: USDC(0.01), clientOrderId: 9n,
        }),
      ]);
      expect(code).to.eq(errCode("InsufficientCollateral"));
    });

    it("place sell beyond short capacity is rejected", async () => {
      const writer = await makeTrader(trading, USDC(0.2));
      await send(rpc, writer.signer, [
        getWriteInstruction({ owner: writer.signer, market: trading.market, position: writer.position, amount: 1n }),
      ], { label: "write" });
      const { code } = await simulateErr(rpc, writer.signer, [
        getPlaceOrderInstruction({
          trader: writer.signer, orderBook: trading.book, position: writer.position,
          side: Side.Sell, orderType: OrderType.Limit, amount: 5n, price: USDC(0.01), clientOrderId: 9n,
        }),
      ]);
      expect(code).to.eq(errCode("InsufficientShortCapacity"));
    });

    it("cancel releases the buyer's reserved premium", async () => {
      const buyer = await makeTrader(trading, USDC(0.1));
      await send(rpc, buyer.signer, [
        getPlaceOrderInstruction({
          trader: buyer.signer, orderBook: trading.book, position: buyer.position,
          side: Side.Buy, orderType: OrderType.Limit, amount: 3n, price: USDC(0.01), clientOrderId: 77n,
        }),
      ], { label: "place_buy" });
      let p = await g(() => fetchPosition(rpc, buyer.position));
      expect(p.data.premiumReserved).to.eq(USDC(0.01) * 3n);
      await send(rpc, buyer.signer, [
        getCancelOrderInstruction({
          trader: buyer.signer, orderBook: trading.book, position: buyer.position, clientOrderId: 77n,
        }),
      ], { label: "cancel_order" });
      p = await g(() => fetchPosition(rpc, buyer.position));
      expect(p.data.premiumReserved).to.eq(0n);
    });

    it("rejects zero amount / zero price orders", async () => {
      const buyer = await makeTrader(trading, USDC(0.1));
      const z1 = await simulateErr(rpc, buyer.signer, [
        getPlaceOrderInstruction({
          trader: buyer.signer, orderBook: trading.book, position: buyer.position,
          side: Side.Buy, orderType: OrderType.Limit, amount: 0n, price: USDC(0.01), clientOrderId: 1n,
        }),
      ]);
      expect(z1.code).to.eq(errCode("ZeroAmount"));
      const z2 = await simulateErr(rpc, buyer.signer, [
        getPlaceOrderInstruction({
          trader: buyer.signer, orderBook: trading.book, position: buyer.position,
          side: Side.Buy, orderType: OrderType.Limit, amount: 1n, price: 0n, clientOrderId: 1n,
        }),
      ]);
      expect(z2.code).to.eq(errCode("ZeroPrice"));
    });
  });

  describe("pause / authority", () => {
    it("blocks write while paused, then resumes", async () => {
      const m = await makeMarket({ strike: USDC(0.05), expiry: BigInt(nowSec() + 24 * 3600) });
      const t = await makeTrader(m, USDC(0.1));
      await send(rpc, payer, [getSetPausedInstruction({ admin: payer, market: m.market, paused: true })], { label: "pause" });
      const { code } = await simulateErr(rpc, t.signer, [
        getWriteInstruction({ owner: t.signer, market: m.market, position: t.position, amount: 1n }),
      ]);
      expect(code).to.eq(errCode("MarketPaused"));
      await send(rpc, payer, [getSetPausedInstruction({ admin: payer, market: m.market, paused: false })], { label: "unpause" });
      await send(rpc, t.signer, [
        getWriteInstruction({ owner: t.signer, market: m.market, position: t.position, amount: 1n }),
      ], { label: "write" });
      const p = await g(() => fetchPosition(rpc, t.position));
      expect(p.data.shortSize).to.eq(1n);
    });

    it("rejects pause / update by a non-admin", async () => {
      const stranger = await fundSigner(rpc, payer, 0.02);
      const pause = await simulateErr(rpc, stranger, [
        getSetPausedInstruction({ admin: stranger, market: trading.market, paused: true }),
      ]);
      expect(pause.code).to.eq(errCode("Unauthorized"));
      const upd = await simulateErr(rpc, stranger, [
        getUpdateMarketInstruction({
          admin: stranger, market: trading.market,
          feeBps: 10, twapWindow: null, oracleMaxConfidenceBps: null, oracle: null,
        }),
      ]);
      expect(upd.code).to.eq(errCode("Unauthorized"));
    });

    it("admin can update governance knobs", async () => {
      await send(rpc, payer, [
        getUpdateMarketInstruction({
          admin: payer, market: trading.market,
          feeBps: 25, twapWindow: 7200n, oracleMaxConfidenceBps: 500, oracle: null,
        }),
      ]);
      const m = await g(() => fetchMarket(rpc, trading.market));
      expect(m.data.feeBps).to.eq(25);
      expect(m.data.twapWindow).to.eq(7200n);
      expect(m.data.oracleMaxConfidenceBps).to.eq(500);
    });
  });

  describe("settlement (real Pyth)", () => {
    it("rejects settle before expiry", async () => {
      const { code } = await simulateErr(rpc, payer, [
        getSettleExpiryInstruction({
          caller: payer, market: trading.market, settlement: trading.settlement,
          orderBook: trading.book, observations: trading.observations,
        }),
      ]);
      expect(code).to.eq(errCode("MarketNotExpired"));
    });

    it("rejects settle with too few TWAP samples (OracleTooStale)", async () => {
      // Fresh market, no samples recorded → settle after expiry must fail the
      // MIN_TWAP_SAMPLES gate.
      const expiry = BigInt(nowSec() + 8);
      const m = await makeMarket({ strike: USDC(0.05), expiry, twapWindow: 86_400n });
      while (nowSec() < Number(expiry) + 2) await sleep(2000);
      const { code } = await simulateErr(rpc, payer, [
        getSettleExpiryInstruction({
          caller: payer, market: m.market, settlement: m.settlement,
          orderBook: m.book, observations: m.observations,
        }),
      ]);
      expect(code).to.eq(errCode("OracleTooStale"));
    });

    it("settles ITM call, pays the long and releases writer residual", async () => {
      const pyth = await readPyth(rpc);
      // ITM call: strike ~$8 below the live mark, in micro-USDC.
      const strike = pyth.markMicro - USDC(8);
      // Expiry must outlast setup below; wide TWAP window so an infrequently-
      // updated devnet feed still reads as fresh at settle time.
      const expiry = BigInt(nowSec() + 60);
      // Small contract_size keeps writer collateral tiny even though the strike
      // tracks the live ~$60 SOL price (collateral_for(1) = strike*cs/SCALE).
      const contractSize = 1000n;
      const m = await makeMarket({
        strike,
        expiry,
        kind: OptionKind.Call,
        maxConfBps: 1000,
        twapWindow: 86_400n,
        contractSize,
      });

      const collForOne = (strike * contractSize) / SCALE;
      const writer = await makeTrader(m, collForOne + USDC(0.05));
      const buyer = await makeTrader(m, USDC(0.05));
      const price = USDC(0.01);
      await send(rpc, writer.signer, [
        getWriteInstruction({ owner: writer.signer, market: m.market, position: writer.position, amount: 1n }),
      ], { label: "write" });
      await send(rpc, writer.signer, [
        getPlaceOrderInstruction({
          trader: writer.signer, orderBook: m.book, position: writer.position,
          side: Side.Sell, orderType: OrderType.Limit, amount: 1n, price, clientOrderId: 1n,
        }),
      ], { label: "place_sell" });
      await send(rpc, buyer.signer, [
        getPlaceOrderInstruction({
          trader: buyer.signer, orderBook: m.book, position: buyer.position,
          side: Side.Buy, orderType: OrderType.Limit, amount: 1n, price, clientOrderId: 1n,
        }),
      ], { label: "place_buy" });
      await send(rpc, payer, [
        getMatchOrderInstruction({
          cranker: payer, orderBook: m.book, bidPosition: buyer.position, askPosition: writer.position,
        }),
      ], { label: "match_order" });

      // exercise/release before settle must fail.
      const pre = await simulateErr(rpc, buyer.signer, [
        getExerciseLongInstruction({
          owner: buyer.signer, market: m.market, settlement: m.settlement, position: buyer.position,
          collateralMint: mint, ownerToken: buyer.ata, vault: m.vault,
        }),
      ]);
      expect(pre.code).to.eq(errCode("NotSettled"));

      // Crank the oracle TWAP: record several Pyth samples (spaced so the
      // publish_time advances) into the ring buffer before expiry.
      for (let i = 0; i < 5; i++) {
        await send(rpc, payer, [
          getRecordOracleSampleInstruction({
            cranker: payer, market: m.market, oracle: PYTH_SOL_USD, observations: m.observations,
          }),
        ], { label: "record_sample" });
        await sleep(1500);
      }

      // Wait for expiry, then settle from the TWAP buffer.
      while (nowSec() < Number(expiry) + 2) await sleep(2000);
      await send(rpc, payer, [
        getSettleExpiryInstruction({
          caller: payer, market: m.market, settlement: m.settlement, orderBook: m.book, observations: m.observations,
        }),
      ], { label: "settle_expiry" });
      const s = await g(() => fetchSettlement(rpc, m.settlement));
      expect(s.data.settled).to.eq(true);
      expect(s.data.twapSampleCount >= 3, "TWAP must average >=3 samples").to.eq(true);
      expect(s.data.payoutPerLong > 0n, "call should settle ITM").to.eq(true);
      // payout = (final_mark - strike) * contract_size / SCALE (ITM, uncapped).
      expect(s.data.payoutPerLong).to.eq(((s.data.finalMark - strike) * contractSize) / SCALE);

      // double settle rejected.
      const dbl = await simulateErr(rpc, payer, [
        getSettleExpiryInstruction({
          caller: payer, market: m.market, settlement: m.settlement, orderBook: m.book, observations: m.observations,
        }),
      ]);
      expect(dbl.code).to.eq(errCode("AlreadySettled"));

      // long exercises and is paid from the vault.
      const buyerBefore = await tokenBalance(rpc, buyer.ata);
      await send(rpc, buyer.signer, [
        getExerciseLongInstruction({
          owner: buyer.signer, market: m.market, settlement: m.settlement, position: buyer.position,
          collateralMint: mint, ownerToken: buyer.ata, vault: m.vault,
        }),
      ], { label: "exercise_long" });
      const buyerAfter = await tokenBalance(rpc, buyer.ata);
      expect(buyerAfter - buyerBefore).to.eq(s.data.payoutPerLong);

      // writer reclaims residual = collateral - liability.
      const writerPos = await g(() => fetchPosition(rpc, writer.position));
      const liability = writerPos.data.committedShort * s.data.payoutPerLong;
      const expectResidual = writerPos.data.collateral - liability;
      const writerBefore = await tokenBalance(rpc, writer.ata);
      await send(rpc, writer.signer, [
        getReleaseCollateralInstruction({
          owner: writer.signer, market: m.market, settlement: m.settlement, position: writer.position,
          collateralMint: mint, ownerToken: writer.ata, vault: m.vault,
        }),
      ], { label: "release_collateral" });
      const writerAfter = await tokenBalance(rpc, writer.ata);
      expect(writerAfter - writerBefore).to.eq(expectResidual);

      // buyer withdraws their remaining internal collateral (deposit - premium).
      const buyerPos = await g(() => fetchPosition(rpc, buyer.position));
      if (buyerPos.data.collateral > 0n) {
        await send(rpc, buyer.signer, [
          getWithdrawInstruction({
            owner: buyer.signer, market: m.market, position: buyer.position,
            collateralMint: mint, ownerToken: buyer.ata, vault: m.vault, amount: buyerPos.data.collateral,
          }),
        ], { label: "withdraw" });
      }

      // vault fully drained: every base unit is accounted for (fee_bps = 0).
      const vaultBal = await tokenBalance(rpc, m.vault);
      expect(vaultBal).to.eq(0n);
    });
  });

  describe("greeks (on-chain Black-Scholes)", () => {
    it("computes ATM call mark + greeks matching reference", async () => {
      // strike $100, ~1y to expiry, ATM spot $100, 20% IV, r=0
      //   call ≈ $7.97, delta = N(0.1) ≈ 0.5398
      const expiry = BigInt(nowSec() + 31_536_000);
      const m = await makeMarket({ strike: USDC(100), expiry, kind: OptionKind.Call });
      const mark = await markPda(m.market);
      await send(rpc, payer, [
        getInitializeMarkInstruction({ admin: payer, market: m.market, mark }),
      ], { label: "init_mark" });
      await send(rpc, payer, [
        getUpdateGreeksInstruction({
          cranker: payer, market: m.market, mark, spot: USDC(100), ivBps: 2000,
        }),
      ], { label: "update_greeks" });

      const ms = await g(() => fetchMarkState(rpc, mark));
      const WAD = 1_000_000_000n;
      // mark price within ±$0.15 of $7.9656
      const dPrice = ms.data.markPrice - USDC(7.9656);
      expect(dPrice > -USDC(0.15) && dPrice < USDC(0.15), `mark=${ms.data.markPrice}`).to.eq(true);
      // delta within ±0.02 of 0.5398 (WAD)
      const dDelta = ms.data.delta - 539_828_000n;
      expect(dDelta > -(WAD / 50n) && dDelta < WAD / 50n, `delta=${ms.data.delta}`).to.eq(true);
      expect(ms.data.gamma > 0n, "gamma>0").to.eq(true);
      expect(ms.data.vega > 0n, "vega>0").to.eq(true);
      expect(ms.data.theta < 0n, "theta<0").to.eq(true);
    });

    it("put delta is negative and call−put delta ≈ 1", async () => {
      const expiry = BigInt(nowSec() + 31_536_000);
      const call = await makeMarket({ strike: USDC(100), expiry, kind: OptionKind.Call });
      const put = await makeMarket({ strike: USDC(100), expiry, kind: OptionKind.Put });
      const cMark = await markPda(call.market);
      const pMark = await markPda(put.market);
      for (const [mk, mka] of [[call, cMark], [put, pMark]] as const) {
        await send(rpc, payer, [getInitializeMarkInstruction({ admin: payer, market: mk.market, mark: mka })], { label: "init_mark" });
        await send(rpc, payer, [
          getUpdateGreeksInstruction({ cranker: payer, market: mk.market, mark: mka, spot: USDC(100), ivBps: 2000 }),
        ], { label: "update_greeks" });
      }
      const c = await g(() => fetchMarkState(rpc, cMark));
      const p = await g(() => fetchMarkState(rpc, pMark));
      const WAD = 1_000_000_000n;
      expect(p.data.delta < 0n, "put delta < 0").to.eq(true);
      const diff = c.data.delta - p.data.delta; // ≈ 1.0 (WAD)
      expect(diff > WAD - WAD / 50n && diff < WAD + WAD / 50n, `diff=${diff}`).to.eq(true);
    });
  });

  describe("margin / liquidation / insurance", () => {
    async function marginMarket() {
      const expiry = BigInt(nowSec() + 31_536_000);
      const m = await makeMarket({ strike: USDC(1), expiry, kind: OptionKind.Call });
      const mark = await markPda(m.market);
      const insurance = await insurancePda(m.market);
      const payerAta = await ataFor(payer.address, mint);
      await send(rpc, payer, [
        getInitializeMarkInstruction({ admin: payer, market: m.market, mark }),
        getInitializeInsuranceInstruction({ admin: payer, market: m.market, collateralMint: mint, insurance, rent: RENT }),
      ], { label: "init_mark+insurance" });
      await send(rpc, payer, [
        getFundInsuranceInstruction({ funder: payer, market: m.market, collateralMint: mint, funderToken: payerAta, insurance, amount: USDC(1) }),
      ], { label: "fund_insurance" });
      return { m, mark, insurance, payerAta };
    }

    it("writes a leveraged short on SPAN-lite margin (locked < full)", async () => {
      const { m, mark } = await marginMarket();
      const w = await makeTrader(m, USDC(0.3));
      await send(rpc, payer, [
        getUpdateGreeksInstruction({ cranker: payer, market: m.market, mark, spot: USDC(1), ivBps: 2000 }),
      ], { label: "update_greeks" });
      await send(rpc, w.signer, [
        getWriteMarginInstruction({ owner: w.signer, market: m.market, mark, position: w.position, amount: 1n }),
      ], { label: "write_margin" });
      const p = await g(() => fetchPosition(rpc, w.position));
      expect(p.data.isMargin).to.eq(true);
      expect(p.data.shortSize).to.eq(1n);
      expect(p.data.locked > 0n && p.data.locked < USDC(1), `locked=${p.data.locked}`).to.eq(true);
    });

    it("rejects margin write below maintenance margin", async () => {
      const { m, mark } = await marginMarket();
      const w = await makeTrader(m, USDC(0.05)); // < maintenance (~$0.22)
      await send(rpc, payer, [
        getUpdateGreeksInstruction({ cranker: payer, market: m.market, mark, spot: USDC(1), ivBps: 2000 }),
      ], { label: "update_greeks" });
      const { code } = await simulateErr(rpc, w.signer, [
        getWriteMarginInstruction({ owner: w.signer, market: m.market, mark, position: w.position, amount: 1n }),
      ]);
      expect(code).to.eq(errCode("InsufficientCollateral"));
    });

    it("liquidates an under-margined short, insurance restores full collateral", async () => {
      const { m, mark, insurance, payerAta } = await marginMarket();
      const w = await makeTrader(m, USDC(0.3));
      await send(rpc, payer, [
        getUpdateGreeksInstruction({ cranker: payer, market: m.market, mark, spot: USDC(1), ivBps: 2000 }),
      ], { label: "update_greeks" });
      await send(rpc, w.signer, [
        getWriteMarginInstruction({ owner: w.signer, market: m.market, mark, position: w.position, amount: 1n }),
      ], { label: "write_margin" });

      // healthy → not liquidatable.
      const healthy = await simulateErr(rpc, payer, [
        getLiquidateInstruction({
          keeper: payer, market: m.market, mark, position: w.position,
          collateralMint: mint, insurance, vault: m.vault, keeperToken: payerAta,
        }),
      ]);
      expect(healthy.code).to.eq(errCode("NotLiquidatable"));

      // spot doubles → maintenance margin spikes above posted collateral.
      await send(rpc, payer, [
        getUpdateGreeksInstruction({ cranker: payer, market: m.market, mark, spot: USDC(2), ivBps: 2000 }),
      ], { label: "update_greeks" });

      const insBefore = await tokenBalance(rpc, insurance);
      const vaultBefore = await tokenBalance(rpc, m.vault);
      await send(rpc, payer, [
        getLiquidateInstruction({
          keeper: payer, market: m.market, mark, position: w.position,
          collateralMint: mint, insurance, vault: m.vault, keeperToken: payerAta,
        }),
      ], { label: "liquidate" });

      const p = await g(() => fetchPosition(rpc, w.position));
      expect(p.data.isMargin).to.eq(false);
      expect(p.data.collateral).to.eq(USDC(1)); // restored to full
      expect(p.data.locked).to.eq(USDC(1));
      const insAfter = await tokenBalance(rpc, insurance);
      const vaultAfter = await tokenBalance(rpc, m.vault);
      // insurance covered the shortfall ($0.7) into the vault + keeper fee.
      expect(vaultAfter - vaultBefore).to.eq(USDC(0.7));
      expect(insBefore - insAfter >= USDC(0.7), `ins drop=${insBefore - insAfter}`).to.eq(true);
    });
  });

  describe("edge cases / break it", () => {
    it("cancel of a non-existent order → OrderNotFound", async () => {
      const t = await makeTrader(trading, USDC(0.05));
      const { code } = await simulateErr(rpc, t.signer, [
        getCancelOrderInstruction({
          trader: t.signer, orderBook: trading.book, position: t.position, clientOrderId: 99999n,
        }),
      ]);
      expect(code).to.eq(errCode("OrderNotFound"));
    });

    it("match with no crossing orders → OrderNotFound", async () => {
      const m = await makeMarket({ strike: USDC(0.05), expiry: BigInt(nowSec() + 24 * 3600) });
      const t = await makeTrader(m, USDC(0.05));
      const { code } = await simulateErr(rpc, payer, [
        getMatchOrderInstruction({
          cranker: payer, orderBook: m.book, bidPosition: t.position, askPosition: t.position,
        }),
      ]);
      expect(code).to.eq(errCode("OrderNotFound"));
    });

    it("PostOnly order that would cross is rejected (CapExceeded)", async () => {
      const m = await makeMarket({ strike: USDC(0.05), expiry: BigInt(nowSec() + 24 * 3600) });
      const buyer = await makeTrader(m, USDC(0.1));
      const writer = await makeTrader(m, USDC(0.3));
      await send(rpc, buyer.signer, [
        getPlaceOrderInstruction({
          trader: buyer.signer, orderBook: m.book, position: buyer.position,
          side: Side.Buy, orderType: OrderType.Limit, amount: 1n, price: USDC(0.02), clientOrderId: 1n,
        }),
      ], { label: "place_buy" });
      await send(rpc, writer.signer, [
        getWriteInstruction({ owner: writer.signer, market: m.market, position: writer.position, amount: 1n }),
      ], { label: "write" });
      const { code } = await simulateErr(rpc, writer.signer, [
        getPlaceOrderInstruction({
          trader: writer.signer, orderBook: m.book, position: writer.position,
          side: Side.Sell, orderType: OrderType.PostOnly, amount: 1n, price: USDC(0.02), clientOrderId: 2n,
        }),
      ]);
      expect(code).to.eq(errCode("CapExceeded"));
    });

    it("close_write of committed short → ShortCommitted", async () => {
      const m = await makeMarket({ strike: USDC(0.05), expiry: BigInt(nowSec() + 24 * 3600) });
      const writer = await makeTrader(m, USDC(0.3));
      const buyer = await makeTrader(m, USDC(0.1));
      await send(rpc, writer.signer, [
        getWriteInstruction({ owner: writer.signer, market: m.market, position: writer.position, amount: 2n }),
      ], { label: "write" });
      await send(rpc, writer.signer, [
        getPlaceOrderInstruction({
          trader: writer.signer, orderBook: m.book, position: writer.position,
          side: Side.Sell, orderType: OrderType.Limit, amount: 1n, price: USDC(0.01), clientOrderId: 1n,
        }),
      ], { label: "place_sell" });
      await send(rpc, buyer.signer, [
        getPlaceOrderInstruction({
          trader: buyer.signer, orderBook: m.book, position: buyer.position,
          side: Side.Buy, orderType: OrderType.Limit, amount: 1n, price: USDC(0.01), clientOrderId: 1n,
        }),
      ], { label: "place_buy" });
      await send(rpc, payer, [
        getMatchOrderInstruction({ cranker: payer, orderBook: m.book, bidPosition: buyer.position, askPosition: writer.position }),
      ], { label: "match_order" });
      // short_size 2, committed 1 → sellable 1; closing 2 must fail.
      const { code } = await simulateErr(rpc, writer.signer, [
        getCloseWriteInstruction({ owner: writer.signer, market: m.market, position: writer.position, amount: 2n }),
      ]);
      expect(code).to.eq(errCode("ShortCommitted"));
    });

    it("fee_bps>0 accrues protocol fees on a fill; admin claims them", async () => {
      const m = await makeMarket({ strike: USDC(0.05), expiry: BigInt(nowSec() + 24 * 3600), feeBps: 100 });
      const writer = await makeTrader(m, USDC(0.3));
      const buyer = await makeTrader(m, USDC(0.5));
      const price = USDC(0.1);
      await send(rpc, writer.signer, [
        getWriteInstruction({ owner: writer.signer, market: m.market, position: writer.position, amount: 1n }),
      ], { label: "write" });
      await send(rpc, writer.signer, [
        getPlaceOrderInstruction({
          trader: writer.signer, orderBook: m.book, position: writer.position,
          side: Side.Sell, orderType: OrderType.Limit, amount: 1n, price, clientOrderId: 1n,
        }),
      ], { label: "place_sell" });
      await send(rpc, buyer.signer, [
        getPlaceOrderInstruction({
          trader: buyer.signer, orderBook: m.book, position: buyer.position,
          side: Side.Buy, orderType: OrderType.Limit, amount: 1n, price, clientOrderId: 1n,
        }),
      ], { label: "place_buy" });
      await send(rpc, payer, [
        getMatchOrderInstruction({ cranker: payer, orderBook: m.book, bidPosition: buyer.position, askPosition: writer.position }),
      ], { label: "match_order" });

      const book = await g(() => fetchOrderBook(rpc, m.book));
      const fee = (price * 100n) / 10_000n; // 1% of premium
      expect(book.data.protocolFees).to.eq(fee);

      const adminAta = await ataFor(payer.address, mint);
      const before = await tokenBalance(rpc, adminAta);
      await send(rpc, payer, [
        getClaimFeesInstruction({ admin: payer, market: m.market, orderBook: m.book, collateralMint: mint, adminToken: adminAta, vault: m.vault }),
      ], { label: "claim_fees" });
      const after = await tokenBalance(rpc, adminAta);
      expect(after - before).to.eq(fee);
      const book2 = await g(() => fetchOrderBook(rpc, m.book));
      expect(book2.data.protocolFees).to.eq(0n);
    });
  });

  describe("ER-margin milestone (cadence / scheduler / portfolio)", () => {
    it("set_commit_policy stores the cadence config", async () => {
      const m = await makeMarket({ strike: USDC(0.05), expiry: BigInt(nowSec() + 24 * 3600) });
      await send(rpc, payer, [
        getSetCommitPolicyInstruction({
          admin: payer, market: m.market, orderBook: m.book,
          maxFillsBeforeCommit: 4, commitIntervalSecs: 8n, maxTurnoverBeforeCommit: USDC(5),
        }),
      ], { label: "set_commit_policy" });
      const book = await g(() => fetchOrderBook(rpc, m.book));
      expect(book.data.maxFillsBeforeCommit).to.eq(4);
      expect(book.data.commitIntervalSecs).to.eq(8n);
      expect(book.data.maxTurnoverBeforeCommit).to.eq(USDC(5));
    });

    it("crank_tick samples on schedule, then NothingDue until the interval elapses", async () => {
      const m = await makeMarket({ strike: USDC(0.05), expiry: BigInt(nowSec() + 24 * 3600) });
      const scheduler = await schedulerPda(m.market);
      const mark = await markPda(m.market);
      await send(rpc, payer, [
        getInitializeSchedulerInstruction({ admin: payer, market: m.market, scheduler }),
        getInitializeMarkInstruction({ admin: payer, market: m.market, mark }),
      ], { label: "init_scheduler+mark" });
      // Large interval so the immediate second tick is deterministically not due.
      await send(rpc, payer, [
        getSetScheduleInstruction({
          admin: payer, market: m.market, scheduler,
          oracleIntervalSecs: 3600n, greeksIntervalSecs: 0n,
        }),
      ], { label: "set_schedule" });
      await send(rpc, payer, [
        getCrankTickInstruction({
          cranker: payer, market: m.market, scheduler, oracle: PYTH_SOL_USD,
          observations: m.observations, mark, ivBps: 0,
        }),
      ], { label: "crank_tick" });
      const s = await g(() => fetchScheduler(rpc, scheduler));
      expect(s.data.lastOracleTs > 0n).to.eq(true);

      const { code } = await simulateErr(rpc, payer, [
        getCrankTickInstruction({
          cranker: payer, market: m.market, scheduler, oracle: PYTH_SOL_USD,
          observations: m.observations, mark, ivBps: 0,
        }),
      ]);
      expect(code).to.eq(errCode("NothingDue"));
    });

    it("portfolio margin nets greeks across a series into one requirement", async () => {
      const expiry = BigInt(nowSec() + 31_536_000);
      const m = await makeMarket({ strike: USDC(1), expiry, kind: OptionKind.Call });
      const mark = await markPda(m.market);
      await send(rpc, payer, [
        getInitializeMarkInstruction({ admin: payer, market: m.market, mark }),
      ], { label: "init_mark" });
      await send(rpc, payer, [
        getUpdateGreeksInstruction({ cranker: payer, market: m.market, mark, spot: USDC(1), ivBps: 2000 }),
      ], { label: "update_greeks" });

      const trader = await makeTrader(m, USDC(2));
      await send(rpc, trader.signer, [
        getWriteInstruction({ owner: trader.signer, market: m.market, position: trader.position, amount: 2n }),
      ], { label: "write" });

      const portfolio = await portfolioPda(trader.signer.address, NATIVE_MINT);
      // The owner pays Portfolio rent in init_portfolio, but makeTrader funds
      // traders only for Position rent + a thin fee buffer, so top up first.
      const portfolioRent = await rpc
        .getMinimumBalanceForRentExemption(PORTFOLIO_ACCOUNT_SPACE)
        .send();
      await send(rpc, payer, [
        getTransferSolInstruction({ source: payer, destination: trader.signer.address, amount: portfolioRent }),
        getInitializePortfolioInstruction({ owner: trader.signer, portfolio, underlying: NATIVE_MINT }),
      ], { label: "init_portfolio" });
      spawnedPortfolios.push({ owner: trader.signer, portfolio });

      const base = getUpdatePortfolioMarginInstruction({ cranker: payer, portfolio });
      const triple = [
        { address: trader.position, role: AccountRole.READONLY },
        { address: m.market, role: AccountRole.READONLY },
        { address: mark, role: AccountRole.READONLY },
      ];
      const ix = { ...base, accounts: [...base.accounts, ...triple] } as IInstruction;
      await send(rpc, payer, [ix], { label: "update_portfolio_margin" });

      const pf = await g(() => fetchPortfolio(rpc, portfolio));
      expect(pf.data.legs).to.eq(1);
      expect(pf.data.netDelta !== 0n).to.eq(true); // short call → nonzero net delta
      expect(pf.data.maintenance > 0n).to.eq(true);
    });

    it("a fill remargins a leveraged short against the fresh mark", async () => {
      const expiry = BigInt(nowSec() + 31_536_000);
      const m = await makeMarket({ strike: USDC(1), expiry, kind: OptionKind.Call });
      const mark = await markPda(m.market);
      await send(rpc, payer, [
        getInitializeMarkInstruction({ admin: payer, market: m.market, mark }),
      ], { label: "init_mark" });
      await send(rpc, payer, [
        getUpdateGreeksInstruction({ cranker: payer, market: m.market, mark, spot: USDC(1), ivBps: 2000 }),
      ], { label: "update_greeks" });

      const writer = await makeTrader(m, USDC(2));
      await send(rpc, writer.signer, [
        getWriteMarginInstruction({ owner: writer.signer, market: m.market, mark, position: writer.position, amount: 1n }),
      ], { label: "write_margin" });
      const before = await g(() => fetchPosition(rpc, writer.position));

      // Mark moves up → maintenance rises, but locked is stale until the next fill.
      await send(rpc, payer, [
        getUpdateGreeksInstruction({ cranker: payer, market: m.market, mark, spot: USDC(1.5), ivBps: 2000 }),
      ], { label: "update_greeks_up" });

      await send(rpc, writer.signer, [
        getPlaceOrderInstruction({
          trader: writer.signer, orderBook: m.book, position: writer.position,
          side: Side.Sell, orderType: OrderType.Limit, amount: 1n, price: USDC(0.01), clientOrderId: 1n,
        }),
      ], { label: "place_sell" });
      const buyer = await makeTrader(m, USDC(0.5));
      await send(rpc, buyer.signer, [
        getPlaceOrderInstruction({
          trader: buyer.signer, orderBook: m.book, position: buyer.position,
          side: Side.Buy, orderType: OrderType.Limit, amount: 1n, price: USDC(0.01), clientOrderId: 1n,
        }),
      ], { label: "place_buy" });
      await send(rpc, payer, [
        getMatchOrderInstruction({
          cranker: payer, orderBook: m.book,
          bidPosition: buyer.position, askPosition: writer.position,
          market: m.market, mark, // opt-in real-time remargin
        }),
      ], { label: "match_remargin" });

      const after = await g(() => fetchPosition(rpc, writer.position));
      expect(
        after.data.locked > before.data.locked,
        `before=${before.data.locked} after=${after.data.locked}`
      ).to.eq(true);
    });
  });
});
