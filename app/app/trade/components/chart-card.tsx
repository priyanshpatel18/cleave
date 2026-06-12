"use client";

import { RiLineChartLine } from "@remixicon/react";

import { Card, CardContent, CardHeader, CardTitle } from "@/components/ui/card";
import { Badge } from "@/components/ui/badge";
import { Skeleton } from "@/components/ui/skeleton";
import { cn } from "@/lib/utils";
import { usePythPrice } from "@/components/providers/pyth-price-provider";

/**
 * Spot header reads the live Pyth Lazer SOL/USD push feed on the
 * MagicBlock devnet ER (see `docs/oracles/README.md`). The candle
 * renderer itself is still a follow-up — only the spot read is wired.
 */
export function ChartCard() {
  const { price, status } = usePythPrice();
  return (
    <Card className="flex h-full flex-col">
      <CardHeader className="flex flex-row items-center justify-between border-b">
        <div className="flex flex-col gap-0.5">
          <CardTitle className="flex items-center gap-2">
            <RiLineChartLine className="size-3.5 text-muted-foreground" />
            SOL / USD
          </CardTitle>
          <div className="flex items-center gap-2 text-[0.6875rem]">
            <span className="num text-lg font-semibold leading-none">
              {price !== null
                ? price.toLocaleString("en-US", {
                    minimumFractionDigits: 2,
                    maximumFractionDigits: 2,
                  })
                : "-"}
            </span>
            <span
              className={cn(
                "inline-flex items-center gap-1 text-muted-foreground",
                status === "live" && "text-[color:var(--bid)]",
                status === "error" && "text-destructive"
              )}
            >
              <span
                className={cn(
                  "size-1.5 rounded-full bg-current",
                  status === "live" && "animate-pulse"
                )}
              />
              {status === "live"
                ? "live"
                : status === "connecting"
                  ? "connecting"
                  : "feed error"}
            </span>
          </div>
        </div>
        <div className="flex items-center gap-1">
          {(["1m", "5m", "15m", "1h", "4h", "1d"] as const).map((tf) => (
            <Badge
              key={tf}
              variant={tf === "5m" ? "secondary" : "outline"}
              className="num cursor-pointer"
            >
              {tf}
            </Badge>
          ))}
        </div>
      </CardHeader>
      <CardContent className="flex-1 p-0">
        <div className="relative h-full min-h-[260px] w-full">
          <Skeleton className="absolute inset-0 rounded-none opacity-40" />
          <div
            aria-hidden
            className="absolute inset-0 bg-[linear-gradient(to_right,var(--chart-grid)_1px,transparent_1px),linear-gradient(to_bottom,var(--chart-grid)_1px,transparent_1px)] bg-[size:48px_32px]"
          />
          <div className="absolute inset-0 flex items-center justify-center">
            <span className="rounded-md border border-border bg-card/70 px-2 py-1 text-[0.6875rem] text-muted-foreground backdrop-blur-sm">
              live spot wired via Pyth Lazer — candle chart deferred
            </span>
          </div>
        </div>
      </CardContent>
    </Card>
  );
}
