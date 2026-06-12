"use client";

import { useEffect, useMemo, useState } from "react";

import {
  Table,
  TableBody,
  TableCell,
  TableHead,
  TableHeader,
  TableRow,
} from "@/components/ui/table";
import {
  Select,
  SelectContent,
  SelectItem,
  SelectTrigger,
  SelectValue,
} from "@/components/ui/select";
import { cn } from "@/lib/utils";
import {
  setActiveInstrument,
  useActiveInstrument,
  useActiveMarket,
  useLiveMarketRows,
} from "@/lib/cleave/markets";
import { subscribeBook, subscribeTicker } from "@/lib/cleave/gateway";
import { usePythPrice } from "@/components/providers/pyth-price-provider";

/**
 * LIVE option chain: one row per strike of the active expiry, call side left,
 * put side right. Bid/ask come from each instrument's gateway book stream,
 * mark + IV from its ticker. Clicking a side selects that instrument — the
 * order book, depth, and ticket all follow.
 */

type Quote = {
  bid: number | null;
  ask: number | null;
  mark: number | null;
  ivBps: number | null;
};

const EMPTY_QUOTE: Quote = { bid: null, ask: null, mark: null, ivBps: null };

/** Live quote for one wire market index from the shared gateway socket. */
function useQuote(idx: number | null): Quote {
  const [q, setQ] = useState<Quote>(EMPTY_QUOTE);
  useEffect(() => {
    if (idx === null) {
      setQ(EMPTY_QUOTE);
      return;
    }
    setQ(EMPTY_QUOTE);
    const unsubBook = subscribeBook(idx, (book) => {
      setQ((prev) => ({
        ...prev,
        bid: book.bids[0] ? Number(book.bids[0].price) / 1e6 : null,
        ask: book.asks[0] ? Number(book.asks[0].price) / 1e6 : null,
      }));
    });
    const unsubTicker = subscribeTicker(idx, (t) => {
      setQ((prev) => ({
        ...prev,
        mark: t.markPrice > 0n ? Number(t.markPrice) / 1e6 : null,
        ivBps: t.ivBps > 0 ? t.ivBps : null,
      }));
    });
    return () => {
      unsubBook();
      unsubTicker();
    };
  }, [idx]);
  return q;
}

const px = (n: number | null) => (n === null ? "-" : n.toFixed(2));
const iv = (bps: number | null) =>
  bps === null ? "-" : `${(bps / 100).toFixed(0)}%`;

function SideCells({
  quote,
  selected,
  onSelect,
  align,
}: {
  quote: Quote;
  selected: boolean;
  onSelect: () => void;
  align: "left" | "right";
}) {
  const cells =
    align === "left"
      ? ([
          ["iv", iv(quote.ivBps)],
          ["mark", px(quote.mark)],
          ["bid", px(quote.bid)],
          ["ask", px(quote.ask)],
        ] as const)
      : ([
          ["bid", px(quote.bid)],
          ["ask", px(quote.ask)],
          ["mark", px(quote.mark)],
          ["iv", iv(quote.ivBps)],
        ] as const);
  return (
    <>
      {cells.map(([key, value]) => (
        <TableCell
          key={key}
          onClick={onSelect}
          className={cn(
            "cursor-pointer text-right font-mono tabular-nums",
            key === "bid" && "text-bid",
            key === "ask" && "text-ask",
            (key === "iv" || key === "mark") && "text-muted-foreground",
            selected && "bg-primary/10"
          )}
        >
          {value}
        </TableCell>
      ))}
    </>
  );
}

function ChainRow({
  strike,
  callIdx,
  putIdx,
  isAtm,
  selectedKind,
}: {
  strike: number;
  callIdx: number | null;
  putIdx: number | null;
  isAtm: boolean;
  selectedKind: "call" | "put" | null;
}) {
  const call = useQuote(callIdx);
  const put = useQuote(putIdx);
  return (
    <TableRow className={cn(isAtm && "bg-muted/40")}>
      <SideCells
        quote={call}
        align="left"
        selected={selectedKind === "call"}
        onSelect={() => setActiveInstrument({ strike, kind: "call" })}
      />
      <TableCell className="text-center font-mono font-semibold tabular-nums">
        {strike}
        {isAtm && (
          <span className="ml-1 text-[0.625rem] text-muted-foreground">
            ATM
          </span>
        )}
      </TableCell>
      <SideCells
        quote={put}
        align="right"
        selected={selectedKind === "put"}
        onSelect={() => setActiveInstrument({ strike, kind: "put" })}
      />
    </TableRow>
  );
}

export function OptionChain() {
  const { market, markets, setMarketId } = useActiveMarket();
  const instrument = useActiveInstrument();
  const rows = useLiveMarketRows();
  const { price: spot } = usePythPrice();

  const expiry = Number(market.expiryUnixTs);

  // (strike, kind) -> wire idx for the active expiry.
  const idxOf = useMemo(() => {
    const map = new Map<string, number>();
    for (const r of rows ?? []) {
      if (r.expiry_ts !== expiry || typeof r.market_idx !== "number") continue;
      map.set(`${Number(r.strike) / 1e6}:${r.kind}`, r.market_idx);
    }
    return map;
  }, [rows, expiry]);

  const atm = useMemo(() => {
    if (spot === null || market.strikes.length === 0) return null;
    return market.strikes.reduce((best, s) =>
      Math.abs(s - spot) < Math.abs(best - spot) ? s : best
    );
  }, [spot, market.strikes]);

  return (
    <div className="flex h-full flex-col overflow-hidden bg-background">
      <div className="flex h-9 shrink-0 items-center justify-between border-b border-border bg-card px-3">
        <span className="font-mono text-[0.625rem] uppercase tracking-[0.15em] text-muted-foreground">
          Calls · SOL options · Puts
        </span>
        <Select value={market.id} onValueChange={setMarketId}>
          <SelectTrigger className="h-6 min-w-[180px] font-mono text-xs">
            <SelectValue placeholder="Expiry" />
          </SelectTrigger>
          <SelectContent>
            {markets.map((m) => (
              <SelectItem key={m.id} value={m.id}>
                <span className="num">{m.label}</span>
              </SelectItem>
            ))}
          </SelectContent>
        </Select>
      </div>
      <div className="min-h-0 flex-1 overflow-y-auto">
        <Table>
          <TableHeader>
            <TableRow>
              <TableHead className="text-right">IV</TableHead>
              <TableHead className="text-right">Mark</TableHead>
              <TableHead className="text-right">Bid</TableHead>
              <TableHead className="text-right">Ask</TableHead>
              <TableHead className="text-center font-semibold">
                Strike
              </TableHead>
              <TableHead className="text-right">Bid</TableHead>
              <TableHead className="text-right">Ask</TableHead>
              <TableHead className="text-right">Mark</TableHead>
              <TableHead className="text-right">IV</TableHead>
            </TableRow>
          </TableHeader>
          <TableBody>
            {market.strikes.map((strike) => (
              <ChainRow
                key={strike}
                strike={strike}
                callIdx={idxOf.get(`${strike}:0`) ?? null}
                putIdx={idxOf.get(`${strike}:1`) ?? null}
                isAtm={strike === atm}
                selectedKind={
                  instrument.strike === strike ? instrument.kind : null
                }
              />
            ))}
          </TableBody>
        </Table>
        {market.strikes.length === 0 && (
          <p className="p-4 text-muted-foreground">
            No listed strikes for this expiry yet — the lister creates the
            next series on the hour.
          </p>
        )}
      </div>
    </div>
  );
}

export default OptionChain;
