// Live integration-test helpers for CLEAVE (real devnet program + MagicBlock ER).
// State-changing flows are sent for real; negative cases use simulateTransaction.

import { readFileSync } from "node:fs";
import { homedir } from "node:os";
import { join } from "node:path";

import {
  type Address,
  type IInstruction,
  type Rpc,
  type SolanaRpcApi,
  type TransactionSigner,
  address,
  appendTransactionMessageInstructions,
  createKeyPairSignerFromBytes,
  createSolanaRpc,
  createSolanaRpcSubscriptions,
  createTransactionMessage,
  generateKeyPairSigner,
  getAddressEncoder,
  getBase64EncodedWireTransaction,
  getProgramDerivedAddress,
  getSignatureFromTransaction,
  pipe,
  sendAndConfirmTransactionFactory,
  setTransactionMessageFeePayerSigner,
  setTransactionMessageLifetimeUsingBlockhash,
  signTransactionMessageWithSigners,
} from "@solana/kit";
import { getTransferSolInstruction } from "@solana-program/system";
import {
  TOKEN_PROGRAM_ADDRESS,
  findAssociatedTokenPda,
  getCreateAssociatedTokenIdempotentInstruction,
  getTransferInstruction,
} from "@solana-program/token";
import { CLEAVE_PROGRAM_ADDRESS } from "@cleave/sdk-ts";

// ---------- Endpoints / well-known addresses ----------

export const BASE_RPC_URL =
  process.env.CLEAVE_BASE_RPC ?? "https://api.devnet.solana.com";
export const ER_RPC_URL =
  process.env.CLEAVE_ER_RPC ?? "https://devnet.magicblock.app/";

// Websocket endpoints for fast (subscription-based) confirmation. Derived from
// the HTTP URLs unless overridden (Helius shares host+api-key across http/ws).
const toWs = (u: string) => u.replace(/^http/, "ws");
export const BASE_WS_URL = process.env.CLEAVE_BASE_WS ?? toWs(BASE_RPC_URL);
export const ER_WS_URL = process.env.CLEAVE_ER_WS ?? toWs(ER_RPC_URL);

export const PROGRAM = CLEAVE_PROGRAM_ADDRESS;
export const NATIVE_MINT = address(
  "So11111111111111111111111111111111111111112"
);
// Canonical devnet USDC (v1 collateral mint). We don't hold mint authority, so
// test traders are funded by transferring from the payer's USDC balance.
export const DEVNET_USDC = address(
  "4zMMC9srt5Ri5X14GAgXhaHii3GnPAEERYPJgZJDncDU"
);
export const PYTH_SOL_USD = address(
  "7UVimffxr9ow1uXYxsr4LHAcV58mLzhmwaeKvJ1pjLiE"
);
export const PYTH_FEED_ID_HEX =
  "ef0d8b6fda2ceba41da15d4095d1da392a0d2f8ed0c6c7bc0f4cfac8c280b56d";
export const DELEGATION_PROGRAM = address(
  "DELeGGvXpWV2fqJUhqcF5ZSYMS4JTLjteaAMARRSaeSh"
);

export function feedIdBytes(): Uint8Array {
  const out = new Uint8Array(32);
  for (let i = 0; i < 32; i++) {
    out[i] = parseInt(PYTH_FEED_ID_HEX.slice(i * 2, i * 2 + 2), 16);
  }
  return out;
}

// ---------- Anchor error code map ----------

// Anchor custom errors = 6000 + index, in CleaveError declaration order.
// Kept in sync by hand; idl-build doesn't emit the errors array for this program.
const ERR_ORDER = [
  "Unauthorized",
  "MarketPaused",
  "MarketExpired",
  "MarketNotExpired",
  "AlreadySettled",
  "NotSettled",
  "InsufficientCollateral",
  "CapExceeded",
  "OrderBookDelegated",
  "OrderBookNotDelegated",
  "OracleTooStale",
  "OracleConfidenceTooLow",
  "WrongCollateralMint",
  "ZeroAmount",
  "ZeroPrice",
  "InvalidStrike",
  "InvalidContractSize",
  "InvalidExpiry",
  "BookFull",
  "OrderNotFound",
  "NotOrderOwner",
  "InsufficientShortCapacity",
  "ShortCommitted",
  "MathOverflow",
  "InvalidOracleOwner",
  "WrongOracleFeed",
  "PositionMismatch",
  "InvalidFeeBps",
  "NotLiquidatable",
  "CommitLagExceeded",
  "NoLiquidity",
  "SlippageExceeded",
  "MissingMakerAccount",
  "SelfTrade",
  "InvalidOrderType",
  "NothingDue",
] as const;
const ERR_BY_NAME: Record<string, number> = Object.fromEntries(
  ERR_ORDER.map((name, i) => [name, 6000 + i])
);

export function errCode(name: string): number {
  const c = ERR_BY_NAME[name];
  if (c === undefined) throw new Error(`unknown error name: ${name}`);
  return c;
}

// ---------- RPC throttle + retry ----------
// Set CLEAVE_RPC_GAP_MS=350 on the public devnet RPC to avoid 429s; transient errors retry with backoff.

const MIN_GAP_MS = Number(process.env.CLEAVE_RPC_GAP_MS ?? 0);
let gate: Promise<void> = Promise.resolve();

function isTransient(e: unknown): boolean {
  const m = String((e as any)?.message ?? e);
  return (
    m.includes("429") ||
    m.includes("Too Many Requests") ||
    m.includes("503") ||
    m.includes("502") ||
    m.includes("timeout") ||
    m.includes("fetch failed") ||
    m.includes("ECONNRESET")
  );
}

export async function rpcSend<T>(fn: () => Promise<T>): Promise<T> {
  const mine = gate.then(() => sleep(MIN_GAP_MS));
  gate = mine.catch(() => {});
  await mine;
  let delay = 600;
  let lastErr: unknown;
  for (let i = 0; i < 12; i++) {
    try {
      return await fn();
    } catch (e) {
      lastErr = e;
      if (!isTransient(e)) throw e;
      await sleep(delay);
      delay = Math.min(delay * 1.8, 12_000);
    }
  }
  throw lastErr;
}

// ---------- RPC + websocket-confirming clients ----------

type SendAndConfirm = ReturnType<typeof sendAndConfirmTransactionFactory>;
const companions = new WeakMap<Rpc<SolanaRpcApi>, SendAndConfirm>();

function makeRpc(httpUrl: string, wsUrl: string): Rpc<SolanaRpcApi> {
  const rpc = createSolanaRpc(httpUrl);
  try {
    const subs = createSolanaRpcSubscriptions(wsUrl);
    companions.set(rpc, sendAndConfirmTransactionFactory({ rpc, rpcSubscriptions: subs }));
  } catch {
    // No ws: send() falls back to polling.
  }
  return rpc;
}

export function baseRpc(): Rpc<SolanaRpcApi> {
  return makeRpc(BASE_RPC_URL, BASE_WS_URL);
}
export function erRpc(): Rpc<SolanaRpcApi> {
  return makeRpc(ER_RPC_URL, ER_WS_URL);
}

// ---------- Signers ----------

export async function loadPayer(): Promise<TransactionSigner> {
  const path = process.env.ANCHOR_WALLET ?? join(homedir(), ".config/solana/id.json");
  const bytes = Uint8Array.from(JSON.parse(readFileSync(path, "utf8")));
  return createKeyPairSignerFromBytes(bytes);
}

const enc = getAddressEncoder();

// ---------- Tx metrics (time + compute units) ----------

export type TxMetric = { label: string; ms: number; cu: number | null };
const metrics: TxMetric[] = [];
const REPORT = process.env.CLEAVE_QUIET !== "1";

export function resetMetrics(): void {
  metrics.length = 0;
}
export function metricsSummary(): { count: number; totalMs: number; totalCu: number } {
  return metrics.reduce(
    (a, m) => ({
      count: a.count + 1,
      totalMs: a.totalMs + m.ms,
      totalCu: a.totalCu + (m.cu ?? 0),
    }),
    { count: 0, totalMs: 0, totalCu: 0 }
  );
}
export function printMetricsSummary(title = "tx metrics"): void {
  const s = metricsSummary();
  const avg = s.count ? Math.round(s.totalMs / s.count) : 0;
  console.log(
    `\n  ── ${title}: ${s.count} txs · confirm avg ${avg}ms · total CU ${s.totalCu.toLocaleString("en-US")} ──`
  );
}

async function fetchCu(rpc: Rpc<SolanaRpcApi>, sig: string): Promise<number | null> {
  for (let i = 0; i < 4; i++) {
    try {
      const tx = await rpcSend(() =>
        rpc
          .getTransaction(sig as any, {
            commitment: "confirmed",
            maxSupportedTransactionVersion: 0,
            encoding: "json",
          })
          .send()
      );
      const cu = (tx as any)?.meta?.computeUnitsConsumed;
      if (cu != null) return Number(cu);
    } catch {
      /* retry */
    }
    await sleep(300);
  }
  return null;
}

// ---------- Send / confirm ----------

export async function send(
  rpc: Rpc<SolanaRpcApi>,
  feePayer: TransactionSigner,
  ixs: IInstruction[],
  opts: { skipPreflight?: boolean; label?: string } = {}
): Promise<string> {
  const { value: blockhash } = await rpcSend(() =>
    rpc.getLatestBlockhash({ commitment: "confirmed" }).send()
  );
  const msg = pipe(
    createTransactionMessage({ version: 0 }),
    (m) => setTransactionMessageFeePayerSigner(feePayer, m),
    (m) => setTransactionMessageLifetimeUsingBlockhash(blockhash, m),
    (m) => appendTransactionMessageInstructions(ixs, m)
  );
  const signed = await signTransactionMessageWithSigners(msg);
  const sig = getSignatureFromTransaction(signed);
  const sendAndConfirm = companions.get(rpc);

  const t0 = Date.now();
  try {
    if (sendAndConfirm) {
      await sendAndConfirm(signed as any, {
        commitment: "confirmed",
        skipPreflight: opts.skipPreflight ?? false,
      });
    } else {
      const wire = getBase64EncodedWireTransaction(signed);
      await rpcSend(() =>
        rpc
          .sendTransaction(wire, {
            encoding: "base64",
            skipPreflight: opts.skipPreflight ?? false,
            preflightCommitment: "confirmed",
          })
          .send()
      );
      await confirm(rpc, sig);
    }
  } catch (e) {
    const ctx = (e as any)?.context;
    const logs = ctx?.logs ?? ctx?.cause?.logs;
    throw new Error(
      `tx${opts.label ? ` (${opts.label})` : ""} failed: ${(e as any)?.message ?? e}\nlogs:\n${
        Array.isArray(logs) ? logs.join("\n") : "<none>"
      }`
    );
  }
  const ms = Date.now() - t0;
  const cu = await fetchCu(rpc, sig);
  metrics.push({ label: opts.label ?? "tx", ms, cu });
  if (REPORT && opts.label) {
    console.log(
      `      ↳ ${opts.label.padEnd(20)} ${String(ms).padStart(5)}ms  cu=${cu ?? "?"}`
    );
  }
  return sig;
}

export async function confirm(
  rpc: Rpc<SolanaRpcApi>,
  sig: string,
  timeoutMs = 60_000
): Promise<void> {
  const deadline = Date.now() + timeoutMs;
  let delay = 300;
  while (Date.now() < deadline) {
    const { value } = await rpcSend(() =>
      rpc.getSignatureStatuses([sig as any]).send()
    );
    const st = value[0];
    if (
      st?.confirmationStatus === "confirmed" ||
      st?.confirmationStatus === "finalized"
    ) {
      if (st.err) throw new Error(`tx ${sig} failed: ${JSON.stringify(st.err)}`);
      return;
    }
    await new Promise((r) => setTimeout(r, delay));
    delay = Math.min(delay * 1.4, 2000);
  }
  throw new Error(`tx ${sig} not confirmed within ${timeoutMs}ms`);
}

// Live simulate against the deployed program. Returns the anchor custom error
// code (>=6000) on failure, or null on success.
export async function simulateErr(
  rpc: Rpc<SolanaRpcApi>,
  feePayer: TransactionSigner,
  ixs: IInstruction[]
): Promise<{ code: number | null; logs: string[] }> {
  const { value: blockhash } = await rpcSend(() =>
    rpc.getLatestBlockhash({ commitment: "confirmed" }).send()
  );
  const msg = pipe(
    createTransactionMessage({ version: 0 }),
    (m) => setTransactionMessageFeePayerSigner(feePayer, m),
    (m) => setTransactionMessageLifetimeUsingBlockhash(blockhash, m),
    (m) => appendTransactionMessageInstructions(ixs, m)
  );
  const signed = await signTransactionMessageWithSigners(msg);
  const wire = getBase64EncodedWireTransaction(signed);
  const { value } = await rpcSend(() =>
    rpc
      .simulateTransaction(wire, {
        encoding: "base64",
        sigVerify: false,
        replaceRecentBlockhash: true,
        commitment: "confirmed",
      })
      .send()
  );
  const logs = (value.logs as string[] | null) ?? [];
  if (!value.err) return { code: null, logs };
  let code: number | null = null;
  for (const l of logs) {
    const m =
      l.match(/Error Number:\s*(\d+)/) ||
      l.match(/custom program error:\s*0x([0-9a-fA-F]+)/);
    if (m) {
      code = m[0].includes("0x") ? parseInt(m[1], 16) : parseInt(m[1], 10);
      break;
    }
  }
  if (code === null && typeof value.err === "object") {
    const e: any = value.err;
    const ce = e?.InstructionError?.[1]?.Custom;
    if (typeof ce === "number") code = ce;
  }
  return { code, logs };
}

// ---------- Funding / tokens ----------

// Position::SIZE in the program (account data incl. 8-byte discriminator);
// the trader pays this rent in init_position, so we fund tight.
export const POSITION_ACCOUNT_SPACE = 130n;

// Portfolio::SIZE in the program; the owner pays this rent in init_portfolio.
export const PORTFOLIO_ACCOUNT_SPACE = 141n;

let _positionRent: bigint | null = null;
export async function positionRentLamports(rpc: Rpc<SolanaRpcApi>): Promise<bigint> {
  if (_positionRent === null) {
    _positionRent = await rpc
      .getMinimumBalanceForRentExemption(POSITION_ACCOUNT_SPACE)
      .send();
  }
  return _positionRent;
}

export async function fundSigner(
  rpc: Rpc<SolanaRpcApi>,
  payer: TransactionSigner,
  sol: number
): Promise<TransactionSigner> {
  const kp = await generateKeyPairSigner();
  await send(rpc, payer, [
    getTransferSolInstruction({
      source: payer,
      destination: kp.address,
      amount: BigInt(Math.floor(sol * 1e9)),
    }),
  ], { label: "fund" });
  return kp;
}

export async function ataFor(owner: Address, mint: Address): Promise<Address> {
  const [ata] = await findAssociatedTokenPda({
    owner,
    mint,
    tokenProgram: TOKEN_PROGRAM_ADDRESS,
  });
  return ata;
}

// Creates `owner`'s ATA (idempotent) and transfers `amount` from the payer's
// token account; funds test traders with real devnet USDC (no mint authority).
export async function setupFunds(
  rpc: Rpc<SolanaRpcApi>,
  payer: TransactionSigner,
  owner: Address,
  mint: Address,
  amount: bigint
): Promise<Address> {
  const ata = await ataFor(owner, mint);
  const ixs: IInstruction[] = [
    getCreateAssociatedTokenIdempotentInstruction({
      payer,
      owner,
      mint,
      ata,
      tokenProgram: TOKEN_PROGRAM_ADDRESS,
    }),
  ];
  if (amount > 0n) {
    const source = await ataFor(payer.address, mint);
    ixs.push(
      getTransferInstruction({
        source,
        destination: ata,
        authority: payer,
        amount,
      })
    );
  }
  await send(rpc, payer, ixs, { label: "fund_usdc" });
  return ata;
}

export async function tokenBalance(
  rpc: Rpc<SolanaRpcApi>,
  ata: Address
): Promise<bigint> {
  const { value } = await rpcSend(() => rpc.getTokenAccountBalance(ata).send());
  return BigInt(value.amount);
}

// ---------- Encoders ----------

export function u64le(n: bigint | number): Uint8Array {
  const b = new Uint8Array(8);
  new DataView(b.buffer).setBigUint64(0, BigInt(n), true);
  return b;
}
export function i64le(n: bigint | number): Uint8Array {
  const b = new Uint8Array(8);
  new DataView(b.buffer).setBigInt64(0, BigInt(n), true);
  return b;
}

// ---------- PDAs ----------

export async function marketPda(
  underlying: Address,
  strike: bigint,
  expiry: bigint,
  kind: number
): Promise<Address> {
  const [pda] = await getProgramDerivedAddress({
    programAddress: PROGRAM,
    seeds: [
      new TextEncoder().encode("market"),
      enc.encode(underlying),
      u64le(strike),
      i64le(expiry),
      new Uint8Array([kind]),
    ],
  });
  return pda;
}
export async function pdaFromMarket(prefix: string, market: Address): Promise<Address> {
  const [pda] = await getProgramDerivedAddress({
    programAddress: PROGRAM,
    seeds: [new TextEncoder().encode(prefix), enc.encode(market)],
  });
  return pda;
}
export async function vaultPda(market: Address): Promise<Address> {
  return pdaFromMarket("vault", market);
}
export async function bookPda(market: Address): Promise<Address> {
  return pdaFromMarket("book", market);
}
export async function settlementPda(market: Address): Promise<Address> {
  return pdaFromMarket("settlement", market);
}
export async function oraclePda(market: Address): Promise<Address> {
  return pdaFromMarket("oracle", market);
}
export async function markPda(market: Address): Promise<Address> {
  return pdaFromMarket("mark", market);
}
export async function insurancePda(market: Address): Promise<Address> {
  return pdaFromMarket("insurance", market);
}
export async function schedulerPda(market: Address): Promise<Address> {
  return pdaFromMarket("scheduler", market);
}
export async function portfolioPda(owner: Address, underlying: Address): Promise<Address> {
  const [pda] = await getProgramDerivedAddress({
    programAddress: PROGRAM,
    seeds: [new TextEncoder().encode("portfolio"), enc.encode(owner), enc.encode(underlying)],
  });
  return pda;
}
export async function positionPda(market: Address, owner: Address): Promise<Address> {
  const [pda] = await getProgramDerivedAddress({
    programAddress: PROGRAM,
    seeds: [new TextEncoder().encode("position"), enc.encode(market), enc.encode(owner)],
  });
  return pda;
}

// ---------- MagicBlock delegation ----------

export const MAGIC_PROGRAM = address("Magic11111111111111111111111111111111111111");
export const MAGIC_CONTEXT = address("MagicContext1111111111111111111111111111111");

export async function delegationAccounts(delegated: Address): Promise<{
  buffer: Address;
  record: Address;
  metadata: Address;
}> {
  const [buffer] = await getProgramDerivedAddress({
    programAddress: PROGRAM, // buffer lives under the owner program
    seeds: [new TextEncoder().encode("buffer"), enc.encode(delegated)],
  });
  const [record] = await getProgramDerivedAddress({
    programAddress: DELEGATION_PROGRAM,
    seeds: [new TextEncoder().encode("delegation"), enc.encode(delegated)],
  });
  const [metadata] = await getProgramDerivedAddress({
    programAddress: DELEGATION_PROGRAM,
    seeds: [new TextEncoder().encode("delegation-metadata"), enc.encode(delegated)],
  });
  return { buffer, record, metadata };
}

export async function ownerOf(
  rpc: Rpc<SolanaRpcApi>,
  acct: Address
): Promise<string | null> {
  const { value } = await rpcSend(() =>
    rpc.getAccountInfo(acct, { encoding: "base64" }).send()
  );
  return value ? (value.owner as string) : null;
}

// Probe whether an account has been initialized. Used by the test-suite
// reclaim hooks to skip close_* calls for PDAs that were never created.
export async function accountExists(
  rpc: Rpc<SolanaRpcApi>,
  acct: Address
): Promise<boolean> {
  const { value } = await rpcSend(() =>
    rpc.getAccountInfo(acct, { encoding: "base64" }).send()
  );
  return value !== null;
}

// Lamports balance of an account, or 0 if it doesn't exist. Used by the
// reclaim hooks to report how much rent was actually recovered.
export async function lamportsOf(
  rpc: Rpc<SolanaRpcApi>,
  acct: Address
): Promise<bigint> {
  const { value } = await rpcSend(() => rpc.getBalance(acct).send());
  return BigInt(value);
}

export async function waitForOwner(
  rpc: Rpc<SolanaRpcApi>,
  acct: Address,
  expected: string,
  timeoutMs = 45_000
): Promise<void> {
  const deadline = Date.now() + timeoutMs;
  while (Date.now() < deadline) {
    if ((await ownerOf(rpc, acct)) === expected) return;
    await sleep(2000);
  }
  throw new Error(`account ${acct} did not reach owner ${expected} in time`);
}

// ---------- Pyth ----------

export type PythPrice = {
  priceRaw: bigint;
  expo: number;
  publishTime: bigint;
  markMicro: bigint; // final_mark in micro-USDC (6dp), matching the program
};

export async function readPyth(rpc: Rpc<SolanaRpcApi>): Promise<PythPrice> {
  const { value } = await rpcSend(() =>
    rpc.getAccountInfo(PYTH_SOL_USD, { encoding: "base64" }).send()
  );
  if (!value) throw new Error("pyth account not found");
  const d = Buffer.from((value.data as [string, string])[0], "base64");
  let o = 8 + 32; // disc + write_authority
  const tag = d[o];
  o += 1;
  if (tag === 0) o += 1; // VerificationLevel::Partial { num_signatures }
  o += 32; // feed_id
  const priceRaw = d.readBigInt64LE(o);
  o += 8;
  o += 8; // conf
  const expo = d.readInt32LE(o);
  o += 4;
  const publishTime = d.readBigInt64LE(o);
  const target = 6 + expo;
  const markMicro =
    target >= 0
      ? priceRaw * 10n ** BigInt(target)
      : priceRaw / 10n ** BigInt(-target);
  return { priceRaw, expo, publishTime, markMicro };
}

export function nowSec(): number {
  return Math.floor(Date.now() / 1000);
}
export const sleep = (ms: number) => new Promise((r) => setTimeout(r, ms));
