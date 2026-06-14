import { NextResponse } from "next/server";
import fs from "node:fs";
import { Connection, Keypair, PublicKey } from "@solana/web3.js";
import {
  getOrCreateAssociatedTokenAccount,
  mintTo,
} from "@solana/spl-token";
import { Pool } from "pg";

/**
 * Devnet USDC-Dev faucet: mints test collateral to any wallet so testers can
 * onboard and trade without hunting external faucets. The mint authority
 * keypair stays server-side (FAUCET_KEYPAIR, defaults to the admin key).
 *
 * POST { wallet: string } -> { signature, amount, ata }
 *
 * Devnet-only by construction: it mints OUR test token (NEXT_PUBLIC_QUOTE_MINT)
 * whose authority is a throwaway devnet key. Light per-wallet rate limit so a
 * stuck button can't spam the RPC.
 */

const AMOUNT_UI = 5_000; // USDC-Dev per claim
const DECIMALS = 6n;

// One claim per wallet, ever - persisted in the backend's Postgres so it
// survives restarts. The PRIMARY KEY makes double-claims impossible even
// under concurrent requests.
let pool: Pool | null = null;
let tableReady = false;
async function claims(): Promise<Pool> {
  if (!pool) {
    // 127.0.0.1, not localhost: Node prefers ::1 and Docker publishes IPv4.
    const connectionString =
      process.env.FAUCET_DATABASE_URL ??
      "postgres://cleave:cleave@127.0.0.1:5433/cleave";
    // Managed Postgres (e.g. Supabase pooler) requires SSL; local docker does not.
    const isLocal = /@(127\.0\.0\.1|localhost)[:/]/.test(connectionString);
    pool = new Pool({
      connectionString,
      max: 2,
      ssl: isLocal ? undefined : { rejectUnauthorized: false },
    });
  }
  if (!tableReady) {
    await pool.query(
      "CREATE TABLE IF NOT EXISTS faucet_claims (wallet TEXT PRIMARY KEY, ts BIGINT NOT NULL)"
    );
    tableReady = true;
  }
  return pool;
}

function faucetKeypair(): Keypair {
  // Accept either an inline secret key (the JSON byte array, i.e. the contents
  // of id.json) for hosts without a filesystem (Vercel), or a path to a keyfile
  // for local dev. Default to the admin key path when unset.
  const raw = (process.env.FAUCET_KEYPAIR ?? "~/.config/solana/id.json").trim();
  const json = raw.startsWith("[")
    ? raw
    : fs.readFileSync(raw.replace(/^~/, process.env.HOME ?? ""), "utf8");
  return Keypair.fromSecretKey(Uint8Array.from(JSON.parse(json)));
}

export const runtime = "nodejs";

export async function POST(req: Request) {
  let wallet: PublicKey;
  try {
    const body = (await req.json()) as { wallet?: string };
    wallet = new PublicKey(body.wallet ?? "");
  } catch {
    return NextResponse.json({ error: "invalid wallet" }, { status: 400 });
  }

  const key = wallet.toBase58();
  const mintAddr = process.env.NEXT_PUBLIC_QUOTE_MINT;
  if (!mintAddr) {
    return NextResponse.json({ error: "faucet not configured" }, { status: 500 });
  }

  // Claim the slot BEFORE minting - the primary key wins any race; if the
  // mint then fails we release the slot so the user can retry.
  let db: Pool;
  try {
    db = await claims();
    const ins = await db.query(
      "INSERT INTO faucet_claims (wallet, ts) VALUES ($1, $2) ON CONFLICT (wallet) DO NOTHING",
      [key, Date.now()]
    );
    if (ins.rowCount === 0) {
      return NextResponse.json(
        { error: "this wallet has already claimed the faucet" },
        { status: 429 }
      );
    }
  } catch (e) {
    const detail =
      e instanceof Error
        ? `${e.name}: ${e.message || String(e)} ${(e as { code?: string }).code ?? ""}`
        : String(e);
    console.error("faucet db error:", e);
    return NextResponse.json(
      { error: `faucet database error - ${detail}` },
      { status: 503 }
    );
  }

  try {
    const authority = faucetKeypair();
    const conn = new Connection(
      process.env.NEXT_PUBLIC_BASE_RPC_URL ?? "https://api.devnet.solana.com",
      "confirmed"
    );
    const mint = new PublicKey(mintAddr);
    const ata = await getOrCreateAssociatedTokenAccount(conn, authority, mint, wallet);
    const signature = await mintTo(
      conn,
      authority,
      mint,
      ata.address,
      authority,
      BigInt(AMOUNT_UI) * 10n ** DECIMALS
    );
    return NextResponse.json({
      signature,
      amount: AMOUNT_UI,
      ata: ata.address.toBase58(),
    });
  } catch (e) {
    await db
      .query("DELETE FROM faucet_claims WHERE wallet = $1", [key])
      .catch(() => {});
    return NextResponse.json(
      { error: e instanceof Error ? e.message : "mint failed" },
      { status: 500 }
    );
  }
}
