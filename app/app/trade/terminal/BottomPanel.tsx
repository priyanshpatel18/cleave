"use client";

import React from "react";
import { useWallet } from "@solana/wallet-adapter-react";
import { useQueryClient } from "@tanstack/react-query";
import { toast } from "sonner";
import { cn } from "@/lib/utils";
import {
  Table,
  TableBody,
  TableCell,
  TableHead,
  TableHeader,
  TableRow,
} from "@/components/ui/table";
import { Button } from "@/components/ui/button";
import { useTokenBalances } from "./hooks/useTokenBalances";
import { useRecentTrades } from "./hooks/useRecentTrades";
import { useMyTrades } from "./hooks/useMyTrades";
import { useTicker } from "./hooks/useTicker";
import { useLivePosition, useOpenOrders } from "./hooks/usePortfolio";
import {
  useActiveBookIdx,
  useActiveBookMarket,
  useActiveInstrument,
} from "@/lib/cleave/markets";
import { useGatewayTicker } from "@/lib/cleave/use-gateway";
import { submitPlaceOrder, ONBOARDING_DEPOSIT_MICRO } from "@/lib/cleave/order";
import { TokenIcon } from "./TokenIcon";

const PRICE_SCALE = 1_000_000;
const SIZE_SCALE = 1_000_000_000;

const fp = (n: number) =>
  new Intl.NumberFormat("en-US", {
    minimumFractionDigits: 2,
    maximumFractionDigits: 2,
  }).format(n);

function formatTime(iso: string) {
  const d = new Date(iso);
  return d.toLocaleTimeString("en-US", {
    hour12: false,
    hour: "2-digit",
    minute: "2-digit",
    second: "2-digit",
  });
}

const TABS = [
  "Balances",
  "Positions",
  "Open Orders",
  "Trade History",
] as const;
export type BottomTab = (typeof TABS)[number];

function EmptyState({ msg }: { msg: string }) {
  return (
    <div className="flex h-full items-center justify-center text-xs text-muted-foreground">
      {msg}
    </div>
  );
}

function StatCard({ label, value }: { label: string; value: string }) {
  return (
    <div className="flex flex-col rounded-sm border border-border bg-card px-3 py-2">
      <span className="text-[10px] font-medium uppercase tracking-[0.1em] text-muted-foreground leading-none">
        {label}
      </span>
      <span className="mt-1.5 text-sm font-mono font-semibold text-foreground tabular-nums">
        {value}
      </span>
    </div>
  );
}

// Shown when no wallet is connected - turns dead space into market context.
function MarketOverview() {
  const ticker = useTicker("SOLUSDT");
  const { trades, loading } = useRecentTrades();

  return (
    <div className="flex h-full">
      <div className="flex-1 min-w-0 p-3">
        <div className="grid grid-cols-2 sm:grid-cols-3 gap-2">
          <StatCard label="24H Volume" value={ticker?.volume ?? "-"} />
          <StatCard label="24H High" value={ticker?.high ?? "-"} />
          <StatCard label="24H Low" value={ticker?.low ?? "-"} />
          <StatCard label="Open Interest" value={ticker?.oi ?? "-"} />
          <StatCard label="Funding" value={ticker?.funding ?? "-"} />
          <StatCard label="Mark" value={ticker?.lastPrice ?? "-"} />
        </div>
        <p className="mt-3 text-[11px] text-muted-foreground">
          Connect a wallet to view balances, positions and order history.
        </p>
      </div>
      <div className="hidden md:flex w-[300px] shrink-0 flex-col border-l border-border">
        <div className="px-3 py-2 text-[10px] font-medium uppercase tracking-[0.1em] text-muted-foreground border-b border-border">
          Recent Trades
        </div>
        <div className="flex-1 overflow-y-auto hide-scrollbar">
          {loading && <EmptyState msg="Loading…" />}
          {!loading &&
            trades.slice(0, 12).map((t) => (
              <div
                key={t.id}
                className="flex justify-between px-3 py-0.5 text-xs font-mono tabular-nums"
              >
                <span className={t.side === "bid" ? "text-bid" : "text-ask"}>
                  {fp(t.price / PRICE_SCALE)}
                </span>
                <span className="text-foreground">{t.size}</span>
                <span className="text-muted-foreground">
                  {formatTime(t.created_at)}
                </span>
              </div>
            ))}
        </div>
      </div>
    </div>
  );
}

function Balances() {
  const { baseBalance, quoteBalance } = useTokenBalances();
  const rows = [
    {
      token: "SOL",
      wallet:
        baseBalance !== null ? (baseBalance / SIZE_SCALE).toFixed(4) : "-",
    },
    {
      token: "USDC",
      wallet:
        quoteBalance !== null ? (quoteBalance / PRICE_SCALE).toFixed(2) : "-",
    },
  ];
  return (
    <Table>
      <TableHeader className="sticky top-0 bg-card">
        <TableRow>
          <TableHead className="text-[10px] font-medium uppercase tracking-wide text-muted-foreground">
            Token
          </TableHead>
          <TableHead className="text-right text-[10px] font-medium uppercase tracking-wide text-muted-foreground">
            Wallet Balance
          </TableHead>
        </TableRow>
      </TableHeader>
      <TableBody>
        {rows.map((r) => (
          <TableRow key={r.token}>
            <TableCell className="font-mono">
              <span className="flex items-center gap-2">
                <TokenIcon symbol={r.token} size={18} />
                {r.token}
              </span>
            </TableCell>
            <TableCell className="text-right font-mono">{r.wallet}</TableCell>
          </TableRow>
        ))}
      </TableBody>
    </Table>
  );
}

// The wallet's live Position on the active market, read off the chain.
function Positions() {
  const wallet = useWallet();
  const queryClient = useQueryClient();
  const posQ = useLivePosition();
  const instrument = useActiveInstrument();
  const bookIdx = useActiveBookIdx();
  const optTicker = useGatewayTicker(bookIdx);
  const marketAddress = useActiveBookMarket()?.address ?? null;
  const [closing, setClosing] = React.useState(false);

  if (posQ.isLoading) return <EmptyState msg="Loading…" />;
  const live = posQ.data;
  if (!live) return <EmptyState msg="No open positions" />;

  const p = live.position;
  // Sizes are whole contracts on-chain; prices/collateral are micro-USDC.
  const net = Number(p.longSize - p.shortSize);
  const markMicro = optTicker && optTicker.markPrice > 0n ? optTicker.markPrice : 0n;
  const markValue = net * (Number(markMicro) / 1e6);
  const free = p.collateral - p.locked - p.premiumReserved;
  const usd = (v: bigint) => (Number(v) / 1e6).toFixed(2);

  // Account PnL relative to the fixed onboarding deposit. No avg-entry is
  // tracked on-chain, but equity = collateral (cash claim) + markValue (the
  // open option's live worth), so PnL = equity − deposit. Updates in realtime
  // with the mark and reconciles exactly to realized PnL once flattened.
  const deposit = Number(ONBOARDING_DEPOSIT_MICRO) / 1e6;
  const equity = Number(p.collateral) / 1e6 + markValue;
  const pnl = equity - deposit;
  const havePnl = markMicro > 0n;

  // Close = flatten the net position with a market order: sell a net long,
  // buy back a net short. Requires opposing liquidity (the MM book).
  async function onClose() {
    if (!marketAddress || net === 0) return;
    setClosing(true);
    try {
      const sig = await submitPlaceOrder(wallet, marketAddress, {
        side: net > 0 ? "sell" : "buy",
        optionType: instrument.kind,
        strike: instrument.strike ?? 0,
        orderType: "market",
        size: Math.abs(net),
      });
      toast.success(`Closed ${Math.abs(net)} × position`, { description: sig });
      void queryClient.invalidateQueries({ queryKey: ["cleave", "live-position"] });
      void queryClient.invalidateQueries({ queryKey: ["cleave", "open-orders"] });
    } catch (err) {
      toast.error("Close failed", {
        description: err instanceof Error ? err.message : String(err),
      });
    } finally {
      setClosing(false);
    }
  }

  return (
    <Table>
      <TableHeader className="sticky top-0 bg-card">
        <TableRow>
          {["Instrument", "Net Size", "Long", "Short", "Mark Value", "PnL", "Collateral", "Locked", "Free", ""].map(
            (h, i) => (
              <TableHead
                key={h || "actions"}
                className={cn(
                  "text-[10px] font-medium uppercase tracking-wide text-muted-foreground",
                  i > 0 && "text-right"
                )}
              >
                {h}
              </TableHead>
            )
          )}
        </TableRow>
      </TableHeader>
      <TableBody>
        <TableRow>
          <TableCell className="font-mono">
            {instrument.strike !== null
              ? `SOL ${instrument.kind === "call" ? "C" : "P"} $${instrument.strike}`
              : "SOL option"}
            {!live.delegated && (
              <span className="ml-2 text-[10px] text-muted-foreground">(base)</span>
            )}
          </TableCell>
          <TableCell
            className={cn(
              "text-right font-mono",
              net > 0 ? "text-bid" : net < 0 ? "text-ask" : ""
            )}
          >
            {net > 0 ? "+" : ""}
            {net}
          </TableCell>
          <TableCell className="text-right font-mono">{Number(p.longSize)}</TableCell>
          <TableCell className="text-right font-mono">{Number(p.shortSize)}</TableCell>
          <TableCell className="text-right font-mono">
            {markMicro > 0n ? `$${markValue.toFixed(2)}` : "-"}
          </TableCell>
          <TableCell
            className={cn(
              "text-right font-mono",
              havePnl ? (pnl > 0 ? "text-bid" : pnl < 0 ? "text-ask" : "") : ""
            )}
          >
            {havePnl ? `${pnl >= 0 ? "+" : "-"}$${Math.abs(pnl).toFixed(2)}` : "-"}
          </TableCell>
          <TableCell className="text-right font-mono">${usd(p.collateral)}</TableCell>
          <TableCell className="text-right font-mono">${usd(p.locked)}</TableCell>
          <TableCell className="text-right font-mono">${usd(free > 0n ? free : 0n)}</TableCell>
          <TableCell className="text-right">
            <Button
              variant="outline"
              size="sm"
              className="h-7 px-2 text-xs"
              disabled={closing || net === 0 || !marketAddress}
              onClick={() => void onClose()}
            >
              {closing ? "Closing…" : "Close"}
            </Button>
          </TableCell>
        </TableRow>
      </TableBody>
    </Table>
  );
}

// The wallet's resting orders on the live ER book.
function OpenOrders() {
  const ordersQ = useOpenOrders();
  if (ordersQ.isLoading) return <EmptyState msg="Loading…" />;
  const orders = ordersQ.data ?? [];
  if (orders.length === 0) return <EmptyState msg="No open orders" />;

  return (
    <Table>
      <TableHeader className="sticky top-0 bg-card">
        <TableRow>
          {["Side", "Price (USD)", "Size", "Order ID"].map((h, i) => (
            <TableHead
              key={h}
              className={cn(
                "text-[10px] font-medium uppercase tracking-wide text-muted-foreground",
                i > 0 && "text-right"
              )}
            >
              {h}
            </TableHead>
          ))}
        </TableRow>
      </TableHeader>
      <TableBody>
        {orders.map((o) => (
          <TableRow key={`${o.side}-${o.orderId}`}>
            <TableCell className={cn("font-mono", o.side === "buy" ? "text-bid" : "text-ask")}>
              {o.side === "buy" ? "Buy" : "Sell"}
            </TableCell>
            <TableCell className="text-right font-mono">
              {fp(Number(o.priceMicro) / PRICE_SCALE)}
            </TableCell>
            <TableCell className="text-right font-mono">{Number(o.qtyMicro)}</TableCell>
            <TableCell className="text-right font-mono text-muted-foreground">
              {o.orderId.toString()}
            </TableCell>
          </TableRow>
        ))}
      </TableBody>
    </Table>
  );
}

// The connected wallet's own fills on the cleave protocol - never the
// public market tape.
function TradeHistory() {
  const { trades, loading } = useMyTrades();
  return (
    <Table>
      <TableHeader className="sticky top-0 bg-card">
        <TableRow>
          <TableHead className="text-[10px] font-medium uppercase tracking-wide text-muted-foreground">
            Side
          </TableHead>
          <TableHead className="text-right text-[10px] font-medium uppercase tracking-wide text-muted-foreground">
            Price (USD)
          </TableHead>
          <TableHead className="text-right text-[10px] font-medium uppercase tracking-wide text-muted-foreground">
            Size
          </TableHead>
          <TableHead className="text-right text-[10px] font-medium uppercase tracking-wide text-muted-foreground">
            Time
          </TableHead>
        </TableRow>
      </TableHeader>
      <TableBody>
        {loading && (
          <TableRow className="hover:bg-transparent">
            <TableCell colSpan={4} className="text-center text-muted-foreground py-6">
              Loading…
            </TableCell>
          </TableRow>
        )}
        {!loading && trades.length === 0 && (
          <TableRow className="hover:bg-transparent">
            <TableCell colSpan={4} className="text-center text-muted-foreground py-6">
              No trades yet
            </TableCell>
          </TableRow>
        )}
        {!loading &&
          trades.map((t) => (
            <TableRow key={t.id}>
              <TableCell
                className={cn(
                  "font-mono",
                  t.side === "buy" ? "text-bid" : "text-ask"
                )}
              >
                {t.side === "buy" ? "Buy" : "Sell"}
              </TableCell>
              <TableCell className="text-right font-mono">
                {fp(t.price)}
              </TableCell>
              <TableCell className="text-right font-mono">
                {t.size.toFixed(4)}
              </TableCell>
              <TableCell className="text-right font-mono text-muted-foreground">
                {formatTime(new Date(t.ts).toISOString())}
              </TableCell>
            </TableRow>
          ))}
      </TableBody>
    </Table>
  );
}

export default function BottomPanel({
  activeTab,
  onTabChange,
}: {
  activeTab: BottomTab;
  onTabChange: (t: BottomTab) => void;
}) {
  const { connected } = useWallet();

  return (
    <div className="flex flex-col h-full">
      <div className="sticky top-0 z-10 h-10 border-b border-border bg-card flex items-center px-4 gap-6 shrink-0">
        {TABS.map((tab) => (
          <button
            key={tab}
            onClick={() => onTabChange(tab)}
            className={cn(
              "h-full border-b-2 text-sm transition-colors whitespace-nowrap cursor-pointer",
              activeTab === tab
                ? "text-foreground border-primary font-medium"
                : "text-muted-foreground hover:text-foreground border-transparent"
            )}
          >
            {tab}
          </button>
        ))}
      </div>
      <div className="flex-1 overflow-y-auto hide-scrollbar">
        {!connected ? (
          <MarketOverview />
        ) : activeTab === "Balances" ? (
          <Balances />
        ) : activeTab === "Positions" ? (
          <Positions />
        ) : activeTab === "Open Orders" ? (
          <OpenOrders />
        ) : (
          <TradeHistory />
        )}
      </div>
    </div>
  );
}
