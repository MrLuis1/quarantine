#!/bin/bash
# First boot of the base VM (guest user): per-user tooling.
# Inputs (Lima params): QUARANTINE_DOCKER, QUARANTINE_NODE, QUARANTINE_PYTHON.
set -Eeux -o pipefail
marker="$HOME/.quarantine/user-done"
[ -f "$marker" ] && exit 0
# On failure leave a marker so the readiness probe fails fast instead of timing out.
mkdir -p "$(dirname "$marker")"
rm -f "$HOME/.quarantine/user-failed"
trap 'touch "$HOME/.quarantine/user-failed"' ERR

if [ "${PARAM_QUARANTINE_DOCKER:-false}" = "true" ]; then
  systemctl --user start dbus || true
  dockerd-rootless-setuptool.sh install
  docker context use rootless
fi

if [ "${PARAM_QUARANTINE_NODE:-false}" = "true" ]; then
  export NVM_DIR="$HOME/.nvm"
  curl -fsSL https://raw.githubusercontent.com/nvm-sh/nvm/v0.40.3/install.sh | PROFILE="$HOME/.bashrc" bash
  # shellcheck source=/dev/null
  . "$NVM_DIR/nvm.sh"
  nvm install --lts
  nvm alias default 'lts/*'
  # Node >= 25 ships without corepack.
  npm install -g pnpm
fi

if [ "${PARAM_QUARANTINE_PYTHON:-false}" = "true" ]; then
  curl -LsSf https://astral.sh/uv/install.sh | sh
fi

mkdir -p "$(dirname "$marker")"
touch "$marker"
