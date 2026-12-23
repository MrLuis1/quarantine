#!/bin/bash
# First boot of the base VM (guest user): per-user tooling.
# Inputs (Lima params): QUARANTINE_DOCKER, QUARANTINE_NODE, QUARANTINE_PYTHON, QUARANTINE_PERSONAL.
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
  # Pinned and verified before it runs.
  curl -fsSL -o /tmp/nvm-install.sh https://raw.githubusercontent.com/nvm-sh/nvm/v0.40.3/install.sh
  echo "2d8359a64a3cb07c02389ad88ceecd43f2fa469c06104f92f98df5b6f315275f  /tmp/nvm-install.sh" | sha256sum -c -
  PROFILE="$HOME/.bashrc" bash /tmp/nvm-install.sh
  rm -f /tmp/nvm-install.sh
  # shellcheck source=/dev/null
  . "$NVM_DIR/nvm.sh"
  nvm install --lts
  nvm alias default 'lts/*'
  # Node >= 25 ships without corepack.
  npm install -g pnpm
fi

if [ "${PARAM_QUARANTINE_PYTHON:-false}" = "true" ]; then
  # Pinned and verified before it runs.
  curl -LsSf -o /tmp/uv-install.sh https://astral.sh/uv/0.14.0/install.sh
  echo "1cf969be5fcc047c827961e3d01261692caa370a456a3c422cdb1e8baed247f3  /tmp/uv-install.sh" | sha256sum -c -
  sh /tmp/uv-install.sh
  rm -f /tmp/uv-install.sh
fi

# Record the personal setup this VM was built with (also shown by `quarantine doctor`).
printf '%s\n' "${PARAM_QUARANTINE_PERSONAL:-}" > "$HOME/.quarantine/personal"

# Friendlier listings (eza: one entry per line, folders first, icons by file type), loaded by
# every interactive shell through ~/.quarantine/aliases.sh.
cat > "$HOME/.quarantine/aliases.sh" <<'ALIASES'
alias ls='eza -1 --group-directories-first --icons=auto'
alias la='eza -1a --group-directories-first --icons=auto'
alias ll='eza -la --group-directories-first --icons=auto --git --header'
alias tree='eza --tree --level=2 --group-directories-first --icons=auto --git-ignore'
ALIASES
grep -q 'quarantine/aliases.sh' "$HOME/.bashrc" 2>/dev/null \
  || printf '\n[ -f "$HOME/.quarantine/aliases.sh" ] && . "$HOME/.quarantine/aliases.sh"\n' >> "$HOME/.bashrc"

mkdir -p "$(dirname "$marker")"
touch "$marker"
