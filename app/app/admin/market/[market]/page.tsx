"use client";

/**
 * Live detail for one market.
 *
 * Realtime sources:
 *  - Gateway WS ticker (MagicBlock ER account stream): spot, mark, IV,
 *    greeks, ER slot - updates the moment the ER applies a write.
 *  - venue_health via REST (1s): oracle age, TWAP cover, commit lag,
 *    base slot, OI.
 *  - Transactions: ONE getSignaturesForAddress backfill per layer, then the
 *    gateway's /admin/txs/stream SSE (logsSubscribe on ER + base) pushes
 *    each new tx as the validators land it - no polling anywhere.
 *  - A 1s wall clock drives the expiry countdown and every "ago" value.
 */

import { useEffect, useMemo, useState } from "react";
import Link from "next/link";
import { useParams } from "next/navigation";
import { useQuery } from "@tanstack/react-query";

import { Header } from "@/components/header";
import AdminGate from "@/app/admin/AdminGate";
import {
  fetchVenueHealthHistory,
  fetchWireIndices,
  gatewayHttpUrl,
} from "@/lib/cleave/admin";
import { subscribeTicker } from "@/lib/cleave/gateway";
import type { Ticker } from "@/lib/cleave/wire";
import { createBaseRpc, createErRpc } from "@/lib/solana/kit";
import { clusterEndpoints } from "@/lib/solana/cluster";
import { address } from "@solana/kit";
import { Badge } from "@/components/ui/badge";
import { Button } from "@/components/ui/button";
import {
  Card,
  CardContent,
  CardDescription,
  CardHeader,
  CardTitle,
} from "@/components/ui/card";
import {
  Table,
  TableBody,
  TableCell,
  TableHead,
  TableHeader,
  TableRow,
} from "@/components/ui/table";
import { Skeleton } from "@/components/ui/skeleton";
import {
  MIN_TWAP_SAMPLES,
  StatusDot,
  ago,
  contracts,
  lifecycle,
  oracleStatus,
  twapStatus,
  usd,
} from "@/app/admin/shared";

const TX_FETCH_LIMIT = 200;
const TX_KEEP_MAX = 2_000;
const PAGE_SIZE = 15;

/** Wall clock ticking every second - drives countdown + ages. */
function useNow(): number {
  const [now, setNow] = useState(() => Math.floor(Date.now() / 1000));
  useEffect(() => {
    const id = setInterval(() => setNow(Math.floor(Date.now() / 1000)), 1000);
    return () => clearInterval(id);
  }, []);
  return now;
}

/** HH:MM:SS countdown to expiry. */
function countdown(expiryTs: number, now: number): string {
  const d = Math.max(0, expiryTs - now);
  const h = Math.floor(d / 3600);
  const m = Math.floor((d % 3600) / 60);
  const s = d % 60;
  return [h, m, s].map((v) => String(v).padStart(2, "0")).join(":");
}

interface TxRow {
  signature: string;
  slot: number;
  blockTime: number | null;
  failed: boolean;
  layer: "ER" | "base";
}

/** One event from the gateway's /admin/txs/stream. */
interface TxStreamEvent {
  signature: string;
  slot: number;
  failed: boolean;
  layer: "ER" | "base";
  market: string;
  ts: number;
}

/**
 * Merged transaction feed for the market address from both layers. One
 * RPC backfill per layer for history, then live events stream in over SSE
 * (the gateway holds logsSubscribe on ER + base) - the DB and RPCs are
 * never polled. The ER carries the hot path (cranks, greeks, fills), base
 * carries listing / oracle samples / settlement.
 */
function useMarketTransactions(market: string): {
  txs: TxRow[];
  loaded: boolean;
  streaming: boolean;
} {
  const [txs, setTxs] = useState<Map<string, TxRow>>(new Map());
  const [loaded, setLoaded] = useState(false);
  const [streaming, setStreaming] = useState(false);

  useEffect(() => {
    if (!market) return;
    let cancelled = false;
    setTxs(new Map());
    setLoaded(false);
    setStreaming(false);
    const addr = address(market);

    const merge = (rows: TxRow[]) => {
      if (cancelled || rows.length === 0) return;
      setTxs((prev) => {
        const next = new Map(prev);
        for (const r of rows) next.set(r.signature, r);
        // Cap memory on long-lived pages: drop the oldest beyond the max.
        if (next.size > TX_KEEP_MAX) {
          const sorted = [...next.values()].sort(
            (a, b) => (b.blockTime ?? 0) - (a.blockTime ?? 0) || b.slot - a.slot
          );
          return new Map(sorted.slice(0, TX_KEEP_MAX).map((r) => [r.signature, r]));
        }
        return next;
      });
    };

    // One-shot history backfill per layer.
    const backfill = async (layer: "ER" | "base") => {
      const rpc = layer === "ER" ? createErRpc() : createBaseRpc();
      const sigs = await rpc
        .getSignaturesForAddress(addr, { limit: TX_FETCH_LIMIT })
        .send();
      merge(
        sigs.map((s) => ({
          signature: s.signature,
          slot: Number(s.slot),
          blockTime: s.blockTime === null ? null : Number(s.blockTime),
          failed: s.err !== null,
          layer,
        }))
      );
    };
    void Promise.allSettled([backfill("ER"), backfill("base")]).then(() => {
      if (!cancelled) setLoaded(true);
    });

    // Live events, pushed by the gateway as the validators land them.
    const base = gatewayHttpUrl();
    if (!base) return;
    const es = new EventSource(
      `${base}/admin/txs/stream?market=${encodeURIComponent(market)}`
    );
    const toRow = (e: TxStreamEvent): TxRow => ({
      signature: e.signature,
      slot: e.slot,
      blockTime: e.ts,
      failed: e.failed,
      layer: e.layer,
    });
    es.addEventListener("snapshot", (ev) => {
      try {
        const events = JSON.parse((ev as MessageEvent).data) as TxStreamEvent[];
        merge(events.map(toRow));
        setStreaming(true);
      } catch {
        /* skip malformed frame */
      }
    });
    es.addEventListener("tx", (ev) => {
      try {
        merge([toRow(JSON.parse((ev as MessageEvent).data) as TxStreamEvent)]);
        setStreaming(true);
      } catch {
        /* skip malformed frame */
      }
    });
    es.onerror = () => setStreaming(false); // EventSource auto-reconnects

    return () => {
      cancelled = true;
      es.close();
    };
  }, [market]);

  const list = useMemo(
    () =>
      [...txs.values()].sort(
        (a, b) => (b.blockTime ?? 0) - (a.blockTime ?? 0) || b.slot - a.slot
      ),
    [txs]
  );
  return { txs: list, loaded, streaming };
}

function txExplorerUrl(t: TxRow): string {
  if (t.layer === "base") {
    return `https://explorer.solana.com/tx/${t.signature}?cluster=devnet`;
  }
  return `https://explorer.solana.com/tx/${t.signature}?cluster=custom&customUrl=${encodeURIComponent(
    clusterEndpoints.erRpcUrl
  )}`;
}

function Stat({ label, value }: { label: string; value: React.ReactNode }) {
  return (
    <div className="flex flex-col gap-0.5 font-mono text-xs tabular-nums">
      <span className="text-[0.625rem] uppercase tracking-[0.12em] text-muted-foreground">
        {label}
      </span>
      <span>{value}</span>
    </div>
  );
}

function MarketDetail({ market }: { market: string }) {
  const configured = gatewayHttpUrl() !== null;
  const now = useNow();
  const [page, setPage] = useState(0);

  // Realtime ticker straight off the gateway's ER websocket feed.
  const indicesQ = useQuery({
    queryKey: ["admin", "wire-indices"],
    queryFn: fetchWireIndices,
    refetchInterval: 60_000,
    enabled: configured,
  });
  const wireIdx =
    indicesQ.data?.find((m) => m.market === market)?.market_idx ?? null;
  const [ticker, setTicker] = useState<Ticker | null>(null);
  useEffect(() => {
    if (wireIdx === null) return;
    setTicker(null);
    return subscribeTicker(wireIdx, setTicker);
  }, [wireIdx]);

  const historyQ = useQuery({
    queryKey: ["admin", "market-history", market],
    queryFn: () => fetchVenueHealthHistory(market, Math.floor(Date.now() / 1000) - 600),
    refetchInterval: 1_000,
    enabled: configured,
  });
  const latest = historyQ.data?.[0] ?? null;

  const meta = indicesQ.data?.find((m) => m.market === market);
  const { txs, loaded: txsLoaded, streaming } = useMarketTransactions(market);

  const pages = Math.max(1, Math.ceil(txs.length / PAGE_SIZE));
  const pageRows = txs.slice(page * PAGE_SIZE, (page + 1) * PAGE_SIZE);
  useEffect(() => {
    if (page >= pages) setPage(pages - 1);
  }, [page, pages]);

  // Realtime-first values: WS ticker beats the 1s monitor sample.
  const spot = ticker ? `$${usd(ticker.spot.toString())}` : latest ? `$${usd(latest.spot)}` : "-";
  const mark = ticker
    ? `$${usd(ticker.markPrice.toString(), 4)}`
    : latest
      ? `$${usd(latest.mark_price, 4)}`
      : "-";
  const iv = ticker
    ? `${(ticker.ivBps / 100).toFixed(0)}%`
    : latest?.iv_bps != null
      ? `${(latest.iv_bps / 100).toFixed(0)}%`
      : "-";
  const erSlot = ticker
    ? Number(ticker.slot)
    : latest
      ? latest.er_slot
      : null;
  const greek = (v: bigint) => (Number(v) / 1e6).toFixed(4);
  const expiryTs = latest?.expiry_ts ?? meta?.expiry_ts ?? null;

  return (
    <div className="flex min-h-0 flex-1 flex-col gap-3 overflow-hidden p-4 sm:p-6">
      <div className="flex shrink-0 flex-wrap items-baseline justify-between gap-2">
        <div className="flex flex-wrap items-center gap-2">
          <h1 className="font-heading text-lg font-semibold">
            {meta ? `${meta.kind === 0 ? "CALL" : "PUT"} $${usd(meta.strike, 0)}` : "Market"}
          </h1>
          {latest && (
            <Badge variant="outline" className="gap-1.5 font-mono text-[0.625rem]">
              <StatusDot status={lifecycle(latest, now).status} />
              {lifecycle(latest, now).label}
            </Badge>
          )}
          <span className="inline-flex items-center gap-1.5 font-mono text-[0.625rem] text-muted-foreground">
            <StatusDot status={ticker ? "ok" : "warn"} />
            {ticker ? "ER stream live" : "awaiting ER stream"}
          </span>
        </div>
        <Link
          href="/admin"
          className="font-mono text-xs text-muted-foreground underline-offset-4 hover:text-foreground hover:underline"
        >
          ← venue health
        </Link>
      </div>

      <code className="w-fit shrink-0 rounded-sm bg-secondary px-2 py-1 font-mono text-xs break-all">
        {market}
      </code>

      {/* Hero: the numbers that move every second */}
      <div className="grid shrink-0 grid-cols-2 gap-3 lg:grid-cols-4">
        <Card size="sm">
          <CardHeader>
            <CardDescription className="font-mono text-[0.625rem] uppercase tracking-[0.15em]">
              Expires in
            </CardDescription>
            <CardTitle className="font-mono text-2xl tabular-nums">
              {expiryTs === null ? "-" : countdown(expiryTs, now)}
            </CardTitle>
            {expiryTs !== null && (
              <CardDescription className="font-mono">
                {new Date(expiryTs * 1000).toISOString().slice(0, 16).replace("T", " ")} UTC
              </CardDescription>
            )}
          </CardHeader>
        </Card>
        <Card size="sm">
          <CardHeader>
            <CardDescription className="font-mono text-[0.625rem] uppercase tracking-[0.15em]">
              Spot
            </CardDescription>
            <CardTitle className="font-mono text-2xl tabular-nums">{spot}</CardTitle>
            <CardDescription className="font-mono">SOL/USD · Pyth</CardDescription>
          </CardHeader>
        </Card>
        <Card size="sm">
          <CardHeader>
            <CardDescription className="font-mono text-[0.625rem] uppercase tracking-[0.15em]">
              Mark
            </CardDescription>
            <CardTitle className="font-mono text-2xl tabular-nums">{mark}</CardTitle>
            <CardDescription className="font-mono">IV {iv}</CardDescription>
          </CardHeader>
        </Card>
        <Card size="sm">
          <CardHeader>
            <CardDescription className="font-mono text-[0.625rem] uppercase tracking-[0.15em]">
              ER slot
            </CardDescription>
            <CardTitle className="font-mono text-2xl tabular-nums">
              {erSlot === null ? "-" : erSlot.toLocaleString("en-US")}
            </CardTitle>
            <CardDescription className="font-mono">
              base {latest ? latest.base_slot.toLocaleString("en-US") : "-"}
            </CardDescription>
          </CardHeader>
        </Card>
      </div>

      <Card size="sm" className="shrink-0">
        <CardContent>
          <div className="grid grid-cols-2 gap-x-6 gap-y-3 sm:grid-cols-4 lg:grid-cols-8">
            <Stat
              label="Delta"
              value={ticker ? greek(ticker.delta) : "-"}
            />
            <Stat label="Gamma" value={ticker ? greek(ticker.gamma) : "-"} />
            <Stat label="Vega" value={ticker ? greek(ticker.vega) : "-"} />
            <Stat label="Theta" value={ticker ? greek(ticker.theta) : "-"} />
            <Stat
              label="OI long / short"
              value={latest ? `${contracts(latest.oi_long)} / ${contracts(latest.oi_short)}` : "-"}
            />
            <Stat
              label="Oracle age"
              value={
                latest ? (
                  <span className="inline-flex items-center gap-1.5">
                    <StatusDot status={oracleStatus(latest)} />
                    {ago(latest.oracle_age_secs)}
                  </span>
                ) : (
                  "-"
                )
              }
            />
            <Stat
              label="TWAP cover"
              value={
                latest ? (
                  <span className="inline-flex items-center gap-1.5">
                    <StatusDot status={twapStatus(latest)} />
                    {latest.oracle_samples_window ?? "-"} / {MIN_TWAP_SAMPLES}
                  </span>
                ) : (
                  "-"
                )
              }
            />
            <Stat
              label="Commit lag"
              value={
                latest === null
                  ? "-"
                  : latest.commit_lag_slots === null
                    ? "not in ER"
                    : `${latest.commit_lag_slots} slots · ${latest.fills_since_commit ?? 0} fills`
              }
            />
          </div>
        </CardContent>
      </Card>

      <Card size="sm" className="flex min-h-0 flex-1 flex-col">
        <CardHeader className="shrink-0">
          <CardTitle className="flex items-center gap-2 text-sm">
            Transactions
            <span className="inline-flex items-center gap-1.5 font-mono text-[0.625rem] font-normal text-muted-foreground">
              <StatusDot status={streaming ? "ok" : "warn"} />
              {streaming ? "streaming" : "backfill only"}
            </span>
          </CardTitle>
          <CardDescription>
            every transaction touching this market - MagicBlock ER (cranks, marks, fills) +
            Solana base (listing, oracle samples, settlement) · pushed live by the validators
          </CardDescription>
        </CardHeader>
        <CardContent className="flex min-h-0 flex-1 flex-col px-0">
          {!txsLoaded ? (
            <div className="flex flex-col gap-2 px-4">
              <Skeleton className="h-8 w-full" />
              <Skeleton className="h-8 w-full" />
            </div>
          ) : txs.length === 0 ? (
            <p className="px-4 text-muted-foreground">No transactions found yet.</p>
          ) : (
            <>
              <div className="min-h-0 flex-1 overflow-y-auto">
                <Table>
                <TableHeader>
                  <TableRow>
                    <TableHead>Signature</TableHead>
                    <TableHead>Layer</TableHead>
                    <TableHead className="text-right">Slot</TableHead>
                    <TableHead>Age</TableHead>
                    <TableHead>Status</TableHead>
                  </TableRow>
                </TableHeader>
                <TableBody>
                  {pageRows.map((t) => (
                    <TableRow key={t.signature}>
                      <TableCell className="font-mono">
                        <a
                          href={txExplorerUrl(t)}
                          target="_blank"
                          rel="noreferrer"
                          className="underline-offset-4 hover:underline"
                        >
                          {t.signature.slice(0, 8)}…{t.signature.slice(-8)}
                        </a>
                      </TableCell>
                      <TableCell>
                        <Badge variant="outline" className="font-mono text-[0.625rem]">
                          {t.layer === "ER" ? "ER" : "base"}
                        </Badge>
                      </TableCell>
                      <TableCell className="text-right font-mono tabular-nums">
                        {t.slot.toLocaleString("en-US")}
                      </TableCell>
                      <TableCell className="font-mono tabular-nums">
                        {t.blockTime === null ? "-" : `${ago(Math.max(0, now - t.blockTime))} ago`}
                      </TableCell>
                      <TableCell>
                        <span className="inline-flex items-center gap-1.5 font-mono text-xs">
                          <StatusDot status={t.failed ? "bad" : "ok"} />
                          {t.failed ? "failed" : "success"}
                        </span>
                      </TableCell>
                    </TableRow>
                  ))}
                </TableBody>
                </Table>
              </div>
              <div className="flex shrink-0 items-center justify-between border-t border-border px-4 pt-3">
                <span className="font-mono text-xs text-muted-foreground">
                  {txs.length.toLocaleString("en-US")} transactions · page {page + 1} of {pages}
                </span>
                <div className="flex gap-2">
                  <Button
                    variant="outline"
                    size="sm"
                    disabled={page === 0}
                    onClick={() => setPage((p) => Math.max(0, p - 1))}
                  >
                    Previous
                  </Button>
                  <Button
                    variant="outline"
                    size="sm"
                    disabled={page + 1 >= pages}
                    onClick={() => setPage((p) => Math.min(pages - 1, p + 1))}
                  >
                    Next
                  </Button>
                </div>
              </div>
            </>
          )}
        </CardContent>
      </Card>
    </div>
  );
}

export default function MarketDetailPage() {
  const params = useParams<{ market: string }>();
  const market = typeof params.market === "string" ? params.market : "";

  return (
    <div className="flex h-[100dvh] flex-col overflow-hidden">
      <Header />
      <AdminGate>
        <MarketDetail market={market} />
      </AdminGate>
    </div>
  );
}
