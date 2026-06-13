#!/usr/bin/env bash
# Run the CLEAVE market maker(s), separately from the venue backend.
# The backend (backend/run-all.sh) provides the ws stream, oracle feed/mark,
# delegation, settlement, and the daily market roll. This script runs ONLY the
# quoters that trade against it: the main MM (CLEAVE_KEYPAIR) plus any extra
# CLEAVE_MM{n}_KEYPAIR instances (see setup-mms.sh).
#
#   bun run mm:all               # from the repo root, or:
#   backend/run-mm.sh
#
# Env comes from backend/.env. Each MM bootstraps its Position per market
# (deposit + delegate); the funding pre-flight tops every MM wallet up to the
# collateral floor (CLEAVE_MM_MIN_BALANCE_MICRO, default $1M) first.
#
# Portable to macOS bash 3.2: no negative array subscripts, no GNU sed.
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

# ---------- build ----------
echo "==> cargo build (mm + preflight)"
cargo build --quiet -p cleave-mm -p cleave-lister

# ---------- MM funding pre-flight + top-up ----------
# Verifies every MM token account exists, holds the active collateral mint, and
# tops it up to the collateral floor (CLEAVE_MM_MIN_BALANCE_MICRO, default $1M)
# by minting the shortfall with the mint authority (never burns) - so the fleet
# boots fully funded on every run. Skip with CLEAVE_SKIP_PREFLIGHT=1.
if [[ "${CLEAVE_SKIP_PREFLIGHT:-0}" != "1" ]]; then
  echo "==> MM funding pre-flight"
  if ! ./target/debug/cleave-preflight; then
    echo "error: pre-flight failed - fund the MM token accounts (or set CLEAVE_SKIP_PREFLIGHT=1 to bypass)" >&2
    exit 1
  fi
fi

# Job control on so killing -PID takes down each service + its log-prefixer.
set -m

PIDS=()
cleanup() {
  trap - INT TERM EXIT
  echo
  echo "==> stopping market makers"
  for pid in ${PIDS[@]+"${PIDS[@]}"}; do
    kill -- -"$pid" 2>/dev/null || true
  done
  wait 2>/dev/null || true
}
trap cleanup INT TERM EXIT

prefix_logs() {
  local tag="$1" line
  while IFS= read -r line; do
    printf '[%s] %s\n' "$tag" "$line"
  done
}

# ---------- main MM (CLEAVE_KEYPAIR) ----------
"./target/debug/cleave-mm" 2>&1 | prefix_logs "mm" &
pid=$!
PIDS+=("$pid")
echo "==> started mm (pid $pid)"

# ---------- extra MMs (mm2..mm6) ----------
# One cleave-mm instance per configured CLEAVE_MM{n}_KEYPAIR. Per-instance
# overrides fall back to the global CLEAVE_MM_* values; MODE=taker turns one
# into a flow bot.
for n in 2 3 4 5 6; do
  kp_var="CLEAVE_MM${n}_KEYPAIR"
  [[ -n "${!kp_var:-}" ]] || continue
  tok_var="CLEAVE_MM${n}_TOKEN"; spread_var="CLEAVE_MM${n}_SPREAD_BPS"
  size_var="CLEAVE_MM${n}_SIZE_MICRO"; mode_var="CLEAVE_MM${n}_MODE"
  dep_var="CLEAVE_MM${n}_DEPOSIT_MICRO"; int_var="CLEAVE_MM${n}_INTERVAL_MS"
  lvl_var="CLEAVE_MM${n}_LEVELS"; tick_var="CLEAVE_MM${n}_TICK_BPS"
  env CLEAVE_KEYPAIR="${!kp_var}" \
      CLEAVE_MM_TOKEN="${!tok_var:-${CLEAVE_MM_TOKEN:-}}" \
      CLEAVE_MM_SPREAD_BPS="${!spread_var:-${CLEAVE_MM_SPREAD_BPS:-}}" \
      CLEAVE_MM_SIZE_MICRO="${!size_var:-${CLEAVE_MM_SIZE_MICRO:-}}" \
      CLEAVE_MM_MODE="${!mode_var:-maker}" \
      CLEAVE_MM_DEPOSIT_MICRO="${!dep_var:-${CLEAVE_MM_DEPOSIT_MICRO:-}}" \
      CLEAVE_MM_INTERVAL_MS="${!int_var:-${CLEAVE_MM_INTERVAL_MS:-}}" \
      CLEAVE_MM_LEVELS="${!lvl_var:-${CLEAVE_MM_LEVELS:-}}" \
      CLEAVE_MM_TICK_BPS="${!tick_var:-${CLEAVE_MM_TICK_BPS:-}}" \
    "./target/debug/cleave-mm" 2>&1 | prefix_logs "mm$n" &
  pid=$!
  PIDS+=("$pid")
  echo "==> started mm$n (pid $pid, ${!mode_var:-maker})"
done

echo
echo "==> market makers up. Ctrl-C to stop."
wait
