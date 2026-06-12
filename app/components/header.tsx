"use client";

import Link from "next/link";

import { AdminNavButton } from "@/components/admin-nav-button";
import { FaucetMenu } from "@/components/faucet-menu";
import { WalletConnectButton } from "@/components/wallet/wallet-connect-button";
import { Logo } from "@/components/Logo";
import { LayoutSwitcher } from "@/app/trade/terminal/LayoutSwitcher";
import { Badge } from "@/components/ui/badge";
import { useGatewayStatus } from "@/lib/cleave/gateway";
import { cn } from "@/lib/utils";

/** Gateway connection dot: green live, amber connecting, red down. */
function GatewayStatusDot() {
  const { status } = useGatewayStatus();
  if (status === "unconfigured") return null;
  return (
    <span
      title={`gateway: ${status}`}
      className={cn(
        "inline-block size-1.5 rounded-full",
        status === "live" && "bg-bid",
        status === "connecting" && "bg-warning animate-pulse",
        status === "down" && "bg-destructive"
      )}
    />
  );
}

export function Header() {
  return (
    <header className="sticky top-0 z-30 border-b border-border bg-background/80 backdrop-blur-md">
      <div className="flex h-12 items-center gap-3 px-3 sm:gap-4 sm:px-4">
        <Link href="/" className="flex items-center gap-2">
          <Logo className="size-7" />
          <span className="font-heading text-xl font-semibold tracking-tight text-foreground">
            CLEAVE
          </span>
          <Badge
            variant="outline"
            className="hidden items-center gap-1.5 font-mono text-[0.625rem] uppercase tracking-[0.15em] sm:inline-flex"
          >
            devnet
            <GatewayStatusDot />
          </Badge>
        </Link>

        {/* Market navigation moved out of the header; a future ⌘K palette replaces it. */}

        <div className="ml-auto flex items-center gap-4">
          <FaucetMenu />
          <AdminNavButton />
          <LayoutSwitcher />
          <WalletConnectButton />
        </div>
      </div>
    </header>
  );
}
