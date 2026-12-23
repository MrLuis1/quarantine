#!/bin/bash
# First boot of the base VM (root): system packages and optional tools.
# Inputs (Lima params): QUARANTINE_DOCKER.
set -Eeux -o pipefail
marker=/var/lib/quarantine/system-done
[ -f "$marker" ] && exit 0
# On failure leave a marker so the readiness probe fails fast instead of timing out.
mkdir -p "$(dirname "$marker")"
rm -f /var/lib/quarantine/system-failed
trap 'touch /var/lib/quarantine/system-failed' ERR

export DEBIAN_FRONTEND=noninteractive
apt-get update
apt-get install -y git curl ca-certificates build-essential unzip jq ripgrep fd-find \
  python3 python3-venv python3-pip eza
ln -sf /usr/bin/fdfind /usr/local/bin/fd

if [ "${PARAM_QUARANTINE_DOCKER:-false}" = "true" ] && ! command -v docker >/dev/null; then
  apt-get install -y uidmap dbus-user-session
  curl -fsSL -o /tmp/get-docker.sh https://get.docker.com
  sh /tmp/get-docker.sh
  rm -f /tmp/get-docker.sh
  # Rootless only: the system daemon stays off.
  systemctl disable --now docker.service docker.socket containerd.service containerd.socket || true
  systemctl mask docker.service docker.socket containerd.service containerd.socket || true
fi

mkdir -p "$(dirname "$marker")"
touch "$marker"
