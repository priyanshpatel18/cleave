"use client";

/**
 * Internal venue-health dashboard over the gateway's `/admin/health` and `/markets`.
 * Read-only by design: admin actions belong to the keys that own them, never here.
 */

import { useEffect, useMemo, useState } from "react";
import Link from "next/link";
import { useQuery } from "@tanstack/react-query";

import {
  fetchRestMarkets,
  fetchVenueHealth,
  gatewayHttpUrl,
  type AdminStreamFrame,
  type RestMarket,
  type ServiceStatus,
} from "@/lib/cleave/admin";
import { fetchCandles } from "@/lib/cleave/gateway";
import { Badge } from "@/components/ui/badge";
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
import {
  MIN_TWAP_SAMPLES,
  ORACLE_BAD_SECS,
  StatusDot,
  ago,
  lifecycle,
  oracleStatus,
  shortKey,
  untilExpiry,
  usd,
  type Status,
} from "@/app/admin/shared";

/**
 * Realtime admin feed: one EventSource on /admin/stream. Returns null until
 * the first frame so the caller can fall back to REST polling.
 */
function useAdminStream(configured: boolean): AdminStreamFrame | null {
  const [frame, setFrame] = useState<AdminStreamFrame | null>(null);

  useEffect(() => {
    if (!configured) return;
    const base = gatewayHttpUrl();
    if (!base) return;
    const es = new EventSource(`${base}/admin/stream`);
    es.onmessage = (ev) => {
      try {
        const d = JSON.parse(ev.data) as AdminStreamFrame;
        if (d && Array.isArray(d.markets)) setFrame(d);
      } catch {
        /* malformed frame, skip */
      }
    };
    return () => es.close();
  }, [configured]);

  return frame;
}

function SummaryCard({
  title,
  value,
  hint,
  status,
}: {
  title: string;
  value: string;
  hint?: string;
  status?: Status;
}) {
  return (
    <Card size="sm">
      <CardHeader className="gap-1.5">
        <CardDescription className="font-mono text-[0.625rem] uppercase tracking-[0.15em]">
          {title}
        </CardDescription>
        <CardTitle className="flex items-center gap-2 font-mono text-xl tabular-nums xl:text-2xl">
          {status && <StatusDot status={status} />}
          {value}
        </CardTitle>
        {hint && <CardDescription className="text-xs">{hint}</CardDescription>}
      </CardHeader>
    </Card>
  );
}

export default function AdminDashboard() {
  const configured = gatewayHttpUrl() !== null;

  // SSE is the primary feed; the REST polls below only run until the first
  // stream frame lands (or against a gateway predating /admin/stream).
  const stream = useAdminStream(configured);
  const streaming = stream !== null;

  const health = useQuery({
    queryKey: ["admin", "venue-health"],
    queryFn: fetchVenueHealth,
    refetchInterval: 1_000,
    enabled: configured && !streaming,
  });
  const marketsQ = useQuery({
    queryKey: ["admin", "rest-markets"],
    queryFn: fetchRestMarkets,
    refetchInterval: 60_000,
    enabled: configured,
  });
  // Newest 1s spot candle; a healthy feed reads 0-2s of lag here.
  const candlesQ = useQuery({
    queryKey: ["admin", "candle-freshness"],
    queryFn: () => fetchCandles(1, Math.floor(Date.now() / 1000) - 120),
    refetchInterval: 1_000,
    enabled: configured && !streaming,
  });

  const byMarket = useMemo(() => {
    const map = new Map<string, RestMarket>();
    for (const m of marketsQ.data ?? []) map.set(m.market, m);
    return map;
  }, [marketsQ.data]);

  const now = Math.floor(Date.now() / 1000);
  const services: ServiceStatus[] = stream?.services ?? health.data?.services ?? [];
  const healthMarkets = stream?.markets ?? health.data?.markets;
  const rows = useMemo(() => {
    const list = [...(healthMarkets ?? [])];
    // live first, then nearest expiry
    list.sort((a, b) => Number(b.delegated) - Number(a.delegated) || a.expiry_ts - b.expiry_ts);
    return list;
  }, [healthMarkets]);

  if (!configured) {
    return (
      <div className="mx-auto max-w-2xl p-8">
        <Card>
          <CardHeader>
            <CardTitle>Gateway not configured</CardTitle>
            <CardDescription>
              Set <code className="font-mono">NEXT_PUBLIC_CLEAVE_GATEWAY_WS</code> (or{" "}
              <code className="font-mono">NEXT_PUBLIC_CLEAVE_GATEWAY_HTTP</code>) to point this
              dashboard at a running gateway, and run the <code className="font-mono">monitor</code>{" "}
              service so /admin/health has data.
            </CardDescription>
          </CardHeader>
        </Card>
      </div>
    );
  }

  const live = rows.filter((h) => h.delegated && h.expiry_ts > now).length;
  const oracleBad = rows.filter((h) => !h.settled && oracleStatus(h) === "bad").length;
  const awaitingSettle = rows.filter((h) => h.expiry_ts <= now && !h.settled).length;
  const crankerSol = rows.find((h) => h.cranker_lamports !== null)?.cranker_lamports ?? null;

  // The market in progress: live on the ER with the nearest expiry (rows are
  // already sorted that way); falls back to any unexpired listing.
  const current =
    rows.find((h) => h.delegated && h.expiry_ts > now) ??
    rows.find((h) => h.expiry_ts > now) ??
    null;
  const currentMeta = current ? byMarket.get(current.market) : undefined;
  // Freshest chain-level sample for the layer slots.
  const infra = current ?? rows[0] ?? null;

  const lastCandleTs = streaming
    ? stream.last_candle_ts
    : candlesQ.data?.length
      ? candlesQ.data[candlesQ.data.length - 1].time
      : null;
  const candleLag = lastCandleTs === null ? null : Math.max(0, now - lastCandleTs);
  const candleStatus: Status =
    candleLag === null ? "off" : candleLag <= 3 ? "ok" : candleLag <= 10 ? "warn" : "bad";

  return (
    <div className="flex min-h-0 flex-1 flex-col gap-4 overflow-y-auto p-4 sm:p-6 lg:gap-5 lg:overflow-hidden lg:p-8">
      {health.isError && (
        <p className="text-destructive">
          Failed to reach the gateway: {(health.error as Error).message}
        </p>
      )}

      {current && (
        <Card size="sm" className="shrink-0">
          <CardHeader>
            <CardDescription className="font-mono text-xs uppercase tracking-[0.15em]">
              Current market · in progress
            </CardDescription>
            <CardTitle className="flex flex-wrap items-center gap-3 font-mono text-xl sm:text-2xl">
              <StatusDot status={lifecycle(current, now).status} />
              {currentMeta
                ? `${currentMeta.kind === 0 ? "CALL" : "PUT"} $${usd(currentMeta.strike, 0)}`
                : "-"}
              <Link
                href={`/admin/market/${current.market}`}
                title={current.market}
                className="text-muted-foreground underline-offset-4 hover:text-foreground hover:underline"
              >
                {shortKey(current.market)}
              </Link>
              <Badge variant="outline" className="font-mono text-[0.625rem]">
                {lifecycle(current, now).label}
              </Badge>
              <Link
                href={`/admin/market/${current.market}`}
                className="ml-auto text-xs font-normal text-muted-foreground underline-offset-4 hover:text-foreground hover:underline"
              >
                live detail →
              </Link>
            </CardTitle>
          </CardHeader>
          <CardContent>
            <div className="grid grid-cols-2 gap-x-8 gap-y-6 font-mono text-sm tabular-nums sm:grid-cols-4 lg:grid-cols-7">
              {(
                [
                  [
                    "Expires in",
                    `${untilExpiry(current.expiry_ts, now)} · ${new Date(current.expiry_ts * 1000)
                      .toISOString()
                      .slice(11, 16)} UTC`,
                  ],
                  ["Spot", `$${usd(current.spot)}`],
                  ["Mark", `$${usd(current.mark_price, 4)}`],
                  ["IV", current.iv_bps === null ? "-" : `${(current.iv_bps / 100).toFixed(0)}%`],
                  ["Oracle age", ago(current.oracle_age_secs)],
                  [
                    "TWAP cover",
                    `${current.oracle_samples_window ?? "-"} / ${MIN_TWAP_SAMPLES}`,
                  ],
                  [
                    "Commit lag",
                    current.commit_lag_slots === null
                      ? "not in ER"
                      : `${current.commit_lag_slots} slots · ${current.fills_since_commit ?? 0} fills`,
                  ],
                ] as [string, string][]
              ).map(([label, value]) => (
                <div key={label} className="flex flex-col gap-1.5">
                  <span className="text-xs uppercase tracking-[0.12em] text-muted-foreground">
                    {label}
                  </span>
                  <span className="text-base font-medium">{value}</span>
                </div>
              ))}
            </div>
          </CardContent>
        </Card>
      )}

      <div className="grid shrink-0 grid-cols-2 gap-3 sm:gap-4 lg:grid-cols-4">
        <SummaryCard
          title="Base slot"
          value={infra ? infra.base_slot.toLocaleString("en-US") : "-"}
          status={infra ? "ok" : "off"}
          hint="Solana devnet"
        />
        <SummaryCard
          title="ER slot"
          value={infra ? infra.er_slot.toLocaleString("en-US") : "-"}
          status={infra ? "ok" : "off"}
          hint="MagicBlock ephemeral rollup"
        />
        <SummaryCard
          title="Candle feed"
          value={candleLag === null ? "-" : `${candleLag}s ago`}
          status={candleStatus}
          hint="last 1s candle written (expect 0–2s)"
        />
        <SummaryCard
          title="Cranker SOL"
          value={crankerSol === null ? "-" : (crankerSol / 1e9).toFixed(3)}
          status={
            crankerSol === null ? "off" : crankerSol > 0.5e9 ? "ok" : crankerSol > 0.1e9 ? "warn" : "bad"
          }
          hint="keeper wallet balance"
        />
        <SummaryCard title="Markets" value={String(rows.length)} hint="tracked by monitor" />
        <SummaryCard
          title="Live on ER"
          value={String(live)}
          status={live > 0 ? "ok" : "warn"}
          hint="delegated, unexpired"
        />
        <SummaryCard
          title="Oracle stale"
          value={String(oracleBad)}
          status={oracleBad === 0 ? "ok" : "bad"}
          hint={`> ${ORACLE_BAD_SECS / 60}m since publish`}
        />
        <SummaryCard
          title="Awaiting settle"
          value={String(awaitingSettle)}
          status={awaitingSettle === 0 ? "ok" : "warn"}
          hint="expired, not settled"
        />
      </div>

      <Card size="sm" className="flex flex-col lg:min-h-0 lg:flex-1">
        <CardHeader className="shrink-0">
          <CardTitle className="text-base">Backend services</CardTitle>
          <CardDescription className="text-xs">
            liveness derived by the monitor from chain + DB state, every second
          </CardDescription>
        </CardHeader>
        <CardContent className="px-0 lg:min-h-0 lg:flex-1 lg:overflow-y-auto">
          {services.length === 0 ? (
            <p className="px-4 text-sm text-muted-foreground">
              No service status yet. Is the monitor service running?
            </p>
          ) : (
            <Table className="px-8 text-sm [&_td]:py-3.5 [&_th]:h-12">
              <TableHeader className="sticky top-0 z-10 bg-card">
                <TableRow>
                  <TableHead>Service</TableHead>
                  <TableHead>Status</TableHead>
                  <TableHead>Detail</TableHead>
                  <TableHead className="text-right">Updated</TableHead>
                </TableRow>
              </TableHeader>
              <TableBody>
                {services.map((s) => (
                  <TableRow key={s.service}>
                    <TableCell className="font-mono">{s.service}</TableCell>
                    <TableCell>
                      <span className="inline-flex items-center gap-1.5 font-mono text-xs">
                        <StatusDot status={s.ok ? "ok" : "bad"} />
                        {s.ok ? "ok" : "attention"}
                      </span>
                    </TableCell>
                    <TableCell className="text-muted-foreground">{s.detail}</TableCell>
                    <TableCell className="text-right font-mono tabular-nums">
                      {ago(Math.max(0, now - s.ts))} ago
                    </TableCell>
                  </TableRow>
                ))}
              </TableBody>
            </Table>
          )}
        </CardContent>
      </Card>
    </div>
  );
}
