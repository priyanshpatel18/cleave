"use client";

// Canvas (DepthChart) and lightweight-charts need concrete color strings,
// but cleave's design tokens are OKLCH CSS variables. Resolving them via
// getComputedStyle yields a lab()/oklab() string in modern browsers, which
// lightweight-charts' parser rejects. So we normalize every token to plain
// rgb()/rgba() bytes through a 1x1 canvas — that keeps the terminal driven
// by globals.css while emitting colors any consumer can parse.

let _ctx: CanvasRenderingContext2D | null = null;

function getCtx(): CanvasRenderingContext2D | null {
  if (_ctx) return _ctx;
  if (typeof document === "undefined") return null;
  const canvas = document.createElement("canvas");
  canvas.width = 1;
  canvas.height = 1;
  _ctx = canvas.getContext("2d", { willReadFrequently: true });
  return _ctx;
}

export function resolveColor(input: string, fallback = "#000"): string {
  if (typeof window === "undefined" || !input) return fallback;

  // Normalize via a probe element first — resolves var(), named colors,
  // oklch(), etc. into the browser's computed representation.
  const probe = document.createElement("span");
  probe.style.color = input;
  probe.style.display = "none";
  document.body.appendChild(probe);
  const computed = getComputedStyle(probe).color;
  document.body.removeChild(probe);

  // Then bounce through a canvas to coerce any color space to rgb bytes.
  const ctx = getCtx();
  if (!ctx) return computed || fallback;
  try {
    ctx.clearRect(0, 0, 1, 1);
    ctx.fillStyle = "#000";
    ctx.fillStyle = computed || input;
    ctx.fillRect(0, 0, 1, 1);
    const [r, g, b, a] = ctx.getImageData(0, 0, 1, 1).data;
    return a >= 255
      ? `rgb(${r}, ${g}, ${b})`
      : `rgba(${r}, ${g}, ${b}, ${(a / 255).toFixed(3)})`;
  } catch {
    return computed || fallback;
  }
}

export function tokenColor(varName: string, fallback = "#000"): string {
  if (typeof window === "undefined") return fallback;
  const raw = getComputedStyle(document.documentElement)
    .getPropertyValue(varName)
    .trim();
  return raw ? resolveColor(raw, fallback) : fallback;
}

export function withAlpha(rgb: string, alpha: number): string {
  const m = rgb.match(/-?\d+(\.\d+)?/g);
  if (!m || m.length < 3) return rgb;
  const [r, g, b] = m;
  return `rgba(${r}, ${g}, ${b}, ${alpha})`;
}
