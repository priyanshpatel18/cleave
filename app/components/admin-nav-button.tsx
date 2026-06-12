"use client";

/**
 * "Admin" navbar entry, visible only with a valid admin session cookie.
 * Shares the ["admin","session"] query with AdminGate: one passive check per page.
 */

import Link from "next/link";
import { useQuery } from "@tanstack/react-query";

import { fetchAdminSession } from "@/lib/cleave/admin";
import { Button } from "@/components/ui/button";

export function AdminNavButton() {
  const session = useQuery({
    queryKey: ["admin", "session"],
    queryFn: fetchAdminSession,
    staleTime: 30_000,
    refetchInterval: 60_000,
  });

  if (session.data?.whitelisted !== true) return null;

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
