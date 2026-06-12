"use client";

import { useEffect, useRef } from "react";
import { useTheme } from "next-themes";
import {
  createChart,
  CandlestickSeries,
  ColorType,
  TickMarkType,
  type IChartApi,
  type ISeriesApi,
  type CandlestickData,
  type UTCTimestamp,
  type Time,
} from "lightweight-charts";
import { subscribeSpot, fetchCandles } from "@/lib/cleave/gateway";
import { usePythPrice } from "@/components/providers/pyth-price-provider";
import { tokenColor } from "./theme";

/**
 * Spot chart from the venue's own data: history is backfilled from the
 * gateway's `/candles` REST endpoint (indexer-persisted spot OHLC), then
 * candles continue accumulating client-side from gateway spot ticks (Pyth
 * via the pricing service). No external exchange data.
 */

type Candle = CandlestickData<UTCTimestamp>;

const INTERVAL_SECS: Record<string, number> = {
  "1m": 60,
  "5m": 300,
  "15m": 900,
  "1h": 3_600,
  "4h": 14_400,
  "1d": 86_400,
};

/**
 * Time-axis + crosshair formatters for the selected display timezone.
 * Candle bucketing stays UTC-aligned; only labels shift.
 */
function timezoneOptions(timeZone: string) {
  const fmt = (opts: Intl.DateTimeFormatOptions) =>
    new Intl.DateTimeFormat("en-GB", { timeZone, hour12: false, ...opts });
  const time = fmt({ hour: "2-digit", minute: "2-digit" });
  const timeSec = fmt({ hour: "2-digit", minute: "2-digit", second: "2-digit" });
  const day = fmt({ day: "numeric" });
  const month = fmt({ month: "short" });
  const year = fmt({ year: "numeric" });
  const crosshair = fmt({
    day: "2-digit",
    month: "short",
    year: "2-digit",
    hour: "2-digit",
    minute: "2-digit",
    second: "2-digit",
  });
  const toDate = (t: Time) => new Date((t as UTCTimestamp) * 1000);
  return {
    localization: {
      timeFormatter: (t: Time) => crosshair.format(toDate(t)),
      // Y-axis tick marks render at 2dp for a clean, readable scale. This is
      // axis-only: the candle series keeps full 6-decimal precision (minMove
      // 0.000001) so micro-moves aren't flattened, and the crosshair label
      // still reads the underlying 6dp value.
      tickmarksPriceFormatter: (prices: number[]) =>
        prices.map((p) => p.toFixed(2)),
    },
    timeScale: {
      tickMarkFormatter: (t: Time, type: TickMarkType) => {
        const d = toDate(t);
        if (type === TickMarkType.Year) return year.format(d);
        if (type === TickMarkType.Month) return month.format(d);
        if (type === TickMarkType.DayOfMonth) return day.format(d);
        if (type === TickMarkType.Time) return time.format(d);
        return timeSec.format(d);
      },
    },
  };
}

function chartColors() {
  return {
    bg: tokenColor("--background", "#131614"),
    text: tokenColor("--muted-foreground", "#8a9490"),
    grid: tokenColor("--border", "#1f2421"),
    up: tokenColor("--bid", "#0a9981"),
    down: tokenColor("--ask", "#f23444"),
  };
}

export default function Chart({
  interval = "5m",
  // Auto-follow the machine's timezone (rendered client-only, so Intl is
  // always the viewer's zone); the prop remains as an override.
  timeZone = Intl.DateTimeFormat().resolvedOptions().timeZone,
}: {
  symbol?: string;
  interval?: string;
  timeZone?: string;
}) {
  const containerRef = useRef<HTMLDivElement>(null);
  const chartRef = useRef<IChartApi | null>(null);
  const seriesRef = useRef<ISeriesApi<"Candlestick"> | null>(null);
  const candleRef = useRef<Candle | null>(null);
  const { resolvedTheme } = useTheme();
  const { price: seedPrice } = usePythPrice();
  const seedRef = useRef(seedPrice);
  seedRef.current = seedPrice;
  const tzRef = useRef(timeZone);
  tzRef.current = timeZone;

  useEffect(() => {
    const el = containerRef.current;
    if (!el) return;
    const c = chartColors();

    const tz = timezoneOptions(tzRef.current);
    const chart = createChart(el, {
      autoSize: true,
      layout: {
        background: { type: ColorType.Solid, color: c.bg },
        textColor: c.text,
        fontFamily: "var(--font-mono), monospace",
        fontSize: 11,
      },
      grid: {
        vertLines: { color: c.grid },
        horzLines: { color: c.grid },
      },
      rightPriceScale: { borderColor: c.grid },
      localization: tz.localization,
      timeScale: {
        borderColor: c.grid,
        timeVisible: true,
        secondsVisible: true,
        ...tz.timeScale,
      },
    });
    const series = chart.addSeries(CandlestickSeries, {
      upColor: c.up,
      downColor: c.down,
      borderUpColor: c.up,
      borderDownColor: c.down,
      wickUpColor: c.up,
      wickDownColor: c.down,
      // Micro precision: Pyth ticks land at the 5th-6th decimal; cent-level
      // rounding (minMove 0.01) would flatten them into a flat candle. minMove
      // 0.000001 keeps candle bodies/wicks at full 6dp precision; the crosshair
      // label reads 6dp too. The y-axis is overridden to 2dp separately via
      // localization.tickmarksPriceFormatter.
      priceFormat: { type: "price", precision: 6, minMove: 0.000001 },
    });
    chartRef.current = chart;
    seriesRef.current = series;
    candleRef.current = null;

    const bucketSecs = INTERVAL_SECS[interval] ?? 60;
    const apply = (price: number) => {
      if (!Number.isFinite(price) || price <= 0) return;
      const bucket = (Math.floor(Date.now() / 1000 / bucketSecs) *
        bucketSecs) as UTCTimestamp;
      const cur = candleRef.current;
      const next: Candle =
        cur && cur.time === bucket
          ? {
              ...cur,
              high: Math.max(cur.high, price),
              low: Math.min(cur.low, price),
              close: price,
            }
          : {
              time: bucket,
              open: price,
              high: price,
              low: price,
              close: price,
            };
      candleRef.current = next;
      series.update(next);
    };

    // Seed with the current spot so the chart isn't blank until the next
    // push lands.
    if (seedRef.current !== null) apply(seedRef.current);
    const unsub = subscribeSpot((spotMicro) => apply(Number(spotMicro) / 1e6));

    // Backfill history (last ~500 buckets), merging any live candle that
    // accumulated while the fetch was in flight. setData replaces the seed
    // ticks; live updates keep flowing through series.update afterwards.
    let cancelled = false;
    const sinceTs = Math.floor(Date.now() / 1000) - bucketSecs * 500;
    fetchCandles(bucketSecs, sinceTs)
      .then((rows) => {
        if (cancelled || rows.length === 0) return;
        const hist: Candle[] = rows.map((r) => ({
          time: r.time as UTCTimestamp,
          open: r.open,
          high: r.high,
          low: r.low,
          close: r.close,
        }));
        const live = candleRef.current;
        const last = hist[hist.length - 1];
        if (live && live.time === last.time) {
          hist[hist.length - 1] = {
            ...last,
            high: Math.max(last.high, live.high),
            low: Math.min(last.low, live.low),
            close: live.close,
          };
        } else if (live && live.time > last.time) {
          hist.push(live);
        }
        candleRef.current = hist[hist.length - 1];
        series.setData(hist);
      })
      .catch(() => {
        /* gateway down/unconfigured: chart stays live-only */
      });

    return () => {
      cancelled = true;
      unsub();
      chart.remove();
      chartRef.current = null;
      seriesRef.current = null;
    };
    // Re-mounts on timeframe/theme switch; candles re-accumulate live.
  }, [interval, resolvedTheme]);

  // Timezone switches relabel in place via applyOptions — a remount would
  // wipe the session's accumulated candles (no backfill).
  useEffect(() => {
    chartRef.current?.applyOptions(timezoneOptions(timeZone));
  }, [timeZone]);

  return <div ref={containerRef} className="absolute inset-0" />;
}
