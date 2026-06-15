import { NextResponse } from "next/server";

import { adminWallets } from "@/lib/admin-session";

/**
 * Passive admin-membership check by pubkey: is `wallet` in CLEAVE_ADMIN_WALLETS?
 *
 * This only reveals the Admin nav entry so a whitelisted wallet can find its way
 * to the dashboard on connect - it is NOT authentication. Opening the dashboard
 * (and every privileged action) still requires a signature-verified session
 * (see /api/admin/verify + AdminGate). Fail closed.
 */
export async function GET(request: Request) {
  const wallet = new URL(request.url).searchParams.get("wallet")?.trim() ?? "";
  const admin = wallet.length > 0 && adminWallets().includes(wallet);
  return NextResponse.json({ admin });
}
