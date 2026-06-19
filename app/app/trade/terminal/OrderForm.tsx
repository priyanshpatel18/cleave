"use client";

import React, { useState } from "react";
import { useWallet } from "@solana/wallet-adapter-react";
import { toast } from "sonner";
import { Button } from "@/components/ui/button";
import { Input } from "@/components/ui/input";
import { cn } from "@/lib/utils";
import {
  useActiveBookMarket,
  useActiveInstrument,
} from "@/lib/cleave/markets";
import { TRADING_ENABLED } from "@/lib/cleave/config";
import {
  submitPlaceOrder,
  submitInitTraderAccount,
  useTraderReadiness,
} from "@/lib/cleave/order";
import { useOrderbook } from "./hooks/useOrderbook";
import { useLivePosition } from "./hooks/usePortfolio";
import { useTokenBalances } from "./hooks/useTokenBalances";
import { TokenIcon } from "./TokenIcon";

const PRICE_SCALE = 1_000_000;

const SLIPPAGE_PRESETS = ["0.1%", "0.5%", "1%"];
const SIZE_PRESETS = [1, 2, 5, 10];
const ORDER_TYPES = ["Market", "Limit", "Stop"] as const;
type OrderType = (typeof ORDER_TYPES)[number];
type Side = "bid" | "ask";

const fp = (n: number) =>
  new Intl.NumberFormat("en-US", {
    minimumFractionDigits: 2,
    maximumFractionDigits: 2,
  }).format(n);

function validateSize(val: string): string | null {
  if (val === "") return null;
  const n = Number(val);
  if (!Number.isFinite(n)) return "Enter a valid number";
  if (!Number.isInteger(n)) return "Whole contracts only (1 contract = 1 SOL)";
  if (n <= 0) return "Size must be at least 1 contract";
  if (n > 100) return "Max 100 contracts per order";
  return null;
}

function validateSlippage(val: string): string | null {
  if (val === "") return null;
  const n = parseFloat(val);
  if (isNaN(n) || !isFinite(n)) return "Invalid slippage";
  if (n <= 0) return "Must be > 0%";
  if (n > 50) return "Max slippage is 50%";
  return null;
}

function SectionLabel({ children }: { children: React.ReactNode }) {
  return (
    <div className="text-[10px] font-medium uppercase tracking-[0.12em] text-muted-foreground">
      {children}
    </div>
  );
}

export default function OrderForm() {
  const [side, setSide] = useState<Side>("bid");
  const [orderType, setOrderType] = useState<OrderType>("Market");
  const [slippage, setSlippage] = useState("0.5%");
  const [customSlippage, setCustomSlippage] = useState("");
  const [sizeVal, setSizeVal] = useState("1");
  const [limitVal, setLimitVal] = useState("");
  const [sizeTouched, setSizeTouched] = useState(false);
  const [loading, setLoading] = useState(false);
  const [enabling, setEnabling] = useState(false);

  const wallet = useWallet();
  const { connected } = wallet;
  // The live on-chain market the book panel streams - orders target this.
  const liveMarketAddress = useActiveBookMarket()?.address ?? null;
  const instrument = useActiveInstrument();
  const ob = useOrderbook();
  const positionQ = useLivePosition();

  // "Enabled trading" = the trader's Position is initialized + delegated on
  // this market. Until then Buy/Sell are gated behind the Enable-trading CTA.
  const readiness = useTraderReadiness(wallet, liveMarketAddress);
  const { quoteBalance } = useTokenBalances();
  const tradingReady = readiness.data?.ready === true;
  const funded = quoteBalance !== null && quoteBalance > 0;
  const canTrade = TRADING_ENABLED && connected && tradingReady;

  const bestAskRaw = ob.asks[0]?.price ?? null;
  const bestBidRaw = ob.bids[0]?.price ?? null;

  const p = positionQ.data?.position;
  const freeCollateral = p
    ? Number(
        p.collateral - p.locked - p.premiumReserved > 0n
          ? p.collateral - p.locked - p.premiumReserved
          : 0n
      ) / 1e6
    : null;
  // Max contracts the trader can SELL. Fully collateralized venue: a sell needs
  // an existing long to close (netting, market only), already-written short
  // capacity, or free collateral to write NEW capacity (~strike/contract).
  // submitPlaceOrder writes the shortfall in-tx.
  const shortCapacity = p
    ? Number(p.shortSize - p.committedShort - p.restingSell)
    : null;
  const longSize = p ? Number(p.longSize) : 0;
  const strikeUsd = instrument.strike ?? 0;

  const contracts = Number(sizeVal) || 0;
  const estFillAsk = bestAskRaw ? bestAskRaw / PRICE_SCALE : null;
  const estFillBid = bestBidRaw ? bestBidRaw / PRICE_SCALE : null;
  const midPrice =
    estFillAsk && estFillBid
      ? (estFillAsk + estFillBid) / 2
      : estFillAsk ?? estFillBid;
  const limitPrice = parseFloat(limitVal) || 0;
  const refPrice =
    orderType === "Market"
      ? (side === "bid" ? estFillAsk : estFillBid) ?? midPrice ?? 0
      : limitPrice;
  const premiumUSD = contracts > 0 && refPrice ? contracts * refPrice : 0;
  const slippagePct =
    parseFloat(customSlippage || slippage.replace("%", "")) || 0.5;
  const takerFeeRate = 0.0005;
  const feeUSD = premiumUSD * takerFeeRate;

  // Short capacity the trader could WRITE from free collateral (~strike each).
  const writableShorts =
    freeCollateral !== null && strikeUsd > 0
      ? Math.floor(freeCollateral / strikeUsd)
      : 0;
  // Max sellable: a market sell nets an existing long first, plus written-but-
  // unsold capacity, plus what we can write now from free collateral. A resting
  // limit sell can't net the long, so it excludes longSize.
  const maxSell =
    (orderType === "Market" ? longSize : 0) +
    (shortCapacity ?? 0) +
    writableShorts;

  const sizeError = sizeTouched ? validateSize(sizeVal) : null;
  const slippageError = validateSlippage(customSlippage);
  // Side-aware affordability: buys reserve premium from free collateral;
  // sells need an existing long, written capacity, or free collateral to write it.
  const affordError =
    side === "bid" && freeCollateral !== null && premiumUSD > freeCollateral
      ? "Premium exceeds free collateral"
      : side === "ask" && p !== undefined && contracts > maxSell
        ? `You can sell at most ${maxSell} contract${maxSell === 1 ? "" : "s"}`
        : null;
  const isInvalid =
    !!validateSize(sizeVal) ||
    !!slippageError ||
    sizeVal === "" ||
    !!affordError ||
    (orderType !== "Market" && limitPrice <= 0);

  const instrumentLabel =
    instrument.strike !== null
      ? `SOL $${instrument.strike} ${instrument.kind === "call" ? "Call" : "Put"}`
      : "option";

  async function handleOrder() {
    if (!canTrade) return;
    setSizeTouched(true);
    if (isInvalid || contracts <= 0) return;

    let limitPriceRaw: number | undefined;
    if (orderType !== "Market" && limitPrice > 0) {
      limitPriceRaw = Math.round(limitPrice * PRICE_SCALE);
    } else if (side === "bid" && bestAskRaw !== null) {
      limitPriceRaw = Math.ceil(bestAskRaw * (1 + slippagePct / 100));
    } else if (side === "ask" && bestBidRaw !== null) {
      limitPriceRaw = Math.floor(bestBidRaw * (1 - slippagePct / 100));
    }

    if (!liveMarketAddress) {
      toast.error("No live market yet - wait for the gateway to connect");
      return;
    }
    setLoading(true);
    try {
      const sig = await submitPlaceOrder(wallet, liveMarketAddress, {
        side: side === "bid" ? "buy" : "sell",
        optionType: instrument.kind,
        strike: instrument.strike ?? 0,
        orderType: orderType === "Market" ? "market" : "limit",
        size: contracts,
        limitPrice: limitPriceRaw ? limitPriceRaw / PRICE_SCALE : undefined,
        // Re-bound off the live ER book per retry so the order survives a price
        // move between quote and land (market orders only).
        slippageBps:
          orderType === "Market" ? Math.round(slippagePct * 100) : undefined,
      });
      toast.success(
        `${side === "bid" ? "Bought" : "Sold"} ${contracts} × ${instrumentLabel}`,
        { description: sig }
      );
    } catch (err) {
      toast.error("Order failed", {
        description: err instanceof Error ? err.message : String(err),
      });
    } finally {
      setLoading(false);
    }
  }

  // Enable trading: initialize the Position, deposit collateral, and delegate
  // it to the ER in one signature (same flow the old onboarding banner ran).
  async function handleEnableTrading() {
    // Hard funds gate: enabling deposits collateral, so a wallet with no test
    // USDC (faucet / demo airdrop) cannot enable trading even if the disabled
    // button state is stale or bypassed.
    if (!funded) {
      toast.error("Get test USDC first", {
        description:
          "Claim the faucet (top right) before enabling — it deposits collateral.",
      });
      return;
    }
    if (!liveMarketAddress) {
      toast.error("No live market yet - wait for the gateway to connect");
      return;
    }
    setEnabling(true);
    try {
      const sig = await submitInitTraderAccount(wallet, liveMarketAddress);
      toast.success("Trading enabled on this market", { description: sig });
      void readiness.refetch();
    } catch (err) {
      toast.error("Enabling trading failed", {
        description: err instanceof Error ? err.message : String(err),
      });
    } finally {
      setEnabling(false);
    }
  }

  return (
    <div className="flex flex-col h-full w-full bg-card border-l border-border">
      <div className="p-3 pb-0">
        <div
          role="tablist"
          aria-label="Order side"
          className="grid grid-cols-2 rounded-md bg-background p-0.5 ring-1 ring-inset ring-border"
        >
          {(
            [
              ["bid", "Buy"],
              ["ask", "Sell"],
            ] as [Side, string][]
          ).map(([s, label]) => {
            const active = side === s;
            return (
              <button
                key={s}
                role="tab"
                aria-selected={active}
                disabled={!canTrade}
                onClick={() => setSide(s)}
                className={cn(
                  "h-9 rounded-[5px] text-[13px] font-semibold transition-colors duration-150",
                  canTrade ? "cursor-pointer" : "cursor-not-allowed opacity-50",
                  active
                    ? s === "bid"
                      ? "bg-bid text-bid-foreground shadow-sm"
                      : "bg-ask text-ask-foreground shadow-sm"
                    : "text-muted-foreground hover:text-foreground"
                )}
              >
                {label}
              </button>
            );
          })}
        </div>
      </div>

      <div className="flex items-center gap-1 p-3 pb-0">
        {ORDER_TYPES.map((t) => {
          const active = orderType === t;
          const disabled = !canTrade || t === "Stop";
          return (
            <button
              key={t}
              disabled={disabled}
              onClick={() => setOrderType(t)}
              className={cn(
                "h-7 px-3 rounded-sm text-[11px] font-semibold tracking-wide transition-colors duration-150",
                !disabled && "cursor-pointer",
                active
                  ? "bg-secondary text-foreground ring-1 ring-inset ring-border"
                  : "text-muted-foreground hover:text-foreground hover:bg-secondary/50",
                disabled && "opacity-40 cursor-not-allowed hover:bg-transparent hover:text-muted-foreground"
              )}
              title={t === "Stop" ? "Coming soon" : undefined}
            >
              {t}
            </button>
          );
        })}
        <span className="ml-auto text-[11px] font-mono text-muted-foreground tabular-nums">
          {instrumentLabel}
        </span>
      </div>

      {canTrade ? (
        <div className="flex-1 flex flex-col gap-4 p-3 overflow-y-auto hide-scrollbar">
          {orderType !== "Market" && (
            <div className="space-y-1.5">
              <div className="flex items-center justify-between">
                <SectionLabel>Limit price</SectionLabel>
                <button
                  onClick={() => midPrice && setLimitVal(midPrice.toFixed(2))}
                  disabled={!midPrice}
                  className="text-[11px] font-mono text-muted-foreground hover:text-primary transition-colors cursor-pointer disabled:cursor-default tabular-nums"
                  title="Use mid price"
                >
                  Mid {midPrice ? `$${fp(midPrice)}` : "-"}
                </button>
              </div>
              <div className="relative">
                <Input
                  type="text"
                  inputMode="decimal"
                  placeholder="0.00"
                  value={limitVal}
                  onChange={(e) => setLimitVal(e.target.value)}
                  className="h-11 pr-16 font-mono text-base tabular-nums"
                  aria-label="Limit price in USD"
                />
                <span className="absolute right-3 top-1/2 -translate-y-1/2 flex items-center gap-1.5 text-xs text-muted-foreground border-l border-border pl-2">
                  <TokenIcon symbol="USDC" size={14} />
                  USD
                </span>
              </div>
            </div>
          )}

          <div className="space-y-1.5">
            <div className="flex items-center justify-between">
              <SectionLabel>Size · contracts</SectionLabel>
              <span className="text-[11px] text-muted-foreground tabular-nums">
                {side === "bid" ? (
                  <>
                    Free{" "}
                    <span className="text-foreground font-mono">
                      {freeCollateral !== null ? `$${fp(freeCollateral)}` : "-"}
                    </span>
                  </>
                ) : (
                  <>
                    Sellable{" "}
                    <span className="text-foreground font-mono">
                      {p !== undefined ? maxSell : "-"}
                    </span>
                  </>
                )}
              </span>
            </div>
            <div className="relative">
              <Input
                type="text"
                inputMode="numeric"
                placeholder="1"
                value={sizeVal}
                onChange={(e) => {
                  setSizeVal(e.target.value);
                  setSizeTouched(true);
                }}
                onBlur={() => setSizeTouched(true)}
                aria-invalid={!!sizeError}
                aria-label="Order size in contracts"
                className="h-11 pr-16 font-mono text-base tabular-nums"
              />
              <span className="absolute right-3 top-1/2 -translate-y-1/2 flex items-center gap-1.5 text-xs text-muted-foreground border-l border-border pl-2">
                <TokenIcon symbol="SOL" size={14} />
                CT
              </span>
            </div>
            <div className="grid grid-cols-4 gap-1">
              {SIZE_PRESETS.map((n) => (
                <button
                  key={n}
                  onClick={() => {
                    setSizeVal(String(n));
                    setSizeTouched(true);
                  }}
                  className={cn(
                    "h-7 rounded-sm border text-[11px] font-mono transition-colors duration-150 cursor-pointer tabular-nums",
                    Number(sizeVal) === n
                      ? "border-primary text-primary"
                      : "border-border text-muted-foreground hover:text-foreground hover:border-muted-foreground"
                  )}
                >
                  {n}
                </button>
              ))}
            </div>
            <p className="text-[10px] text-muted-foreground">
              1 contract = 1 SOL notional
            </p>
            {(sizeError || affordError) && (
              <p role="alert" className="text-[11px] text-ask">
                {sizeError ?? affordError}
              </p>
            )}
          </div>

          {orderType === "Market" && (
            <div className="space-y-1.5">
              <div className="flex items-center justify-between">
                <SectionLabel>Max slippage</SectionLabel>
                <div className="flex items-center gap-1">
                  {SLIPPAGE_PRESETS.map((pr) => (
                    <button
                      key={pr}
                      onClick={() => {
                        setSlippage(pr);
                        setCustomSlippage("");
                      }}
                      className={cn(
                        "px-2 h-6 rounded-sm text-[10px] font-mono border transition-colors duration-150 cursor-pointer",
                        slippage === pr && !customSlippage
                          ? "border-primary text-primary"
                          : "border-border text-muted-foreground hover:text-foreground"
                      )}
                    >
                      {pr}
                    </button>
                  ))}
                  <Input
                    type="text"
                    inputMode="decimal"
                    placeholder="…"
                    value={customSlippage}
                    onChange={(e) => {
                      setCustomSlippage(e.target.value);
                      setSlippage("");
                    }}
                    aria-invalid={!!slippageError}
                    aria-label="Custom slippage percent"
                    className="w-12 h-6 px-2 text-[10px] font-mono"
                  />
                </div>
              </div>
              {slippageError && (
                <p role="alert" className="text-[11px] text-ask">
                  {slippageError}
                </p>
              )}
            </div>
          )}

          <div className="rounded-md border border-border bg-background/40 px-3 py-2.5 space-y-1.5 text-xs font-mono tabular-nums">
            <Row
              label="Premium"
              value={premiumUSD > 0 ? `$${fp(premiumUSD)}` : "-"}
            />
            <Row
              label={orderType === "Market" ? "Est. fill" : "Book bid / ask"}
              value={
                orderType === "Market"
                  ? refPrice
                    ? `$${fp(refPrice)} / ct`
                    : "-"
                  : estFillBid || estFillAsk
                    ? `$${estFillBid ? fp(estFillBid) : "-"} / $${estFillAsk ? fp(estFillAsk) : "-"}`
                    : "-"
              }
            />
            <Row
              label="Taker fee (0.05%)"
              value={premiumUSD > 0 ? `$${feeUSD.toFixed(4)}` : "-"}
            />
            {side === "bid" ? (
              <Row
                label="Max loss"
                value={premiumUSD > 0 ? `$${fp(premiumUSD + feeUSD)}` : "-"}
                hint="long options risk only the premium"
              />
            ) : (
              <Row
                label="Collateral locked"
                value={contracts > 0 && instrument.strike ? `$${fp(contracts * instrument.strike)}` : "-"}
                hint="fully collateralized at strike"
              />
            )}
            <div className="flex justify-between pt-1.5 border-t border-border">
              <span className="text-muted-foreground font-sans font-medium">
                Total {side === "bid" ? "cost" : "credit"}
              </span>
              <span className="text-foreground font-semibold">
                {premiumUSD > 0
                  ? `$${fp(side === "bid" ? premiumUSD + feeUSD : premiumUSD - feeUSD)}`
                  : "-"}
              </span>
            </div>
          </div>

          <div className="mt-auto space-y-2 pb-1">
            <Button
              onClick={() => void handleOrder()}
              disabled={loading || isInvalid}
              aria-label={`${side === "bid" ? "Buy" : "Sell"} ${contracts || ""} ${instrumentLabel}`}
              className={cn(
                "w-full h-12 rounded-md text-sm font-bold tracking-wide transition-all duration-150",
                side === "bid"
                  ? cn(
                      "bg-bid text-bid-foreground hover:bg-bid",
                      "shadow-[0_1px_0_0_color-mix(in_oklch,var(--bid),#fff_25%)_inset]",
                      "hover:shadow-[0_0_22px_-6px_var(--bid),0_1px_0_0_color-mix(in_oklch,var(--bid),#fff_25%)_inset]"
                    )
                  : cn(
                      "bg-ask text-ask-foreground hover:bg-ask",
                      "shadow-[0_1px_0_0_color-mix(in_oklch,var(--ask),#fff_25%)_inset]",
                      "hover:shadow-[0_0_22px_-6px_var(--ask),0_1px_0_0_color-mix(in_oklch,var(--ask),#fff_25%)_inset]"
                    ),
                "active:translate-y-px disabled:opacity-50"
              )}
            >
              {loading
                ? "Submitting…"
                : `${side === "bid" ? "Buy" : "Sell"} ${contracts > 0 ? `${contracts} × ` : ""}${instrumentLabel}`}
            </Button>
          </div>
        </div>
      ) : (
        <div className="flex-1 flex flex-col items-center justify-center gap-3 p-6 text-center">
          {!TRADING_ENABLED ? (
            <p className="text-[12px] text-muted-foreground max-w-[220px]">
              Trading is temporarily disabled — market data is live.
            </p>
          ) : !connected ? (
            <p className="text-[12px] text-muted-foreground max-w-[220px]">
              Connect a wallet to start trading.
            </p>
          ) : readiness.isLoading ? (
            <p className="text-[12px] text-muted-foreground">Checking your account…</p>
          ) : (
            <>
              <p className="text-[12px] text-muted-foreground max-w-[230px]">
                Enable trading to place orders. Deposits collateral and delegates
                your position in one signature.
              </p>
              <Button
                onClick={() => void handleEnableTrading()}
                disabled={enabling || !funded || !liveMarketAddress}
                className="w-full h-11 rounded-md text-sm font-bold tracking-wide"
                title={
                  !funded
                    ? "Get test USDC from the faucet (top right) first"
                    : !liveMarketAddress
                      ? "Waiting for a live market"
                      : "Deposits collateral and delegates your position — one signature"
                }
              >
                {enabling
                  ? "Enabling…"
                  : !funded
                    ? "Enable trading — faucet first ↗"
                    : "Enable trading"}
              </Button>
              {!funded && (
                <p className="text-[11px] text-muted-foreground max-w-[230px]">
                  Claim test USDC from the faucet (top right) first.
                </p>
              )}
            </>
          )}
        </div>
      )}
    </div>
  );
}

function Row({
  label,
  value,
  hint,
}: {
  label: string;
  value: string;
  hint?: string;
}) {
  return (
    <div className="flex justify-between gap-2">
      <span className="text-muted-foreground font-sans" title={hint}>
        {label}
      </span>
      <span className="text-foreground">{value}</span>
    </div>
  );
}
