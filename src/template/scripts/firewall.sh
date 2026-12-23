#!/bin/bash
# Per boot (root): egress firewall.
# - Always: DNS only to the configured resolvers. Lima also offers the host (192.168.5.2) as a
#   resolver through DHCP; using it would leak local and VPN names, so it is refused.
# - With block_lan: no traffic to the local network, while the Internet keeps working.
# Inputs (Lima params): QUARANTINE_BLOCK_LAN, QUARANTINE_DNS_V4, QUARANTINE_DNS_V6.
set -eu -o pipefail

# QUARANTINE_FIREWALL_PRINT=1 prints the ruleset and exits (used by the host-side tests).
print_only="${QUARANTINE_FIREWALL_PRINT:-}"
if [ -z "$print_only" ]; then
  command -v nft >/dev/null || { apt-get update -qq && apt-get install -y -qq nftables; }
fi

join() { local IFS=,; echo "$*"; }
# shellcheck disable=SC2086 # word splitting of the space-separated lists is intended
v4="$(join ${PARAM_QUARANTINE_DNS_V4:-})"
# shellcheck disable=SC2086
v6="$(join ${PARAM_QUARANTINE_DNS_V6:-})"

rules() {
  echo '#!/usr/sbin/nft -f'
  echo 'table inet quarantine_fw'
  echo 'delete table inet quarantine_fw'
  echo 'table inet quarantine_fw {'
  echo '  chain output {'
  echo '    type filter hook output priority 0; policy accept;'
  echo '    ct state established,related accept'
  echo '    oifname "lo" accept'
  if [ -n "$v4" ]; then
    echo "    ip daddr { $v4 } udp dport 53 accept"
    echo "    ip daddr { $v4 } tcp dport 53 accept"
  fi
  if [ -n "$v6" ]; then
    echo "    ip6 daddr { $v6 } udp dport 53 accept"
    echo "    ip6 daddr { $v6 } tcp dport 53 accept"
  fi
  echo '    udp dport 53 reject'
  echo '    tcp dport 53 reject'
  if [ "${PARAM_QUARANTINE_BLOCK_LAN:-true}" = "true" ]; then
    echo '    ip daddr { 0.0.0.0/8, 10.0.0.0/8, 100.64.0.0/10, 169.254.0.0/16, 172.16.0.0/12, 192.0.0.0/24, 192.168.0.0/16, 198.18.0.0/15, 224.0.0.0/4, 255.255.255.255 } reject'
    echo '    meta l4proto ipv6-icmp accept'
    echo '    ip6 daddr { fc00::/7, fe80::/10, ff00::/8 } reject'
  fi
  echo '  }'
  echo '}'
}

if [ -n "$print_only" ]; then
  rules
  exit 0
fi
rules > /etc/nftables.conf

systemctl enable nftables.service >/dev/null 2>&1 || true
nft -f /etc/nftables.conf
