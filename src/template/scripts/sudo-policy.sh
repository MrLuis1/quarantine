#!/bin/bash
# Per boot (root): sudo always asks for this sandbox's password and never caches it.
# cloud-init rewrites 90-cloud-init-users with NOPASSWD:ALL on every boot; the zz-quarantine-*
# files load later and win (last match). zz-quarantine-1-password is written by `quarantine new`.
# Inputs (Lima params): QUARANTINE_USER.
set -eu -o pipefail
user="${PARAM_QUARANTINE_USER:?}"

cat > /etc/sudoers.d/zz-quarantine-2-firewall <<SUDOERS
Defaults:${user} timestamp_timeout=0
${user} ALL=(root) NOPASSWD: /usr/sbin/nft list table inet quarantine_fw
SUDOERS
chmod 0440 /etc/sudoers.d/zz-quarantine-2-firewall
visudo -cq

# Lima copies the host user's full name into GECOS; keep the guest anonymous.
usermod -c "quarantine" "$user"

# cloud-init re-locks the password on boot; restore the one chosen for this sandbox.
if [ -f /etc/quarantine/password-hash ]; then
  usermod -p "$(cat /etc/quarantine/password-hash)" "$user"
fi
