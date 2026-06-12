/**
 * Venue feature flags. Trading is OFF by default (observation mode);
 * set NEXT_PUBLIC_TRADING_ENABLED=true to enable order entry.
 */
export const TRADING_ENABLED =
  process.env.NEXT_PUBLIC_TRADING_ENABLED === "true";
