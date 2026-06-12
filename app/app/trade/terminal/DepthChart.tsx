"use client";

import { useRef, useEffect, useCallback } from "react";
import { useTheme } from "next-themes";
import { useOrderbook, type RawPriceLevel } from "./hooks/useOrderbook";
import { tokenColor, withAlpha } from "./theme";

const PRICE_SCALE = 1_000_000;
// Book qty is in WHOLE contracts (1 = 1 SOL notional), not lamports.
const SIZE_SCALE = 1;

const PAD_L = 58,
  PAD_R = 10,
  PAD_T = 32,
  PAD_B = 28;
const GRID_ROWS = 4;

interface Point {
  price: number;
  cumSize: number;
}

function buildCurve(levels: RawPriceLevel[], ascending: boolean): Point[] {
  const sorted = [...levels].sort((a, b) =>
    ascending ? a.price - b.price : b.price - a.price
  );
  let cum = 0;
  return sorted.map((l) => {
    cum += l.size / SIZE_SCALE;
    return { price: l.price / PRICE_SCALE, cumSize: cum };
  });
}

function stepPath(
  ctx: CanvasRenderingContext2D,
  points: Point[],
  toX: (p: number) => number,
  toY: (s: number) => number,
  fill: boolean
) {
  if (points.length === 0) return;
  ctx.beginPath();
  if (fill) ctx.moveTo(toX(points[0].price), toY(0));
  else ctx.moveTo(toX(points[0].price), toY(points[0].cumSize));

  if (fill) ctx.lineTo(toX(points[0].price), toY(points[0].cumSize));

  for (let i = 1; i < points.length; i++) {
    ctx.lineTo(toX(points[i].price), toY(points[i - 1].cumSize));
    ctx.lineTo(toX(points[i].price), toY(points[i].cumSize));
  }

  if (fill) {
    ctx.lineTo(toX(points[points.length - 1].price), toY(0));
    ctx.closePath();
  }
}

export default function DepthChart() {
  const canvasRef = useRef<HTMLCanvasElement>(null);
  const tooltipRef = useRef<HTMLDivElement>(null);
  const { asks, bids } = useOrderbook();
  const { resolvedTheme } = useTheme();

  const draw = useCallback(() => {
    const canvas = canvasRef.current;
    if (!canvas) return;
    const ctx = canvas.getContext("2d");
    if (!ctx) return;

    const dpr = window.devicePixelRatio || 1;
    const W = canvas.clientWidth;
    const H = canvas.clientHeight;
    canvas.width = W * dpr;
    canvas.height = H * dpr;
    ctx.scale(dpr, dpr);

    const bg = tokenColor("--background", "#131614");
    const gridColor = tokenColor("--border", "#1f2421");
    const textColor = tokenColor("--muted-foreground", "#8a9490");
    const bidColor = tokenColor("--bid", "#0a9981");
    const askColor = tokenColor("--ask", "#f23444");
    const midColor = tokenColor("--mid", textColor);

    ctx.fillStyle = bg;
    ctx.fillRect(0, 0, W, H);

    const bidCurve = buildCurve(bids, false).reverse();
    const askCurve = buildCurve(asks, true);

    if (bidCurve.length === 0 && askCurve.length === 0) {
      ctx.fillStyle = textColor;
      ctx.font = "12px monospace";
      ctx.textAlign = "center";
      ctx.fillText("No data", W / 2, H / 2);
      return;
    }

    const allPrices = [...bidCurve, ...askCurve].map((p) => p.price);
    const allSizes = [...bidCurve, ...askCurve].map((p) => p.cumSize);
    const minPrice = Math.min(...allPrices);
    const maxPrice = Math.max(...allPrices);
    const maxSize = Math.max(...allSizes);

    const plotW = W - PAD_L - PAD_R;
    const plotH = H - PAD_T - PAD_B;

    // Pin the mid to the horizontal center: bids own the left half, asks the
    // right half, each scaled to its own span so both walls fill their side no
    // matter how lopsided the book is. The center line never drifts.
    const bestBidP = bidCurve.length ? bidCurve[bidCurve.length - 1].price : null;
    const bestAskP = askCurve.length ? askCurve[0].price : null;
    const mid =
      bestBidP != null && bestAskP != null
        ? (bestBidP + bestAskP) / 2
        : bestBidP ?? bestAskP ?? (minPrice + maxPrice) / 2;
    const cx = PAD_L + plotW / 2;
    const halfW = plotW / 2;
    const toX = (price: number) =>
      price <= mid
        ? PAD_L + ((price - minPrice) / (mid - minPrice || 1)) * halfW
        : cx + ((price - mid) / (maxPrice - mid || 1)) * halfW;
    const xToPrice = (x: number) =>
      x <= cx
        ? minPrice + ((x - PAD_L) / halfW) * (mid - minPrice)
        : mid + ((x - cx) / halfW) * (maxPrice - mid);
    const toY = (size: number) =>
      PAD_T + plotH - (size / (maxSize || 1)) * plotH;

    ctx.strokeStyle = gridColor;
    ctx.lineWidth = 1;
    for (let i = 0; i <= GRID_ROWS; i++) {
      const y = PAD_T + (plotH / GRID_ROWS) * i;
      ctx.beginPath();
      ctx.moveTo(PAD_L, y);
      ctx.lineTo(W - PAD_R, y);
      ctx.stroke();
    }

    // Mid line, anchored dead-center.
    ctx.save();
    ctx.setLineDash([4, 4]);
    ctx.strokeStyle = withAlpha(midColor, 0.4);
    ctx.lineWidth = 1;
    ctx.beginPath();
    ctx.moveTo(cx, PAD_T);
    ctx.lineTo(cx, H - PAD_B);
    ctx.stroke();
    ctx.restore();

    if (bestBidP != null && bestAskP != null) {
      const spread = bestAskP - bestBidP;
      const spreadPct = mid > 0 ? ((spread / mid) * 100).toFixed(3) : "0.000";
      ctx.fillStyle = textColor;
      ctx.font = "11px monospace";
      ctx.textAlign = "center";
      ctx.fillText(
        `Mid ${mid.toFixed(3)}   ·   Spread ${spread.toFixed(5)} (${spreadPct}%)`,
        cx,
        16
      );
    }

    if (bidCurve.length > 0) {
      stepPath(ctx, bidCurve, toX, toY, true);
      const bidGrad = ctx.createLinearGradient(0, PAD_T, 0, PAD_T + plotH);
      bidGrad.addColorStop(0, withAlpha(bidColor, 0.35));
      bidGrad.addColorStop(1, withAlpha(bidColor, 0.04));
      ctx.fillStyle = bidGrad;
      ctx.fill();

      ctx.strokeStyle = bidColor;
      ctx.lineWidth = 1.5;
      stepPath(ctx, bidCurve, toX, toY, false);
      ctx.stroke();
    }

    if (askCurve.length > 0) {
      stepPath(ctx, askCurve, toX, toY, true);
      const askGrad = ctx.createLinearGradient(0, PAD_T, 0, PAD_T + plotH);
      askGrad.addColorStop(0, withAlpha(askColor, 0.35));
      askGrad.addColorStop(1, withAlpha(askColor, 0.04));
      ctx.fillStyle = askGrad;
      ctx.fill();

      ctx.strokeStyle = askColor;
      ctx.lineWidth = 1.5;
      stepPath(ctx, askCurve, toX, toY, false);
      ctx.stroke();
    }

    ctx.fillStyle = textColor;
    ctx.font = "10px monospace";
    ctx.textAlign = "center";
    const priceSteps = 6;
    for (let i = 0; i <= priceSteps; i++) {
      // Even spacing in screen space; invert through the split scale so the
      // center tick is always the mid.
      const x = PAD_L + (plotW / priceSteps) * i;
      ctx.fillText(xToPrice(x).toFixed(3), x, H - 8);
    }

    ctx.textAlign = "left";
    for (let i = 0; i <= GRID_ROWS; i++) {
      const size = (maxSize / GRID_ROWS) * (GRID_ROWS - i);
      const y = PAD_T + (plotH / GRID_ROWS) * i + 4;
      const label =
        size >= 1000 ? `${(size / 1000).toFixed(1)}K` : size.toFixed(1);
      ctx.fillText(label, 4, y);
    }
  }, [bids, asks, resolvedTheme]);

  useEffect(() => {
    draw();
  }, [draw]);

  const handleMouseMove = useCallback(
    (e: React.MouseEvent<HTMLCanvasElement>) => {
      const canvas = canvasRef.current;
      const tooltip = tooltipRef.current;
      if (!canvas || !tooltip) return;

      const rect = canvas.getBoundingClientRect();
      const mx = e.clientX - rect.left;
      const W = canvas.clientWidth;
      const plotW = W - PAD_L - PAD_R;

      const bidCurve = buildCurve(bids, false).reverse();
      const askCurve = buildCurve(asks, true);
      const allPrices = [...bidCurve, ...askCurve].map((p) => p.price);
      if (allPrices.length === 0) {
        tooltip.style.display = "none";
        return;
      }

      const minPrice = Math.min(...allPrices);
      const maxPrice = Math.max(...allPrices);
      const bestBidP = bidCurve.length
        ? bidCurve[bidCurve.length - 1].price
        : null;
      const bestAskP = askCurve.length ? askCurve[0].price : null;
      const mid =
        bestBidP != null && bestAskP != null
          ? (bestBidP + bestAskP) / 2
          : bestBidP ?? bestAskP ?? (minPrice + maxPrice) / 2;
      const cx = PAD_L + plotW / 2;
      const halfW = plotW / 2;
      const price =
        mx <= cx
          ? minPrice + ((mx - PAD_L) / halfW) * (mid - minPrice)
          : mid + ((mx - cx) / halfW) * (maxPrice - mid);

      const curve = mx < cx ? bidCurve : askCurve;
      if (curve.length === 0) {
        tooltip.style.display = "none";
        return;
      }

      const closest = curve.reduce(
        (best, p) =>
          Math.abs(p.price - price) < Math.abs(best.price - price) ? p : best,
        curve[0]
      );
      if (!closest) {
        tooltip.style.display = "none";
        return;
      }

      const isBid = mx < cx;
      const realMid = mid;
      const rangePct =
        realMid > 0
          ? ((Math.abs(closest.price - realMid) / realMid) * 100).toFixed(2)
          : "0.00";
      const notional = (closest.price * closest.cumSize).toLocaleString(
        "en-US",
        { maximumFractionDigits: 2 }
      );

      const bidColor = tokenColor("--bid", "#0a9981");
      const askColor = tokenColor("--ask", "#f23444");
      const rangeColor = isBid ? bidColor : askColor;
      const tint = withAlpha(rangeColor, 0.07);
      const tipBg = withAlpha(tokenColor("--card", "#131614"), 0.78);
      const tipBorder = tokenColor("--border", "rgba(255,255,255,0.08)");
      const labelClr = tokenColor("--muted-foreground", "#8a9490");
      const valueClr = tokenColor("--foreground", "#e8e4dc");

      tooltip.style.display = "block";
      tooltip.style.left = `${Math.min(mx + 14, W - 170)}px`;
      tooltip.style.top = `${Math.max(
        PAD_T + 4,
        e.clientY - rect.top - 10
      )}px`;
      tooltip.style.background = `${tipBg}`;
      tooltip.style.backgroundImage = `linear-gradient(135deg, ${tint}, ${tint})`;
      tooltip.style.backdropFilter = "blur(12px)";
      tooltip.style.setProperty("-webkit-backdrop-filter", "blur(12px)");
      tooltip.style.border = `1px solid ${tipBorder}`;
      tooltip.innerHTML = `
      <table style="border-collapse:collapse;width:100%">
        <tr>
          <td style="color:${labelClr};font-size:11px;padding:2px 8px 2px 0;white-space:nowrap">Price</td>
          <td style="color:${valueClr};font-size:11px;font-family:monospace;text-align:right;white-space:nowrap">$${closest.price.toFixed(
            3
          )}</td>
        </tr>
        <tr>
          <td style="color:${labelClr};font-size:11px;padding:2px 8px 2px 0;white-space:nowrap">Cum. Size</td>
          <td style="color:${valueClr};font-size:11px;font-family:monospace;text-align:right;white-space:nowrap">${closest.cumSize.toLocaleString(
            "en-US",
            { maximumFractionDigits: 2 }
          )}</td>
        </tr>
        <tr>
          <td style="color:${labelClr};font-size:11px;padding:2px 8px 2px 0;white-space:nowrap">Notional</td>
          <td style="color:${valueClr};font-size:11px;font-family:monospace;text-align:right;white-space:nowrap">$${notional}</td>
        </tr>
        <tr>
          <td style="color:${labelClr};font-size:11px;padding:2px 0 0 0;white-space:nowrap">Range</td>
          <td style="color:${rangeColor};font-size:11px;font-family:monospace;text-align:right;font-weight:600;white-space:nowrap">+${rangePct}%</td>
        </tr>
      </table>
    `;
    },
    [bids, asks]
  );

  const handleMouseLeave = () => {
    if (tooltipRef.current) tooltipRef.current.style.display = "none";
  };

  return (
    <div className="relative w-full h-full">
      <canvas
        ref={canvasRef}
        className="w-full h-full"
        onMouseMove={handleMouseMove}
        onMouseLeave={handleMouseLeave}
      />
      <div
        ref={tooltipRef}
        style={{
          display: "none",
          position: "absolute",
          pointerEvents: "none",
          zIndex: 10,
          borderRadius: 10,
          padding: "10px 12px",
          boxShadow:
            "0 8px 32px rgba(0,0,0,0.18), 0 1px 0 rgba(255,255,255,0.04) inset",
          minWidth: 156,
        }}
      />
    </div>
  );
}
