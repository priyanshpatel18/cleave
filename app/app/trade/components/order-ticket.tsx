"use client";

import { useEffect, useState } from "react";
import { useWallet } from "@solana/wallet-adapter-react";
import { toast } from "sonner";

import {
  Card,
  CardContent,
  CardHeader,
  CardTitle,
} from "@/components/ui/card";
import { Tabs, TabsList, TabsTrigger, TabsContent } from "@/components/ui/tabs";
import { RadioGroup, RadioGroupItem } from "@/components/ui/radio-group";
import { Input } from "@/components/ui/input";
import { Label } from "@/components/ui/label";
import { Button } from "@/components/ui/button";
import {
  Select,
  SelectContent,
  SelectItem,
  SelectTrigger,
  SelectValue,
} from "@/components/ui/select";
import { Separator } from "@/components/ui/separator";
import { cn } from "@/lib/utils";
import {
  setActiveInstrument,
  useActiveBookMarket,
  useActiveMarket,
} from "@/lib/cleave/markets";
import { TRADING_ENABLED } from "@/lib/cleave/config";
import {
  submitInitTraderAccount,
  submitPlaceOrder,
  useTraderAccount,
  type PlaceOrderInput,
} from "@/lib/cleave/order";

type Side = "buy" | "sell";
type OptionType = "call" | "put";
type OrderType = "limit" | "market";

/**
 * Order ticket — buy / sell · call / put · strike · limit / market ·
 * size · price · valid_until_slot.
 *
 * Submit semantics:
 *
 *   1. If the connected wallet does not yet have a TraderAccount for
 *      the active market, the submit button initializes one (real
 *      `init_trader_account` instruction → BASE layer).
 *   2. Otherwise, we attempt `submitPlaceOrder`, which currently throws
 *      a "not in IDL yet" error — wired so the failure surfaces in dev.
 */
export function OrderTicket() {
  const wallet = useWallet();
  const { market } = useActiveMarket();
  const liveMarketAddress = useActiveBookMarket()?.address ?? null;
  const traderAccountQ = useTraderAccount(wallet, market);

  const [side, setSide] = useState<Side>("buy");
  const [optionType, setOptionType] = useState<OptionType>("call");
  const [strike, setStrike] = useState<string>(
    market.strikes[Math.floor(market.strikes.length / 2)]?.toString() ?? "200"
  );
  const [orderType, setOrderType] = useState<OrderType>("limit");
  const [size, setSize] = useState<string>("1");
  const [price, setPrice] = useState<string>("7.40");
  const [validUntilSlot, setValidUntilSlot] = useState<string>("");
  const [submitting, setSubmitting] = useState(false);

  // The gateway book/ticker panels stream whatever is published here.
  useEffect(() => {
    setActiveInstrument({
      strike: parseFloat(strike) || null,
      kind: optionType,
    });
  }, [strike, optionType]);

  const margin = (() => {
    const s = parseFloat(size) || 0;
    const p = parseFloat(price) || 0;
    return (s * p).toFixed(2);
  })();

  const isConnected = wallet.connected && wallet.publicKey;
  const hasTraderAccount = Boolean(traderAccountQ.data);

  async function onInitTraderAccount() {
    if (!TRADING_ENABLED) return;
    if (!isConnected) {
      toast.error("Connect a wallet first");
      return;
    }
    setSubmitting(true);
    try {
      if (!liveMarketAddress) throw new Error("no live market yet");
      const sig = await submitInitTraderAccount(wallet, liveMarketAddress);
      toast.success("Trader account initialized", { description: sig });
      void traderAccountQ.refetch();
    } catch (err) {
      toast.error("Init trader account failed", {
        description: err instanceof Error ? err.message : String(err),
      });
    } finally {
      setSubmitting(false);
    }
  }

  async function onSubmit(e: React.FormEvent) {
    e.preventDefault();
    if (!TRADING_ENABLED) return;
    if (!isConnected) {
      toast.error("Connect a wallet first");
      return;
    }
    setSubmitting(true);
    try {
      if (!liveMarketAddress) throw new Error("no live market yet");
      if (!hasTraderAccount) {
        const sig = await submitInitTraderAccount(wallet, liveMarketAddress);
        toast.success("Trader account initialized", { description: sig });
        void traderAccountQ.refetch();
        return;
      }
      const input: PlaceOrderInput = {
        side,
        optionType,
        strike: parseFloat(strike) || 0,
        orderType,
        size: parseFloat(size) || 0,
        limitPrice: orderType === "limit" ? parseFloat(price) || 0 : undefined,
        validUntilSlot: validUntilSlot ? BigInt(validUntilSlot) : undefined,
      };
      const sig = await submitPlaceOrder(wallet, liveMarketAddress, input);
      toast.success("Order placed", { description: sig });
    } catch (err) {
      toast.error("Order failed", {
        description: err instanceof Error ? err.message : String(err),
      });
    } finally {
      setSubmitting(false);
    }
  }

  return (
    <Card className="flex h-full flex-col">
      <CardHeader className="border-b">
        <CardTitle>Order ticket</CardTitle>
      </CardHeader>
      <CardContent className="flex flex-1 flex-col gap-3">
        {isConnected && !traderAccountQ.isLoading && !hasTraderAccount ? (
          <div className="flex flex-col gap-2 rounded-md border border-dashed border-border bg-muted/30 p-2.5">
            <span className="text-[0.6875rem] text-muted-foreground">
              You don&apos;t have a trader account for this market yet.
            </span>
            <Button
              variant="outline"
              size="sm"
              onClick={() => void onInitTraderAccount()}
              disabled={submitting || !TRADING_ENABLED}
            >
              {submitting ? "Initializing…" : "Initialize trader account"}
            </Button>
          </div>
        ) : null}

        <Tabs value={side} onValueChange={(v) => setSide(v as Side)}>
          <TabsList className="w-full">
            <TabsTrigger
              value="buy"
              className={cn(
                "flex-1",
                side === "buy" &&
                  "data-state-active:!bg-[color:var(--bid)] data-state-active:!text-[color:var(--bid-foreground)]"
              )}
            >
              Buy
            </TabsTrigger>
            <TabsTrigger
              value="sell"
              className={cn(
                "flex-1",
                side === "sell" &&
                  "data-state-active:!bg-[color:var(--ask)] data-state-active:!text-[color:var(--ask-foreground)]"
              )}
            >
              Sell
            </TabsTrigger>
          </TabsList>

          <TabsContent value={side} className="mt-3 flex flex-col gap-3">
            <form onSubmit={onSubmit} className="flex flex-col gap-3">
              <div className="flex flex-col gap-1.5">
                <Label className="text-[0.6875rem] text-muted-foreground">
                  Option type
                </Label>
                <RadioGroup
                  value={optionType}
                  onValueChange={(v) => setOptionType(v as OptionType)}
                  className="grid grid-cols-2 gap-2"
                >
                  <Label
                    htmlFor="opt-call"
                    className="flex cursor-pointer items-center gap-2 rounded-md border border-border bg-background px-2.5 py-2 has-[[data-state=checked]]:border-primary has-[[data-state=checked]]:bg-primary/5"
                  >
                    <RadioGroupItem id="opt-call" value="call" />
                    <span>Call</span>
                  </Label>
                  <Label
                    htmlFor="opt-put"
                    className="flex cursor-pointer items-center gap-2 rounded-md border border-border bg-background px-2.5 py-2 has-[[data-state=checked]]:border-primary has-[[data-state=checked]]:bg-primary/5"
                  >
                    <RadioGroupItem id="opt-put" value="put" />
                    <span>Put</span>
                  </Label>
                </RadioGroup>
              </div>

              <div className="flex flex-col gap-1.5">
                <Label className="text-[0.6875rem] text-muted-foreground">
                  Strike
                </Label>
                <Select value={strike} onValueChange={setStrike}>
                  <SelectTrigger className="num w-full">
                    <SelectValue />
                  </SelectTrigger>
                  <SelectContent>
                    {market.strikes.map((s) => (
                      <SelectItem key={s} value={s.toString()}>
                        <span className="num">{s}</span>
                      </SelectItem>
                    ))}
                  </SelectContent>
                </Select>
              </div>

              <div className="flex flex-col gap-1.5">
                <Label className="text-[0.6875rem] text-muted-foreground">
                  Order type
                </Label>
                <Tabs
                  value={orderType}
                  onValueChange={(v) => setOrderType(v as OrderType)}
                >
                  <TabsList className="w-full">
                    <TabsTrigger value="limit" className="flex-1">
                      Limit
                    </TabsTrigger>
                    <TabsTrigger value="market" className="flex-1">
                      Market
                    </TabsTrigger>
                  </TabsList>
                </Tabs>
              </div>

              <div className="flex flex-col gap-1.5">
                <Label
                  htmlFor="size"
                  className="text-[0.6875rem] text-muted-foreground"
                >
                  Size (contracts)
                </Label>
                <Input
                  id="size"
                  type="number"
                  inputMode="decimal"
                  min="0"
                  step="0.1"
                  value={size}
                  onChange={(e) => setSize(e.target.value)}
                  className="num"
                />
              </div>

              {orderType === "limit" ? (
                <div className="flex flex-col gap-1.5">
                  <Label
                    htmlFor="price"
                    className="text-[0.6875rem] text-muted-foreground"
                  >
                    Limit price (USDC)
                  </Label>
                  <Input
                    id="price"
                    type="number"
                    inputMode="decimal"
                    min="0"
                    step="0.01"
                    value={price}
                    onChange={(e) => setPrice(e.target.value)}
                    className="num"
                  />
                </div>
              ) : null}

              <div className="flex flex-col gap-1.5">
                <Label
                  htmlFor="valid-until"
                  className="text-[0.6875rem] text-muted-foreground"
                >
                  Valid until slot (optional)
                </Label>
                <Input
                  id="valid-until"
                  type="number"
                  inputMode="numeric"
                  min="0"
                  placeholder="e.g. 312840129"
                  value={validUntilSlot}
                  onChange={(e) => setValidUntilSlot(e.target.value)}
                  className="num"
                />
              </div>

              <Separator />

              <div className="flex items-center justify-between text-[0.6875rem]">
                <span className="text-muted-foreground">Estimated margin</span>
                <span className="num font-semibold">{margin} USDC</span>
              </div>

              <Button
                type="submit"
                size="lg"
                disabled={submitting || !TRADING_ENABLED}
                className={cn(
                  "w-full",
                  side === "buy"
                    ? "!bg-[color:var(--bid)] !text-[color:var(--bid-foreground)] hover:!bg-[color:var(--bid)]/85"
                    : "!bg-[color:var(--ask)] !text-[color:var(--ask-foreground)] hover:!bg-[color:var(--ask)]/85"
                )}
              >
                {!TRADING_ENABLED
                  ? "Trading disabled"
                  : submitting
                    ? "Submitting…"
                    : !hasTraderAccount
                      ? "Initialize trader account"
                      : `${side === "buy" ? "Buy" : "Sell"} ${optionType.toUpperCase()} ${strike}`}
              </Button>
              {!TRADING_ENABLED && (
                <p className="text-center text-[0.6875rem] text-muted-foreground">
                  Trading is temporarily disabled — market data is live
                </p>
              )}
            </form>
          </TabsContent>
        </Tabs>
      </CardContent>
    </Card>
  );
}
