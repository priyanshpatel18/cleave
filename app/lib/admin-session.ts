/**
 * Admin session primitives, SERVER ONLY (node:crypto + CLEAVE_* secrets).
 * Cookie is `wallet.exp.hmac`; missing session secret => no sessions (fail closed).
 */

import { createHmac, timingSafeEqual } from "crypto";

export const ADMIN_COOKIE = "cleave_admin";
export const SESSION_MAX_AGE_SECS = 12 * 3600;

/** Lenient list parse: `[pk1, pk2]` / `"pk1","pk2"` / comma-separated. */
export function parseAdminWallets(raw: string): string[] {
  return raw
    .split(/[\s,]+/)
    .map((s) => s.replace(/^[[\]"']+|[[\]"']+$/g, ""))
    .filter(Boolean);
}

export function adminWallets(): string[] {
  return parseAdminWallets(process.env.CLEAVE_ADMIN_WALLETS ?? "");
}

function secret(): string | null {
  const s = process.env.CLEAVE_ADMIN_SESSION_SECRET;
  return s && s.length >= 32 ? s : null;
}

function mac(payload: string, key: string): string {
  return createHmac("sha256", key).update(payload).digest("base64url");
}

/** Mint a session token for a verified wallet, or null when unconfigured. */
export function mintSession(wallet: string): string | null {
  const key = secret();
  if (!key) return null;
  const exp = Math.floor(Date.now() / 1000) + SESSION_MAX_AGE_SECS;
  const payload = `${wallet}.${exp}`;
  return `${payload}.${mac(payload, key)}`;
}

/** The wallet a valid, unexpired session token belongs to, else null. */
export function sessionWallet(token: string | undefined | null): string | null {
  const key = secret();
  if (!token || !key) return null;
  const i = token.lastIndexOf(".");
  if (i <= 0) return null;
  const payload = token.slice(0, i);
  const given = Buffer.from(token.slice(i + 1));
  const expect = Buffer.from(mac(payload, key));
  if (given.length !== expect.length || !timingSafeEqual(given, expect)) return null;
  const j = payload.lastIndexOf(".");
  if (j <= 0) return null;
  const wallet = payload.slice(0, j);
  const exp = Number(payload.slice(j + 1));
  if (!Number.isFinite(exp) || exp < Date.now() / 1000) return null;
  return wallet;
}
