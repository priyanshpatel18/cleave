#!/usr/bin/env bash
# One-shot provisioning for a fresh Ubuntu 24.04 EC2 box to run the CLEAVE
# backend + market makers. Idempotent: safe to re-run. Run as the default
# `ubuntu` user (NOT root): `bash aws-setup.sh`.
set -euo pipefail

REPO_URL="${REPO_URL:-https://github.com/priyanshpatel18/cleavemarkets}"
CLONE_DIR="${CLONE_DIR:-$HOME/cleave}"

echo "==> apt deps"
sudo apt-get update -y
sudo apt-get install -y build-essential pkg-config libssl-dev git curl ca-certificates

# Swap: cargo build OOMs on a 1GB t2.micro. Add 4G swap if RAM < 2GB.
mem_mb=$(awk '/MemTotal/ {print int($2/1024)}' /proc/meminfo)
if [[ "$mem_mb" -lt 2000 && ! -f /swapfile ]]; then
  echo "==> ${mem_mb}MB RAM - adding 4G swapfile for the build"
  sudo fallocate -l 4G /swapfile
  sudo chmod 600 /swapfile
  sudo mkswap /swapfile
  sudo swapon /swapfile
  echo '/swapfile none swap sw 0 0' | sudo tee -a /etc/fstab >/dev/null
fi

if ! command -v docker >/dev/null; then
  echo "==> docker"
  curl -fsSL https://get.docker.com | sudo sh
  sudo usermod -aG docker "$USER"
  echo "    added $USER to docker group - re-login (or 'newgrp docker') before starting services"
fi

if ! command -v cargo >/dev/null && [[ ! -f "$HOME/.cargo/env" ]]; then
  echo "==> rust toolchain"
  curl --proto '=https' --tlsv1.2 -sSf https://sh.rustup.rs | sh -s -- -y
fi
# shellcheck disable=SC1091
[[ -f "$HOME/.cargo/env" ]] && source "$HOME/.cargo/env"

if [[ ! -d "$CLONE_DIR/.git" ]]; then
  echo "==> clone $REPO_URL -> $CLONE_DIR"
  git clone "$REPO_URL" "$CLONE_DIR"
fi

echo "==> warm build"
cargo build --quiet --manifest-path "$CLONE_DIR/backend/Cargo.toml"

cat <<EOF

==> base setup done.

Next:
  1. cp $CLONE_DIR/backend/.env.example $CLONE_DIR/backend/.env
     and fill it in (inline keypairs OK: CLEAVE_KEYPAIR=[..], MM keys, MINT_AUTHORITY).
  2. Install the systemd units (see backend/deploy/README.md).
  3. Set up the Cloudflare Tunnel for the gateway.

EOF
