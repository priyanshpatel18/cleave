"use client";

/**
 * Typed fetchers for the gateway REST surface (`/admin/health`, `/markets`).
 * HTTP base: `NEXT_PUBLIC_CLEAVE_GATEWAY_HTTP`, else derived from the WS url
 * (`ws://host:8787/ws` -> `http://host:8787`); null when unconfigured.
 */

export interface VenueHealth {
  market: string;
  ts: number;
  expiry_ts: number;
  base_slot: number;
  er_slot: number;
  delegated: boolean;
  last_commit_slot: number | null;
  commit_lag_slots: number | null;
  fills_since_commit: number | null;
  oracle_last_publish: number | null;
  oracle_age_secs: number | null;
  oracle_samples_window: number | null;
  /** micro-USDC, decimal string. */
  spot: string | null;
  /** micro-USDC, decimal string. */
  mark_price: string | null;
  iv_bps: number | null;
  /** micro-contracts, decimal string. */
  oi_long: string | null;
  oi_short: string | null;
  settled: boolean;
  cranker_lamports: number | null;
}

export interface RestMarket {
  market: string;
  underlying: string;
  /** micro-USDC, decimal string. */
  strike: string | null;
  expiry_ts: number;
  /** 0 = call, 1 = put. */
  kind: number;
  fee_bps: number;
  market_idx: number | null;
  created_ts: number;
}

export function gatewayHttpUrl(): string | null {
  const http = process.env.NEXT_PUBLIC_CLEAVE_GATEWAY_HTTP;
  if (http) return http.replace(/\/$/, "");
  const ws = process.env.NEXT_PUBLIC_CLEAVE_GATEWAY_WS;
  if (!ws) return null;
  return ws
    .replace(/^wss:/, "https:")
    .replace(/^ws:/, "http:")
    .replace(/\/ws\/?$/, "");
}

async function getJson<T>(path: string): Promise<T> {
  const base = gatewayHttpUrl();
  if (!base) throw new Error("gateway not configured");
  const res = await fetch(`${base}${path}`, { cache: "no-store" });
  if (!res.ok) throw new Error(`${path}: ${res.status}`);
  return (await res.json()) as T;
}

export interface ServiceStatus {
  service: string;
  ok: boolean;
  detail: string;
  ts: number;
}

export interface AdminHealth {
  markets: VenueHealth[];
  services: ServiceStatus[];
}

/** One SSE frame from the gateway's /admin/stream. */
export interface AdminStreamFrame extends AdminHealth {
  last_candle_ts: number | null;
}

/** Admin auth (signature-verified, httpOnly session cookie). Fail closed. */
export interface AdminSession {
  whitelisted: boolean;
  wallet: string | null;
}

export async function fetchAdminSession(): Promise<AdminSession> {
  try {
    const res = await fetch("/api/admin/session", { cache: "no-store" });
    if (!res.ok) return { whitelisted: false, wallet: null };
    const data = (await res.json()) as Partial<AdminSession>;
    return {
      whitelisted: data.whitelisted === true,
      wallet: typeof data.wallet === "string" ? data.wallet : null,
    };
  } catch {
    return { whitelisted: false, wallet: null };
  }
}

export function buildAdminLoginMessage(wallet: string): string {
  return `CLEAVE admin login\nwallet=${wallet}\nts=${Math.floor(Date.now() / 1000)}`;
}

export async function authenticateAdmin(
  wallet: string,
  message: string,
  signature: Uint8Array
): Promise<boolean> {
  try {
    const res = await fetch("/api/admin/verify", {
      method: "POST",
      headers: { "content-type": "application/json" },
      body: JSON.stringify({
        wallet,
        message,
        signature: btoa(String.fromCharCode(...signature)),
      }),
      cache: "no-store",
    });
    if (!res.ok) return false;
    const data = (await res.json()) as { whitelisted?: boolean };
    return data.whitelisted === true;
  } catch {
    return false;
  }
}

export async function fetchVenueHealth(): Promise<AdminHealth> {
  const data = await getJson<{
    markets?: VenueHealth[];
    services?: ServiceStatus[];
  }>("/admin/health");
  return { markets: data.markets ?? [], services: data.services ?? [] };
}

export async function fetchVenueHealthHistory(
  market: string,
  since: number
): Promise<VenueHealth[]> {
  return getJson<VenueHealth[]>(
    `/admin/health?market=${encodeURIComponent(market)}&since=${since}`
  );
}

export async function fetchRestMarkets(): Promise<RestMarket[]> {
  const data = await getJson<RestMarket[]>("/markets");
  return Array.isArray(data) ? data : [];
}

/**
 * Delta hedger service (`cleave-hedger` on :8790, MM-only). Strictly optional:
 * fetch failures mean "hedger not running" and the panel doesn't render.
 */
export interface HedgerMarketDelta {
  market: string;
  expiry_ts: number;
  contracts_net: number;
  option_delta: number;
  delta_sol: number;
}

export interface FlashLegState {
  live: boolean;
  venue: string;
  pool: string;
  position_sol: number;
  entry_price_usd: number;
  mark_price_usd: number;
  unrealized_pnl_usd: number;
  realized_pnl_usd: number;
  fills: number;
  live_error: string | null;
  updated_ts: number;
}

export interface HedgerStatus {
  ts: number;
  mm: string;
  markets: HedgerMarketDelta[];
  net_delta_sol: number;
  target_hedge_sol: number;
  min_hedge_sol: number;
  spot_usd: number;
  hedge_venue: string;
  mode: "paper" | "live";
  flash: FlashLegState | null;
}

export function hedgerHttpUrl(): string | null {
  const explicit = process.env.NEXT_PUBLIC_CLEAVE_HEDGER_HTTP;
  if (explicit) return explicit.replace(/\/$/, "");
  const gateway = gatewayHttpUrl();
  if (!gateway) return null;
  try {
    const u = new URL(gateway);
    u.port = "8790";
    return u.toString().replace(/\/$/, "");
  } catch {
    return null;
  }
}

export async function fetchHedgerStatus(): Promise<HedgerStatus> {
  const base = hedgerHttpUrl();
  if (!base) throw new Error("hedger not configured");
  const res = await fetch(`${base}/status`, { cache: "no-store" });
  if (!res.ok) throw new Error(`/status: ${res.status}`);
  const data = (await res.json()) as HedgerStatus;
  if (typeof data.net_delta_sol !== "number") throw new Error("hedger warming up");
  return data;
}

/**
 * Gateway's own market->wire-idx mapping (`/indices`): use THIS for trading and
 * WS subscriptions; `/markets` is the indexer's DB snapshot for history views.
 */
export async function fetchWireIndices(): Promise<RestMarket[]> {
  const data = await getJson<RestMarket[]>("/indices");
  return Array.isArray(data) ? data : [];
}
