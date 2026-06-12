import { NextResponse } from "next/server";
import { getAddressEncoder, type Address } from "@solana/kit";

import {
  ADMIN_COOKIE,
  SESSION_MAX_AGE_SECS,
  adminWallets,
  mintSession,
} from "@/lib/admin-session";

/**
 * Admin login: POST {wallet, message, signature(base64)}.
 *
 * The wallet must PROVE key ownership - `message` is signed client-side by
 * the wallet (ed25519, verified here with WebCrypto) and must embed the same
 * wallet + a fresh timestamp, so a captured request can't be replayed later
 * and one wallet can't claim another's pubkey. On success a signed httpOnly
 * session cookie is set; /api/admin/session reads it back.
 */

const MAX_SKEW_SECS = 300;

function deny() {
  return NextResponse.json({ whitelisted: false });
}

export async function POST(request: Request) {
  let wallet = "";
  let message = "";
  let signature = "";
  try {
    const body = (await request.json()) as Record<string, unknown>;
    wallet = typeof body.wallet === "string" ? body.wallet.trim() : "";
    message = typeof body.message === "string" ? body.message : "";
    signature = typeof body.signature === "string" ? body.signature : "";
  } catch {
    return deny();
  }
  if (!wallet || !message || !signature) return deny();
  if (!adminWallets().includes(wallet)) return deny();

  // The signed message must be OUR login message, for THIS wallet, and fresh.
  const lines = message.split("\n");
  const ts = Number(lines.find((l) => l.startsWith("ts="))?.slice(3));
  if (
    lines[0] !== "CLEAVE admin login" ||
    !lines.includes(`wallet=${wallet}`) ||
    !Number.isFinite(ts) ||
    Math.abs(Date.now() / 1000 - ts) > MAX_SKEW_SECS
  ) {
    return deny();
  }

  try {
    const pubkey = new Uint8Array(getAddressEncoder().encode(wallet as Address));
    const sig = new Uint8Array(Buffer.from(signature, "base64"));
    const key = await crypto.subtle.importKey("raw", pubkey, "Ed25519", false, [
      "verify",
    ]);
    const ok = await crypto.subtle.verify(
      "Ed25519",
      key,
      sig,
      new TextEncoder().encode(message)
    );
    if (!ok) return deny();
  } catch {
    return deny();
  }

  const token = mintSession(wallet);
  if (!token) return deny(); // CLEAVE_ADMIN_SESSION_SECRET unset -> fail closed

  const res = NextResponse.json({ whitelisted: true });
  res.cookies.set(ADMIN_COOKIE, token, {
    httpOnly: true,
    sameSite: "lax",
    path: "/",
    maxAge: SESSION_MAX_AGE_SECS,
    secure: process.env.NODE_ENV === "production",
  });
  return res;
}
