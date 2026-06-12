import { NextResponse } from "next/server";
import { cookies } from "next/headers";

import { ADMIN_COOKIE, adminWallets, sessionWallet } from "@/lib/admin-session";

/**
 * Passive session check: reads the httpOnly admin cookie (set by
 * /api/admin/verify after a signature-verified login) and re-checks the
 * wallet against the whitelist, so removing a pubkey from
 * CLEAVE_ADMIN_WALLETS revokes its live sessions too.
 */
export async function GET() {
  const token = (await cookies()).get(ADMIN_COOKIE)?.value;
  const wallet = sessionWallet(token);
  const whitelisted = wallet !== null && adminWallets().includes(wallet);
  return NextResponse.json({ whitelisted, wallet: whitelisted ? wallet : null });
}
