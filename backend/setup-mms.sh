#!/usr/bin/env bash
# One-time setup for extra market makers (mm2..mmN): generates a keypair per
# instance, funds it with devnet SOL (airdrop) and devnet USDC (transferred
# from the CLEAVE_KEYPAIR admin wallet's token account), and prints the .env
# block run-all.sh consumes. Idempotent: existing keypairs are reused, funding
# is topped up only when below target.
#
#   backend/setup-mms.sh            # mm2..mm4 (two makers + one taker)
#   COUNT=2 backend/setup-mms.sh    # mm2..mm3 only
#   USDC_PER_MM=10 backend/setup-mms.sh
#
# Needs: solana + spl-token CLIs, backend/.env (for CLEAVE_KEYPAIR).
set -euo pipefail

BACKEND_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
cd "$BACKEND_DIR"
[[ -f .env ]] && { set -a; source .env; set +a; }

COUNT="${COUNT:-3}"                       # how many extra MMs (mm2..mm$((COUNT+1)))
USDC_PER_MM="${USDC_PER_MM:-6}"           # devnet USDC to seed each wallet with
SOL_PER_MM="${SOL_PER_MM:-2}"
USDC_MINT="${CLEAVE_COLLATERAL_MINT:-4zMMC9srt5Ri5X14GAgXhaHii3GnPAEERYPJgZJDncDU}"
ADMIN_KP="${CLEAVE_KEYPAIR:-$HOME/.config/solana/id.json}"
ADMIN_KP="${ADMIN_KP/#\~/$HOME}"
URL="${CLEAVE_BASE_RPC_URL:-https://api.devnet.solana.com}"

echo "==> funding source: $ADMIN_KP (USDC mint $USDC_MINT)"
ENV_BLOCK=""

for n in $(seq 2 $((COUNT + 1))); do
  kp="$HOME/.config/solana/cleave-mm$n.json"
  if [[ ! -f "$kp" ]]; then
    solana-keygen new --no-bip39-passphrase --silent -o "$kp"
    echo "==> mm$n: generated $kp"
  fi
  pk="$(solana-keygen pubkey "$kp")"
  echo "==> mm$n: $pk"

  # SOL for fees: transfer from the admin wallet (devnet airdrops rate-limit).
  bal="$(solana balance "$pk" -u "$URL" 2>/dev/null | awk '{print int($1)}')"
  if [[ "${bal:-0}" -lt 1 ]]; then
    solana transfer --keypair "$ADMIN_KP" "$pk" "$SOL_PER_MM" \
      --allow-unfunded-recipient -u "$URL" >/dev/null
    echo "    SOL: sent $SOL_PER_MM from admin"
  fi

  # USDC: transfer from the admin wallet when it has enough; otherwise point
  # at the Circle faucet (10 devnet USDC/hr per address, sent to the wallet).
  ata="$(spl-token address --token "$USDC_MINT" --owner "$pk" -u "$URL" --verbose 2>/dev/null | awk '/Associated token address/ {print $4}')"
  cur="$(spl-token balance --address "$ata" -u "$URL" 2>/dev/null || echo 0)"
  admin_usdc="$(spl-token balance "$USDC_MINT" --owner "$ADMIN_KP" -u "$URL" 2>/dev/null || echo 0)"
  if (( $(echo "${cur:-0} >= $USDC_PER_MM" | bc -l) )); then
    echo "    USDC: $cur already there (ata $ata)"
  elif (( $(echo "${admin_usdc:-0} >= $USDC_PER_MM" | bc -l) )); then
    spl-token transfer "$USDC_MINT" "$USDC_PER_MM" "$pk" \
      --owner "$ADMIN_KP" --fee-payer "$ADMIN_KP" \
      --fund-recipient --allow-unfunded-recipient -u "$URL" >/dev/null
    echo "    USDC: sent $USDC_PER_MM (ata $ata)"
  else
    echo "    USDC: admin wallet has only $admin_usdc — faucet $USDC_PER_MM to $pk"
    echo "          at https://faucet.circle.com (Solana devnet USDC), then re-run."
  fi

  ENV_BLOCK+="CLEAVE_MM${n}_KEYPAIR=$kp"$'\n'
  ENV_BLOCK+="CLEAVE_MM${n}_TOKEN=$ata"$'\n'
done

cat <<EOF

==> add to backend/.env (last MM is the flow taker; tune freely):
$ENV_BLOCK# per-instance overrides (fall back to the global CLEAVE_MM_* values):
CLEAVE_MM2_SPREAD_BPS=30
CLEAVE_MM3_SPREAD_BPS=80
CLEAVE_MM$((COUNT + 1))_MODE=taker
EOF
