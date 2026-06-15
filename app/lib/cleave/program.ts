/**
 * CLEAVE program addresses, PDA derivations, and asset-bytes helpers.
 * The only client-side seed mirror; MUST track any program-side seed change.
 */

import {
  type Address,
  address,
  getAddressEncoder,
  getProgramDerivedAddress,
} from "@solana/kit";

export { CLEAVE_PROGRAM_ADDRESS } from "@cleave/sdk-ts";
import { CLEAVE_PROGRAM_ADDRESS } from "@cleave/sdk-ts";

// ---------- Seeds (mirror programs/cleave/src/*.rs) ----------

const MARKET_SEED = new TextEncoder().encode("market");
const ORDER_BOOK_SEED = new TextEncoder().encode("order_book");
const TRADER_ACCOUNT_SEED = new TextEncoder().encode("trader_account");
const MM_REGISTRY_SEED = new TextEncoder().encode("mm_registry");
const SETTLEMENT_SEED = new TextEncoder().encode("settlement");

// ---------- Current-program seeds (mirror backend/SPEC.md) ----------
// Legacy seeds above are kept for existing importers; new code uses these.
export const BOOK_SEED = new TextEncoder().encode("book");
export const POSITION_SEED = new TextEncoder().encode("position");
export const VAULT_SEED = new TextEncoder().encode("vault");
export const LEDGER_SEED = new TextEncoder().encode("ledger");
export const PLATFORM_SEED = new TextEncoder().encode("platform");
export const PLATFORM_VAULT_SEED = new TextEncoder().encode("pvault");

// ---------- Constants ----------

export const MAX_STRIKES = 8;
export const MAX_MM_ENTRIES = 32;

// ---------- Asset helper ----------

/** Pad/truncate `s` to exactly 8 bytes (`Market.asset: [u8;8]`); ASCII-space pad keeps it log-readable. */
export function assetBytes(s: string): Uint8Array {
  const out = new Uint8Array(8).fill(0x20);
  const enc = new TextEncoder().encode(s);
  for (let i = 0; i < Math.min(enc.length, 8); i++) {
    out[i] = enc[i]!;
  }
  return out;
}

// ---------- expiry seed ----------

/** Little-endian i64 encoding to match `expiry_unix_ts.to_le_bytes()`. */
function expiryToLeBytes(expiry: bigint): Uint8Array {
  const buf = new Uint8Array(8);
  const view = new DataView(buf.buffer);
  view.setBigInt64(0, expiry, /* littleEndian */ true);
  return buf;
}

/** Little-endian u64 encoding to match a Rust `u64::to_le_bytes()`. */
function u64ToLeBytes(value: bigint): Uint8Array {
  const buf = new Uint8Array(8);
  const view = new DataView(buf.buffer);
  view.setBigUint64(0, value, /* littleEndian */ true);
  return buf;
}

// ---------- PDAs ----------

export async function findMarketPda(
  asset: Uint8Array,
  expiry: bigint,
  programAddress: Address = CLEAVE_PROGRAM_ADDRESS
): Promise<readonly [Address, number]> {
  const { 0: pda, 1: bump } = await getProgramDerivedAddress({
    programAddress,
    seeds: [MARKET_SEED, asset, expiryToLeBytes(expiry)],
  });
  return [pda, bump] as const;
}

export async function findOrderBookPda(
  market: Address,
  strikeIndex: number,
  programAddress: Address = CLEAVE_PROGRAM_ADDRESS
): Promise<readonly [Address, number]> {
  const { 0: pda, 1: bump } = await getProgramDerivedAddress({
    programAddress,
    seeds: [
      ORDER_BOOK_SEED,
      getAddressEncoder().encode(market),
      new Uint8Array([strikeIndex]),
    ],
  });
  return [pda, bump] as const;
}

export async function findTraderAccountPda(
  market: Address,
  trader: Address,
  programAddress: Address = CLEAVE_PROGRAM_ADDRESS
): Promise<readonly [Address, number]> {
  const { 0: pda, 1: bump } = await getProgramDerivedAddress({
    programAddress,
    seeds: [
      TRADER_ACCOUNT_SEED,
      getAddressEncoder().encode(market),
      getAddressEncoder().encode(trader),
    ],
  });
  return [pda, bump] as const;
}

export async function findMmRegistryPda(
  market: Address,
  programAddress: Address = CLEAVE_PROGRAM_ADDRESS
): Promise<readonly [Address, number]> {
  const { 0: pda, 1: bump } = await getProgramDerivedAddress({
    programAddress,
    seeds: [MM_REGISTRY_SEED, getAddressEncoder().encode(market)],
  });
  return [pda, bump] as const;
}

export async function findSettlementPda(
  market: Address,
  programAddress: Address = CLEAVE_PROGRAM_ADDRESS
): Promise<readonly [Address, number]> {
  const { 0: pda, 1: bump } = await getProgramDerivedAddress({
    programAddress,
    seeds: [SETTLEMENT_SEED, getAddressEncoder().encode(market)],
  });
  return [pda, bump] as const;
}

// ---------- Current-program PDAs (mirror backend/SPEC.md) ----------

/** Wrapped-SOL mint, used as the default underlying. Configurable via env. */
export const UNDERLYING_SOL: Address = address(
  process.env.NEXT_PUBLIC_CLEAVE_UNDERLYING ??
    "So11111111111111111111111111111111111111112"
);

/**
 * Market PDA for the live program:
 * `["market", underlying, strike_micro_u64_le, expiry_i64_le, [kind]]`.
 */
export async function findMarketPdaCurrent(
  underlying: Address,
  strikeMicro: bigint,
  expiry: bigint,
  kind: 0 | 1,
  programAddress: Address = CLEAVE_PROGRAM_ADDRESS
): Promise<readonly [Address, number]> {
  const { 0: pda, 1: bump } = await getProgramDerivedAddress({
    programAddress,
    seeds: [
      MARKET_SEED,
      getAddressEncoder().encode(underlying),
      u64ToLeBytes(strikeMicro),
      expiryToLeBytes(expiry),
      new Uint8Array([kind]),
    ],
  });
  return [pda, bump] as const;
}

/** Order-book PDA: `["book", market]`. */
export async function findBookPda(
  market: Address,
  programAddress: Address = CLEAVE_PROGRAM_ADDRESS
): Promise<readonly [Address, number]> {
  const { 0: pda, 1: bump } = await getProgramDerivedAddress({
    programAddress,
    seeds: [BOOK_SEED, getAddressEncoder().encode(market)],
  });
  return [pda, bump] as const;
}

/** Position PDA: `["position", market, owner]`. */
export async function findPositionPda(
  market: Address,
  owner: Address,
  programAddress: Address = CLEAVE_PROGRAM_ADDRESS
): Promise<readonly [Address, number]> {
  const { 0: pda, 1: bump } = await getProgramDerivedAddress({
    programAddress,
    seeds: [
      POSITION_SEED,
      getAddressEncoder().encode(market),
      getAddressEncoder().encode(owner),
    ],
  });
  return [pda, bump] as const;
}

// ---------- Cross-market custody PDAs (mirror constants.rs) ----------

/** Platform config PDA: `["platform", collateral_mint]`. */
export async function findPlatformPda(
  collateralMint: Address,
  programAddress: Address = CLEAVE_PROGRAM_ADDRESS
): Promise<readonly [Address, number]> {
  const { 0: pda, 1: bump } = await getProgramDerivedAddress({
    programAddress,
    seeds: [PLATFORM_SEED, getAddressEncoder().encode(collateralMint)],
  });
  return [pda, bump] as const;
}

/** Platform vault token account PDA: `["pvault", collateral_mint]`. */
export async function findPlatformVaultPda(
  collateralMint: Address,
  programAddress: Address = CLEAVE_PROGRAM_ADDRESS
): Promise<readonly [Address, number]> {
  const { 0: pda, 1: bump } = await getProgramDerivedAddress({
    programAddress,
    seeds: [PLATFORM_VAULT_SEED, getAddressEncoder().encode(collateralMint)],
  });
  return [pda, bump] as const;
}

/** User ledger PDA: `["ledger", collateral_mint, owner]`. */
export async function findLedgerPda(
  collateralMint: Address,
  owner: Address,
  programAddress: Address = CLEAVE_PROGRAM_ADDRESS
): Promise<readonly [Address, number]> {
  const { 0: pda, 1: bump } = await getProgramDerivedAddress({
    programAddress,
    seeds: [
      LEDGER_SEED,
      getAddressEncoder().encode(collateralMint),
      getAddressEncoder().encode(owner),
    ],
  });
  return [pda, bump] as const;
}

// ---------- Vault / Mark PDAs ----------

const MARK_SEED = new TextEncoder().encode("mark");

/** Vault PDA: `["vault", market]`, the market's collateral token account. */
export async function findVaultPda(
  market: Address,
  programAddress: Address = CLEAVE_PROGRAM_ADDRESS
): Promise<readonly [Address, number]> {
  const { 0: pda, 1: bump } = await getProgramDerivedAddress({
    programAddress,
    seeds: [VAULT_SEED, getAddressEncoder().encode(market)],
  });
  return [pda, bump] as const;
}

/** Mark PDA: `["mark", market]`, mark price + greeks state. */
export async function findMarkPda(
  market: Address,
  programAddress: Address = CLEAVE_PROGRAM_ADDRESS
): Promise<readonly [Address, number]> {
  const { 0: pda, 1: bump } = await getProgramDerivedAddress({
    programAddress,
    seeds: [MARK_SEED, getAddressEncoder().encode(market)],
  });
  return [pda, bump] as const;
}

// ---------- MagicBlock delegation PDAs (mirror core/src/pda.rs) ----------

export const DELEGATION_PROGRAM: Address = address(
  process.env.NEXT_PUBLIC_CLEAVE_DELEGATION_PROGRAM_ID ??
    "DELeGGvXpWV2fqJUhqcF5ZSYMS4JTLjteaAMARRSaeSh"
);

/** The three accounts `delegate_*` instructions need for `delegated`. */
export async function findDelegationAccounts(delegated: Address): Promise<{
  buffer: Address;
  record: Address;
  metadata: Address;
}> {
  const enc = getAddressEncoder().encode(delegated);
  const [{ 0: buffer }, { 0: record }, { 0: metadata }] = await Promise.all([
    getProgramDerivedAddress({
      programAddress: CLEAVE_PROGRAM_ADDRESS,
      seeds: [new TextEncoder().encode("buffer"), enc],
    }),
    getProgramDerivedAddress({
      programAddress: DELEGATION_PROGRAM,
      seeds: [new TextEncoder().encode("delegation"), enc],
    }),
    getProgramDerivedAddress({
      programAddress: DELEGATION_PROGRAM,
      seeds: [new TextEncoder().encode("delegation-metadata"), enc],
    }),
  ]);
  return { buffer, record, metadata };
}

// ---------- SPL token helpers ----------

export const TOKEN_PROGRAM: Address = address(
  "TokenkegQfeZyiNwAJbNbGKPFXCWuBvf9Ss623VQ5DA"
);
const ATA_PROGRAM: Address = address(
  "ATokenGPvbdGVxr1b2hvZbsiqW5xWH25efTNsLJA8knL"
);

/** Associated token account: `[owner, token_program, mint]` under the ATA program. */
export async function findAtaPda(
  owner: Address,
  mint: Address
): Promise<Address> {
  const enc = getAddressEncoder();
  const { 0: pda } = await getProgramDerivedAddress({
    programAddress: ATA_PROGRAM,
    seeds: [enc.encode(owner), enc.encode(TOKEN_PROGRAM), enc.encode(mint)],
  });
  return pda;
}
