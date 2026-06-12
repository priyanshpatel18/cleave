"use client";

/** Helpers shared by the admin dashboard and the per-market detail page. */

import { cn } from "@/lib/utils";
import type { VenueHealth } from "@/lib/cleave/admin";

// Display thresholds only - the chain enforces its own limits.
export const ORACLE_WARN_SECS = 180;
export const ORACLE_BAD_SECS = 600;
/** settle_expiry needs >= 3 in-window samples (MIN_TWAP_SAMPLES). */
export const MIN_TWAP_SAMPLES = 3;

export type Status = "ok" | "warn" | "bad" | "off";

export function StatusDot({ status }: { status: Status }) {
  return (
    <span
      className={cn(
        "inline-block size-2 rounded-full",
        status === "ok" && "bg-bid",
        status === "warn" && "bg-warning",
        status === "bad" && "bg-destructive",
        status === "off" && "bg-muted-foreground/40"
      )}
    />
  );
}

export const usd = (micro: string | null, digits = 2): string => {
  if (micro === null) return "-";
  const n = Number(micro) / 1e6;
  return Number.isFinite(n)
    ? n.toLocaleString("en-US", { minimumFractionDigits: digits, maximumFractionDigits: digits })
    : "-";
};

export const contracts = (micro: string | null): string => {
  if (micro === null) return "-";
  const n = Number(micro) / 1e6;
  return Number.isFinite(n) ? n.toLocaleString("en-US", { maximumFractionDigits: 2 }) : "-";
};

export function ago(secs: number | null): string {
  if (secs === null) return "-";
  if (secs < 60) return `${secs}s`;
  if (secs < 3600) return `${Math.floor(secs / 60)}m ${secs % 60}s`;
  return `${Math.floor(secs / 3600)}h ${Math.floor((secs % 3600) / 60)}m`;
}

export function untilExpiry(expiryTs: number, now: number): string {
  const d = expiryTs - now;
  if (d <= 0) return "expired";
  if (d < 3600) return `${Math.floor(d / 60)}m`;
  if (d < 86400) return `${Math.floor(d / 3600)}h ${Math.floor((d % 3600) / 60)}m`;
  return `${Math.floor(d / 86400)}d ${Math.floor((d % 86400) / 3600)}h`;
}

export const shortKey = (k: string) => `${k.slice(0, 4)}…${k.slice(-4)}`;

export function oracleStatus(h: VenueHealth): Status {
  if (h.oracle_age_secs === null) return "off";
  if (h.oracle_age_secs <= ORACLE_WARN_SECS) return "ok";
  if (h.oracle_age_secs <= ORACLE_BAD_SECS) return "warn";
  return "bad";
}

export function twapStatus(h: VenueHealth): Status {
  if (h.settled) return "off";
  const n = h.oracle_samples_window ?? 0;
  if (n >= MIN_TWAP_SAMPLES * 2) return "ok";
  if (n >= MIN_TWAP_SAMPLES) return "warn";
  return "bad";
}

export function lifecycle(h: VenueHealth, now: number): { label: string; status: Status } {
  const expired = h.expiry_ts <= now;
  if (h.settled) return { label: "settled", status: "ok" };
  if (expired && h.delegated) return { label: "expired · undelegating", status: "warn" };
  if (expired) return { label: "expired · awaiting settle", status: "warn" };
  if (h.delegated) return { label: "live · ER", status: "ok" };
  return { label: "listed · base", status: "warn" };
}
