"use client";

/**
 * Wallet gate for the admin dashboard: sign-message login -> /api/admin/verify
 * sets a 12h httpOnly session cookie; a valid cookie skips re-signing. Fail closed.
 */

import { useState, type ReactNode } from "react";
import { useQuery, useQueryClient } from "@tanstack/react-query";
import { useWallet } from "@solana/wallet-adapter-react";

import {
  authenticateAdmin,
  buildAdminLoginMessage,
  fetchAdminSession,
} from "@/lib/cleave/admin";
import { WalletConnectButton } from "@/components/wallet/wallet-connect-button";
import { Button } from "@/components/ui/button";
import {
  Card,
  CardContent,
  CardDescription,
  CardHeader,
  CardTitle,
} from "@/components/ui/card";
import { Skeleton } from "@/components/ui/skeleton";

function GateShell({
  title,
  description,
  children,
}: {
  title: string;
  description: string;
  children?: ReactNode;
}) {
  return (
    <div className="mx-auto flex w-full max-w-md flex-1 items-center p-8">
      <Card className="w-full">
        <CardHeader>
          <CardTitle>{title}</CardTitle>
          <CardDescription>{description}</CardDescription>
        </CardHeader>
        {children && <CardContent className="flex flex-col gap-3">{children}</CardContent>}
      </Card>
    </div>
  );
}

export default function AdminGate({ children }: { children: ReactNode }) {
  const { connected, publicKey, signMessage } = useWallet();
  const wallet = publicKey?.toBase58() ?? null;
  const queryClient = useQueryClient();
  const [signing, setSigning] = useState(false);
  const [error, setError] = useState<string | null>(null);

  const session = useQuery({
    queryKey: ["admin", "session"],
    queryFn: fetchAdminSession,
    staleTime: 30_000,
    refetchInterval: 60_000,
  });

  if (session.isLoading) {
    return (
      <GateShell title="Admin access" description="Checking session…">
        <Skeleton className="h-8 w-full" />
      </GateShell>
    );
  }

  if (session.data?.whitelisted) return <>{children}</>;

  if (!connected || !wallet) {
    return (
      <GateShell
        title="Admin access"
        description="Connect a whitelisted wallet, then sign a login message to open the venue dashboard."
      >
        <WalletConnectButton />
      </GateShell>
    );
  }

  const login = async () => {
    setError(null);
    if (!signMessage) {
      setError("This wallet does not support message signing. Switch wallets.");
      return;
    }
    setSigning(true);
    try {
      const message = buildAdminLoginMessage(wallet);
      const signature = await signMessage(new TextEncoder().encode(message));
      const ok = await authenticateAdmin(wallet, message, signature);
      if (!ok) {
        setError(
          `${wallet.slice(0, 4)}…${wallet.slice(-4)} is not on the admin whitelist (CLEAVE_ADMIN_WALLETS).`
        );
        return;
      }
      await queryClient.invalidateQueries({ queryKey: ["admin", "session"] });
    } catch (e) {
      setError(e instanceof Error ? e.message : "Signing failed");
    } finally {
      setSigning(false);
    }
  };

  return (
    <GateShell
      title="Verify wallet"
      description={`Sign a one-time login message with ${wallet.slice(0, 4)}…${wallet.slice(-4)} to prove key ownership. No transaction, no fees.`}
    >
      <Button onClick={() => void login()} disabled={signing}>
        {signing ? "Waiting for signature…" : "Sign in"}
      </Button>
      {error && <p className="text-xs text-destructive">{error}</p>}
      <WalletConnectButton />
    </GateShell>
  );
}
