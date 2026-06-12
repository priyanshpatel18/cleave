"use client";

import dynamic from "next/dynamic";
import { useEffect, useState } from "react";
import { cn } from "@/lib/utils";
import { usePythPrice } from "@/components/providers/pyth-price-provider";
import OrderBook from "./OrderBook";
import OrderForm from "./OrderForm";
import BottomPanel, { type BottomTab } from "./BottomPanel";
import OptionChain from "@/app/trade/components/option-chain";
import { useTicker } from "./hooks/useTicker";
import { useLayout } from "./useLayout";
import { PairIcon } from "./TokenIcon";
import {
  useActiveBookIdx,
  useActiveInstrument,
  useActiveMarket,
  useSeedInstrument,
} from "@/lib/cleave/markets";
import { useGatewayTicker } from "@/lib/cleave/use-gateway";

const Chart = dynamic(() => import("./Chart"), { ssr: false });
const DepthChart = dynamic(() => import("./DepthChart"), { ssr: false });

const PAIR = {
  label: "SOL-USD",
  symbol: "BINANCE:SOLUSDT",
  binanceSymbol: "SOLUSDT",
};

const TIMEFRAMES: { label: string; value: string }[] = [
  { label: "1m", value: "1m" },
  { label: "5m", value: "5m" },
  { label: "15m", value: "15m" },
  { label: "1H", value: "1h" },
  { label: "4H", value: "4h" },
  { label: "1D", value: "1d" },
];

/** Chart timeframe persists across pages/reloads; defaults to 5m. */
const TIMEFRAME_KEY = "cleave.chart-timeframe";

export default function TerminalView() {
  const [activeTab, setActiveTab] = useState<BottomTab>("Balances");
  const [chartView, setChartView] = useState<"chain" | "chart" | "depth">(
    "chart"
  );
  const [mobileView, setMobileView] = useState<"order" | "charts" | "account">(
    "order"
  );
  // 5m for SSR/hydration; the user's saved choice loads after mount.
  const [timeframe, setTimeframeState] = useState("5m");
  useEffect(() => {
    const stored = window.localStorage.getItem(TIMEFRAME_KEY);
    if (stored && TIMEFRAMES.some((t) => t.value === stored)) {
      setTimeframeState(stored);
    }
  }, []);
  const setTimeframe = (tf: string) => {
    setTimeframeState(tf);
    window.localStorage.setItem(TIMEFRAME_KEY, tf);
  };

  const ticker = useTicker(PAIR.binanceSymbol);
  const { price: pythPrice, status: pythStatus } = usePythPrice();

  // Selected instrument's live option stats off the gateway. Seeding picks
  // the live series automatically until the user clicks a strike.
  useSeedInstrument();
  const { market } = useActiveMarket();
  const instrument = useActiveInstrument();
  const bookIdx = useActiveBookIdx();
  const optTicker = useGatewayTicker(bookIdx);
  const expirySecs = Number(market.expiryUnixTs) - Math.floor(Date.now() / 1000);
  const expiresIn =
    expirySecs <= 0
      ? "expired"
      : expirySecs < 3600
      ? `${Math.floor(expirySecs / 60)}m`
      : `${Math.floor(expirySecs / 3600)}h ${Math.floor((expirySecs % 3600) / 60)}m`;
  const optionStats: { label: string; value: string }[] = [
    {
      label: "Instrument",
      value:
        instrument.strike !== null
          ? `${instrument.kind === "call" ? "C" : "P"} $${instrument.strike}`
          : "-",
    },
    {
      label: "Mark",
      value:
        optTicker && optTicker.markPrice > 0n
          ? (Number(optTicker.markPrice) / 1e6).toFixed(2)
          : "-",
    },
    {
      label: "IV",
      value:
        optTicker && optTicker.ivBps > 0
          ? `${(optTicker.ivBps / 100).toFixed(0)}%`
          : "-",
    },
    { label: "Expiry", value: expiresIn },
  ];

  // The layout switcher now lives in the navbar (Header); this reads the
  // shared store it writes to.
  const layout = useLayout();

  const getChartClasses = () => {
    const base =
      "flex-1 flex-col bg-background min-w-0 border-b lg:border-b-0 border-border";
    const mobile = mobileView === "charts" ? "flex" : "hidden";
    if (layout === 1) return `${base} ${mobile} lg:flex lg:order-1 lg:border-r`;
    if (layout === 2) return `${base} ${mobile} lg:flex lg:order-2 lg:border-r`;
    if (layout === 3) return `${base} ${mobile} lg:hidden`;
    return `${base} ${mobile} lg:flex lg:order-1 lg:border-r`;
  };

  const getMainClasses = () => {
    const base =
      "flex-1 min-h-0 flex flex-col lg:flex-row overflow-y-auto lg:overflow-hidden relative pb-14 lg:pb-0";
    if (layout === 3) return `${base} lg:justify-center`;
    return base;
  };

  const getWrapperClasses = () => {
    if (mobileView === "order") return "flex flex-1 lg:contents";
    return "hidden lg:contents";
  };

  const getBookClasses = () => {
    const base = "w-1/2 bg-background flex-shrink-0 border-r border-border";
    if (layout === 1)
      return `${base} lg:w-[300px] xl:w-[320px] lg:block lg:order-2 lg:border-r`;
    if (layout === 2)
      return `${base} lg:w-[300px] xl:w-[320px] lg:block lg:order-1 lg:border-r`;
    if (layout === 3)
      return `${base} lg:w-[300px] xl:w-[320px] lg:block lg:order-1 lg:border-r`;
    if (layout === 4) return `${base} lg:hidden`;
    return `${base} lg:w-[300px] xl:w-[320px] lg:block lg:order-2 lg:border-r`;
  };

  const getFormClasses = () => {
    const base =
      "w-1/2 bg-background flex-shrink-0 overflow-y-auto hide-scrollbar";
    if (layout === 3) return `${base} lg:w-[348px] xl:w-[372px] lg:block lg:order-2`;
    if (layout === 4) return `${base} lg:w-[348px] xl:w-[372px] lg:block lg:order-2`;
    return `${base} lg:w-[348px] xl:w-[372px] lg:block lg:order-3`;
  };

  // Big price truncated to 2dp; the 3rd-6th decimals render as a smaller
  // muted suffix (exchange-style) so micro-ticks stay visible. Both parts
  // derive from one truncation so they never disagree at rounding edges.
  const micro6 = pythPrice !== null ? Math.floor(pythPrice * 1e6) : null;
  const livePrice =
    micro6 !== null ? (Math.floor(micro6 / 10000) / 100).toFixed(2) : ticker?.price ?? "-";
  const livePriceMicro = micro6 !== null ? String(micro6 % 10000).padStart(4, "0") : null;
  const priceUp = ticker?.positive !== false;

  return (
    <main className="bg-background text-foreground font-sans flex flex-1 min-h-0 flex-col overflow-hidden">
      <div className={getMainClasses()}>
        <div
          className={getChartClasses()}
          style={{ viewTransitionName: "chart-panel" }}
        >
          {/* Ticker / stats bar */}
          <div className="h-14 flex items-center gap-3 sm:gap-5 px-3 sm:px-4 border-b border-border bg-card shrink-0 overflow-x-auto hide-scrollbar">
            {/* Pair + live price */}
            <div className="flex items-center gap-3 shrink-0">
              <div className="flex items-center gap-2">
                <PairIcon base="SOL" quote="USDC" size={20} />
                <span className="text-sm font-bold tracking-wide">
                  {PAIR.label}
                </span>
                <span
                  className={cn(
                    "h-1.5 w-1.5 rounded-full",
                    pythStatus === "live"
                      ? "bg-bid"
                      : pythStatus === "error"
                      ? "bg-ask"
                      : "bg-muted-foreground"
                  )}
                  title={`Pyth: ${pythStatus}`}
                />
              </div>
              <div className="flex flex-col">
                <span
                  className={cn(
                    "text-xl font-mono font-bold leading-none tabular-nums",
                    priceUp ? "text-bid" : "text-ask"
                  )}
                >
                  {livePrice}
                  {livePriceMicro && (
                    <span className="text-[0.7em] font-medium opacity-60">{livePriceMicro}</span>
                  )}
                </span>
                <span
                  className={cn(
                    "text-[11px] font-mono leading-tight mt-0.5",
                    priceUp ? "text-bid" : "text-ask"
                  )}
                >
                  {ticker ? `${ticker.changePct} (24h)` : "-"}
                </span>
              </div>
            </div>

            <div className="h-8 w-px bg-border shrink-0" />

            {/* Selected option stats: small label over large value */}
            {optionStats.map(({ label, value }) => (
              <div key={label} className="flex flex-col shrink-0">
                <span className="text-[10px] font-medium uppercase tracking-[0.1em] text-muted-foreground leading-none">
                  {label}
                </span>
                <span className="text-sm font-mono font-semibold text-foreground leading-tight mt-1 tabular-nums">
                  {value ?? "-"}
                </span>
              </div>
            ))}
          </div>

          {/* Chart / Depth tabs + timeframe selector */}
          <div className="flex items-stretch justify-between px-4 border-b border-border bg-card shrink-0 h-9">
            <div className="flex items-end">
              {(["chain", "chart", "depth"] as const).map((v) => (
                <button
                  key={v}
                  onClick={() => setChartView(v)}
                  className={cn(
                    "relative h-full px-3 text-xs font-medium transition-colors cursor-pointer mr-1",
                    chartView === v
                      ? "text-foreground"
                      : "text-muted-foreground hover:text-foreground/70"
                  )}
                >
                  {v === "chain" ? "Chain" : v === "chart" ? "Chart" : "Depth"}
                  {chartView === v && (
                    <span className="absolute bottom-0 left-0 right-0 h-[2px] bg-primary" />
                  )}
                </button>
              ))}
            </div>

            {chartView === "chart" && (
              <div className="flex items-center gap-0.5">
                {TIMEFRAMES.map((tf) => (
                  <button
                    key={tf.value}
                    onClick={() => setTimeframe(tf.value)}
                    className={cn(
                      "h-6 min-w-[2rem] px-1.5 rounded-sm text-[11px] font-mono font-medium transition-colors",
                      timeframe === tf.value
                        ? "bg-secondary text-foreground ring-1 ring-inset ring-border"
                        : "text-muted-foreground hover:text-foreground hover:bg-secondary/50"
                    )}
                  >
                    {tf.label}
                  </button>
                ))}
              </div>
            )}
          </div>

          <div className="flex-1 relative min-h-[300px] lg:min-h-0">
            <Chart symbol={PAIR.binanceSymbol} interval={timeframe} />
            {chartView === "depth" && (
              <div className="absolute inset-0 z-10">
                <DepthChart />
              </div>
            )}
            {chartView === "chain" && (
              <div className="absolute inset-0 z-10">
                <OptionChain />
              </div>
            )}
          </div>
        </div>

        <div className={getWrapperClasses()}>
          <div
            className={getBookClasses()}
            style={{ viewTransitionName: "book-panel" }}
          >
            <OrderBook />
          </div>
          <div
            className={getFormClasses()}
            style={{ viewTransitionName: "form-panel" }}
          >
            <OrderForm />
          </div>
        </div>

        {/* Account panel (mobile/tablet only) - desktop has its own below */}
        <div
          className={cn(
            "flex-1 min-h-0 bg-card lg:hidden",
            mobileView === "account" ? "flex flex-col" : "hidden"
          )}
        >
          <BottomPanel activeTab={activeTab} onTabChange={setActiveTab} />
        </div>
      </div>

      {/* Mobile Order / Charts toggle */}
      <div className="lg:hidden fixed bottom-6 flex w-full justify-center pointer-events-none z-50">
        <div className="bg-card border border-border rounded-full p-1 flex space-x-1 pointer-events-auto shadow-xl">
          <button
            onClick={() => setMobileView("order")}
            className={cn(
              "px-5 sm:px-6 py-1.5 rounded-full text-xs font-semibold transition-colors cursor-pointer",
              mobileView === "order"
                ? "bg-foreground text-background"
                : "text-muted-foreground hover:text-foreground"
            )}
          >
            Order
          </button>
          <button
            onClick={() => setMobileView("charts")}
            className={cn(
              "px-5 sm:px-6 py-1.5 rounded-full text-xs font-semibold transition-colors cursor-pointer",
              mobileView === "charts"
                ? "bg-foreground text-background"
                : "text-muted-foreground hover:text-foreground"
            )}
          >
            Charts
          </button>
          <button
            onClick={() => setMobileView("account")}
            className={cn(
              "px-5 sm:px-6 py-1.5 rounded-full text-xs font-semibold transition-colors cursor-pointer",
              mobileView === "account"
                ? "bg-foreground text-background"
                : "text-muted-foreground hover:text-foreground"
            )}
          >
            Account
          </button>
        </div>
      </div>

      {/* Bottom panel (desktop) */}
      <div
        className="hidden lg:block border-t border-border bg-card"
        style={{ height: 260 }}
      >
        <BottomPanel activeTab={activeTab} onTabChange={setActiveTab} />
      </div>
    </main>
  );
}
