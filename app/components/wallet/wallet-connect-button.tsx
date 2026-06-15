"use client";

import { useCallback, useMemo, useState } from "react";
import Image from "next/image";
import { useWallet, type Wallet } from "@solana/wallet-adapter-react";
import { WalletReadyState } from "@solana/wallet-adapter-base";
import {
  RiWallet3Line,
  RiFileCopyLine,
  RiExternalLinkLine,
  RiLogoutBoxLine,
  RiArrowLeftRightLine,
  RiArrowDownSLine,
  RiArrowUpSLine,
  RiCloseLine,
} from "@remixicon/react";

import { Button } from "@/components/ui/button";
import {
  DropdownMenu,
  DropdownMenuContent,
  DropdownMenuItem,
  DropdownMenuSeparator,
  DropdownMenuTrigger,
} from "@/components/ui/dropdown-menu";
import {
  Dialog,
  DialogClose,
  DialogContent,
  DialogDescription,
  DialogHeader,
  DialogTitle,
} from "@/components/ui/dialog";
import { Spotlight } from "@/components/ui/spotlight";
import { cn } from "@/lib/utils";

function shortAddress(addr: string) {
  return `${addr.slice(0, 4)}…${addr.slice(-4)}`;
}

/** Close affordance for the wallet dialogs with a proper hit area. */
function WalletDialogClose() {
  return (
    <DialogClose asChild>
      <button
        type="button"
        aria-label="Close"
        className={cn(
          "group/close absolute top-2.5 right-2.5 z-10 inline-flex size-10 items-center justify-center rounded-md border border-border/60 text-muted-foreground transition-colors duration-200 ease-out outline-none sm:top-3 sm:right-3 sm:size-7",
          "hover:border-border hover:bg-input/60 hover:text-foreground",
          "focus-visible:border-ring focus-visible:ring-2 focus-visible:ring-ring/30",
          "motion-reduce:transition-none",
        )}
      >
        <RiCloseLine className="size-3.5 transition-transform duration-200 ease-out group-hover/close:rotate-90 motion-reduce:transition-none motion-reduce:group-hover/close:rotate-0" />
      </button>
    </DialogClose>
  );
}

export function WalletConnectButton() {
  const {
    publicKey,
    disconnect,
    connecting,
    disconnecting,
    connected,
    wallet,
    wallets,
    select,
  } = useWallet();

  const [isDialogOpen, setIsDialogOpen] = useState(false);
  // `connecting` is also true during the silent autoConnect reconnect a
  // returning wallet triggers on landing — which made the button read
  // "Connecting…" though the user clicked nothing. Only surface that label
  // once the user actually picks a wallet from the dialog.
  const [userInitiated, setUserInitiated] = useState(false);
  const isBusy = connecting || disconnecting;
  const showConnecting = connecting && userInitiated;

  const connectableWallets = useMemo(
    () => wallets.filter((w) => w.readyState !== WalletReadyState.Unsupported),
    [wallets],
  );

  const address = useMemo(() => publicKey?.toBase58(), [publicKey]);

  const onCopy = useCallback(async () => {
    if (!address) return;
    try {
      await navigator.clipboard.writeText(address);
    } catch {
      /* clipboard unavailable */
    }
  }, [address]);

  const onExplorer = useCallback(() => {
    if (!address) return;
    const url = `https://explorer.solana.com/address/${address}?cluster=devnet`;
    window.open(url, "_blank", "noopener,noreferrer");
  }, [address]);

  if (!connected || !address) {
    return (
      <>
        <Button
          variant="default"
          size="lg"
          onClick={() => setIsDialogOpen(true)}
          disabled={isBusy}
        >
          <RiWallet3Line data-icon="inline-start" />
          {showConnecting ? "Connecting…" : "Connect wallet"}
        </Button>

        <Dialog open={isDialogOpen} onOpenChange={setIsDialogOpen}>
          <DialogContent
            showCloseButton={false}
            className="gap-3 p-3.5 sm:max-w-md"
          >
            <WalletDialogClose />
            <DialogHeader className="pr-10 sm:pr-7">
              <DialogTitle className="font-heading tracking-tight">
                Connect wallet
              </DialogTitle>
              <DialogDescription>
                Choose a wallet to connect to CLEAVE.
              </DialogDescription>
            </DialogHeader>

            <WalletList
              wallets={connectableWallets}
              busy={isBusy}
              onSelect={(name) => {
                setUserInitiated(true);
                select(name);
                setIsDialogOpen(false);
              }}
            />
          </DialogContent>
        </Dialog>
      </>
    );
  }

  return (
    <>
      <DropdownMenu>
        <DropdownMenuTrigger asChild>
          <Button variant="outline" size="lg">
            <RiWallet3Line data-icon="inline-start" />
            <span className="num">{shortAddress(address)}</span>
            {wallet?.adapter.name ? (
              <span className="text-muted-foreground hidden sm:inline">
                · {wallet.adapter.name}
              </span>
            ) : null}
          </Button>
        </DropdownMenuTrigger>
        <DropdownMenuContent align="end" className="min-w-56">
          <DropdownMenuItem onSelect={onCopy}>
            <RiFileCopyLine />
            Copy address
          </DropdownMenuItem>
          <DropdownMenuItem onSelect={onExplorer}>
            <RiExternalLinkLine />
            View on explorer
          </DropdownMenuItem>
          <DropdownMenuItem onSelect={() => setIsDialogOpen(true)}>
            <RiArrowLeftRightLine />
            Change wallet
          </DropdownMenuItem>
          <DropdownMenuSeparator />
          <DropdownMenuItem onSelect={() => void disconnect()}>
            <RiLogoutBoxLine />
            Disconnect
          </DropdownMenuItem>
        </DropdownMenuContent>
      </DropdownMenu>

      <Dialog open={isDialogOpen} onOpenChange={setIsDialogOpen}>
        <DialogContent
          showCloseButton={false}
          className="grid max-h-[85svh] grid-rows-[auto_1fr] gap-3 overflow-hidden p-3.5 sm:max-w-md"
        >
          <WalletDialogClose />
          <DialogHeader className="pr-10 sm:pr-7">
            <DialogTitle className="font-heading tracking-tight">
              Switch wallet
            </DialogTitle>
            <DialogDescription>Select a different wallet.</DialogDescription>
          </DialogHeader>

          <WalletList
            wallets={connectableWallets}
            busy={isBusy}
            onSelect={(name) => {
              setUserInitiated(true);
              select(name);
              setIsDialogOpen(false);
            }}
          />
        </DialogContent>
      </Dialog>
    </>
  );
}

function WalletList({
  wallets,
  busy,
  onSelect,
}: {
  wallets: Wallet[];
  busy: boolean;
  onSelect: (name: Wallet["adapter"]["name"]) => void;
}) {
  const [showAll, setShowAll] = useState(false);

  const { detected, more } = useMemo(() => {
    const detected: Wallet[] = [];
    const more: Wallet[] = [];
    for (const w of wallets) {
      if (
        w.readyState === WalletReadyState.Installed ||
        w.readyState === WalletReadyState.Loadable
      ) {
        detected.push(w);
      } else {
        more.push(w);
      }
    }
    return { detected, more };
  }, [wallets]);

  if (wallets.length === 0) {
    return (
      <p className="text-sm text-muted-foreground">
        No compatible wallets detected. Install a Solana wallet extension to
        continue.
      </p>
    );
  }

  const hasMore = more.length > 0;

  return (
    <div className="flex min-h-0 flex-col gap-2">
      {detected.length === 0 && !showAll && (
        <p className="text-sm text-muted-foreground">
          No wallets detected on this device. Show all to pick one to install.
        </p>
      )}

      <div className="hide-scrollbar -mx-1 max-h-[min(48vh,360px)] min-h-0 flex-1 overflow-y-auto px-1">
        <div className="grid gap-2">
          {detected.map((w) => (
            <WalletRow
              key={w.adapter.name}
              wallet={w}
              busy={busy}
              onSelect={onSelect}
            />
          ))}

          {hasMore && showAll && (
            <div className="grid gap-2">
              {detected.length > 0 && (
                <div
                  aria-hidden="true"
                  className="my-0.5 h-px bg-gradient-to-r from-transparent via-border to-transparent"
                />
              )}
              {more.map((w, i) => (
                <div
                  key={w.adapter.name}
                  className="animate-in fade-in-0 slide-in-from-top-1 fill-mode-backwards duration-300 ease-out motion-reduce:animate-none"
                  style={{ animationDelay: `${Math.min(i * 40, 200)}ms` }}
                >
                  <WalletRow wallet={w} busy={busy} onSelect={onSelect} />
                </div>
              ))}
            </div>
          )}
        </div>
      </div>

      {hasMore && (
        <button
          type="button"
          onClick={() => setShowAll((v) => !v)}
          className="group/more relative flex h-9 items-center justify-center gap-2 rounded-md font-mono text-[0.6875rem] uppercase tracking-[0.15em] text-muted-foreground transition-colors duration-200 outline-none hover:text-foreground focus-visible:ring-2 focus-visible:ring-ring/30 motion-reduce:transition-none"
        >
          <span
            aria-hidden="true"
            className="absolute inset-x-0 top-1/2 h-px -translate-y-1/2 bg-gradient-to-r from-transparent via-border to-transparent"
          />
          <span className="relative flex items-center gap-1.5 bg-popover px-3">
            <span>
              {showAll ? "Hide" : "Show more"} ({more.length})
            </span>
            {showAll ? (
              <RiArrowUpSLine className="size-3.5 transition-transform duration-200 group-hover/more:-translate-y-0.5 motion-reduce:transition-none" />
            ) : (
              <RiArrowDownSLine className="size-3.5 transition-transform duration-200 group-hover/more:translate-y-0.5 motion-reduce:transition-none" />
            )}
          </span>
        </button>
      )}
    </div>
  );
}

function WalletRow({
  wallet: w,
  busy,
  onSelect,
}: {
  wallet: Wallet;
  busy: boolean;
  onSelect: (name: Wallet["adapter"]["name"]) => void;
}) {
  const isInstalled = w.readyState === WalletReadyState.Installed;
  const isLoadable = w.readyState === WalletReadyState.Loadable;
  const subtitle = isInstalled
    ? "Installed"
    : isLoadable
      ? "Loadable"
      : w.readyState === WalletReadyState.NotDetected
        ? "Not detected"
        : undefined;
  const isReady = isInstalled || isLoadable;

  return (
    <Spotlight className="rounded-md">
      <Button
        type="button"
        variant="outline"
        className={cn(
          "h-auto w-full min-w-0 justify-start gap-3 py-2.5 transition-[transform,box-shadow,border-color,background-color] duration-200 ease-out",
          "hover:-translate-y-px hover:border-primary/40 hover:bg-input/50 hover:shadow-[0_6px_20px_-10px_color-mix(in_oklch,var(--primary)_45%,transparent)]",
          "active:translate-y-0",
          "motion-reduce:transition-none motion-reduce:hover:translate-y-0",
        )}
        disabled={busy}
        onClick={() => onSelect(w.adapter.name)}
      >
        {w.adapter.icon ? (
          <Image
            src={w.adapter.icon}
            alt={`${w.adapter.name} icon`}
            width={24}
            height={24}
            unoptimized
            className="size-6 shrink-0 rounded-sm"
          />
        ) : (
          <span
            aria-hidden="true"
            className="size-6 shrink-0 rounded-sm bg-muted"
          />
        )}
        <span className="flex min-w-0 flex-col items-start gap-0.5">
          <span className="max-w-full truncate text-sm font-medium">
            {w.adapter.name}
          </span>
          {subtitle && (
            <span className="flex items-center gap-1.5 font-mono text-[0.6875rem] uppercase tracking-[0.15em] text-muted-foreground">
              {isReady && (
                <span
                  aria-hidden="true"
                  className="relative inline-flex size-1.5 shrink-0"
                >
                  <span className="absolute inline-flex size-full rounded-full bg-bid opacity-60 motion-safe:animate-ping" />
                  <span className="relative inline-flex size-1.5 rounded-full bg-bid" />
                </span>
              )}
              <span className={cn(isReady && "text-bid/90")}>{subtitle}</span>
            </span>
          )}
        </span>
      </Button>
    </Spotlight>
  );
}
