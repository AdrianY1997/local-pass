#!/usr/bin/env bash
set -euo pipefail

PROJECT_ROOT="$(cd -- "$(dirname -- "${BASH_SOURCE[0]}")/.." && pwd)"
TOKEN_FILE="/etc/local-paas/api-token"
UNIT="local-paas.service"

if [[ "${EUID}" -ne 0 ]]; then
  exec sudo bash "$0" "$@"
fi

[[ -s "$TOKEN_FILE" ]] || {
  echo "Missing systemd credential file: $TOKEN_FILE" >&2
  exit 1
}
export PAAS_TOKEN="$(tr -d '\r\n' < "$TOKEN_FILE")"
[[ "${#PAAS_TOKEN}" -ge 32 ]] || {
  echo "Systemd API token is invalid" >&2
  exit 1
}

api() {
  curl --noproxy '*' -fsS -H "Authorization: Bearer $PAAS_TOKEN" "$@"
}
wait_health() {
  for _ in $(seq 1 30); do
    if curl --noproxy '*' -fsS http://127.0.0.1:8080/health >/dev/null 2>&1; then
      return 0
    fi
    sleep 1
  done
  echo "Local PaaS did not become healthy" >&2
  journalctl -u "$UNIT" -n 80 --no-pager >&2 || true
  return 1
}
current_release() {
  api "http://127.0.0.1:8080/sites/$SITE/deployments" | jq -er .current
}
catalog_current_release() {
  api "http://127.0.0.1:8080/api/v1/projects/$SITE" | jq -er .project.current_release
}
check_gateway() {
  curl --noproxy '*' --resolve "$SITE.localhost:8081:127.0.0.1" \
    "http://$SITE.localhost:8081/" | grep -q 'version-1'
}

[[ "$(systemctl show -p User --value "$UNIT")" == "local-paas" ]] || {
  echo "Service is not configured to run as local-paas" >&2
  exit 1
}

# A previous test attempt may have exhausted StartLimitBurst even though
# every stop was clean. Clear only the historical rate-limit counter so this
# deliberate test run can start from a known state.
systemctl reset-failed "$UNIT"
if ! systemctl is-active --quiet "$UNIT"; then
  systemctl start "$UNIT"
fi
wait_health
SMOKE_OUTPUT="$(bash "$PROJECT_ROOT/scripts/smoke.sh")"
printf '%s\n' "$SMOKE_OUTPUT"
SITE="$(sed -n 's/.*(\(smoke-[^)]*\)).*/\1/p' <<< "$SMOKE_OUTPUT")"
[[ -n "$SITE" ]] || {
  echo "Could not determine smoke-test site" >&2
  exit 1
}
BEFORE="$(current_release)"
[[ "$(catalog_current_release)" == "$BEFORE" ]] || {
  echo "Project catalog does not match the active filesystem release" >&2
  exit 1
}
check_gateway

systemctl restart "$UNIT"
wait_health
AFTER_RESTART="$(current_release)"
[[ "$BEFORE" == "$AFTER_RESTART" ]] || {
  echo "Release changed across systemd restart" >&2
  exit 1
}
[[ "$(catalog_current_release)" == "$BEFORE" ]] || {
  echo "Project catalog did not persist across systemd restart" >&2
  exit 1
}
check_gateway

systemctl stop "$UNIT"
if systemctl is-active --quiet "$UNIT"; then
  echo "Service remained active after systemctl stop" >&2
  exit 1
fi
systemctl start "$UNIT"
wait_health
AFTER_START="$(current_release)"
[[ "$BEFORE" == "$AFTER_START" ]] || {
  echo "Release changed across systemd stop/start" >&2
  exit 1
}
[[ "$(catalog_current_release)" == "$BEFORE" ]] || {
  echo "Project catalog did not persist across systemd stop/start" >&2
  exit 1
}
check_gateway

echo "OK: dedicated user, systemd restart, stop/start and catalog/release persistence ($SITE)"
