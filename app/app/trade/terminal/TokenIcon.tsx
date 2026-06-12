"use client";

import Image from "next/image";
import { cn } from "@/lib/utils";

const ICONS: Record<string, string> = {
  SOL: "/SOL.png",
  USDC: "/USDC.png",
};

export function TokenIcon({
  symbol,
  size = 16,
  className,
}: {
  symbol: string;
  size?: number;
  className?: string;
}) {
  const src = ICONS[symbol.toUpperCase()];
  if (!src) return null;
  return (
    <Image
      src={src}
      alt={symbol}
      width={size}
      height={size}
      className={cn("rounded-full object-contain", className)}
    />
  );
}

// Overlapping base/quote pair glyph, e.g. SOL over USDC.
export function PairIcon({
  base,
  quote,
  size = 18,
}: {
  base: string;
  quote: string;
  size?: number;
}) {
  return (
    <div className="flex items-center">
      <TokenIcon symbol={base} size={size} className="ring-1 ring-background" />
      <TokenIcon
        symbol={quote}
        size={size}
        className="-ml-1.5 ring-1 ring-background"
      />
    </div>
  );
}
