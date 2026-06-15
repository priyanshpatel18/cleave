"use client";

/**
 * "Admin" navbar entry, visible when the connected wallet is on the admin
 * whitelist (re-checked on every wallet connect) OR a signed admin session is
 * already live. Revealing the entry is NOT authentication: opening /admin still
 * gates on a signature-verified session (AdminGate). Shares the
 * ["admin","session"] query with AdminGate: one passive session check per page.
 */

import Link from "next/link";
import { useQuery } from "@tanstack/react-query";
import { useWallet } from "@solana/wallet-adapter-react";

import { fetchAdminCheck, fetchAdminSession } from "@/lib/cleave/admin";
import { Button } from "@/components/ui/button";

export function AdminNavButton() {
  const { publicKey } = useWallet();
  const wallet = publicKey?.toBase58() ?? null;

  // Re-runs whenever the connected wallet changes: a whitelisted wallet sees the
  // entry the moment it connects, no sign-in required.
  const membership = useQuery({
    queryKey: ["admin", "membership", wallet],
    queryFn: () => fetchAdminCheck(wallet as string),
    enabled: wallet !== null,
    staleTime: 60_000,
  });

  // A live signed session also reveals the entry (e.g. authenticated earlier,
  // wallet now disconnected in this browser).
  const session = useQuery({
    queryKey: ["admin", "session"],
    queryFn: fetchAdminSession,
    staleTime: 30_000,
    refetchInterval: 60_000,
  });

  const isAdmin =
    membership.data === true || session.data?.whitelisted === true;
  if (!isAdmin) return null;

  return (
    <Button
      asChild
      variant="outline"
      size="sm"
      className="h-7 px-2.5 font-mono text-[0.6875rem] uppercase tracking-[0.1em]"
    >
      <Link href="/admin">Admin</Link>
    </Button>
  );
}
