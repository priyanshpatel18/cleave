#!/usr/bin/env bash
# Periodic MM liquidity watchdog: re-runs the funding pre-flight on an interval
# so the market-maker fleet's collateral never silently drains mid-session.
#
# run-mm.sh runs cleave-preflight ONCE at startup; this keeps it topped up while
# the MMs trade. cleave-preflight is idempotent - it only mints each MM token
# account's SHORTFALL up to the collateral floor (CLEAVE_MM_MIN_BALANCE_MICRO,
# default $1M) using the mint authority, and never burns - so it is safe to run
# repeatedly alongside live MMs (it touches wallet token balances, not Positions).
#
#   backend/mm-funding-watch.sh            # foreground (Ctrl-C to stop)
#   CLEAVE_MM_FUNDING_WATCH_SECS=600 backend/mm-funding-watch.sh
#   caffeinate -dimsu backend/mm-funding-watch.sh   # survive host sleep (macOS)
#
# Interval: CLEAVE_MM_FUNDING_WATCH_SECS (default 300). Env comes from backend/.env,
# same as run-mm.sh. A failed pre-flight (e.g. transient RPC) is logged and the
# loop continues rather than exiting.
#
# IMPORTANT: this is a liquidity safety net. It fixes COLLATERAL starvation
# (cleave-preflight / "insufficient collateral to write short capacity"). It does
# NOT fix InsufficientShortCapacity (0x1785) floods caused by the MM's
# write-vs-place capacity accounting - that needs the quoter fix, not more USDC.
#
# Portable to macOS bash 3.2.
set -euo pipefail

BACKEND_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
cd "$BACKEND_DIR"

# ---------- env ----------
if [[ -f .env ]]; then
  set -a
  # shellcheck disable=SC1091
  source .env
  set +a
else
  echo "warn: backend/.env not found - using defaults (cp .env.example .env)" >&2
fi

INTERVAL="${CLEAVE_MM_FUNDING_WATCH_SECS:-300}"

# ---------- build ----------
echo "==> cargo build (preflight)"
cargo build --quiet -p cleave-lister

echo "==> MM funding watch: re-checking every ${INTERVAL}s (Ctrl-C to stop)"
while true; do
  ts="$(date -u '+%Y-%m-%dT%H:%M:%SZ')"
  if ./target/debug/cleave-preflight; then
    echo "[$ts] funding check OK"
  else
    echo "[$ts] WARN: funding pre-flight failed (will retry in ${INTERVAL}s)" >&2
  fi
  sleep "$INTERVAL"
done
