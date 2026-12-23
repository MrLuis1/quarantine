#!/bin/bash
# Readiness probe: wait for the first-boot provisioning, but fail fast if it failed.
set -eu
for _ in $(seq 1 180); do
  [ -f /var/lib/quarantine/system-failed ] && { echo "system provisioning failed" >&2; exit 1; }
  [ -f /var/lib/quarantine/system-done ] && exit 0
  sleep 5
done
echo "system provisioning did not finish within 15 minutes" >&2
exit 1
