#!/usr/bin/env bash
set -euo pipefail

: "${PAAS_TOKEN:?Export PAAS_TOKEN first}"
API="http://127.0.0.1:8080"

expect_status() {
  local expected="$1"
  shift
  local actual
  actual="$(curl --noproxy '*' -sS -o /dev/null -w '%{http_code}' "$@")"
  if [[ "$actual" != "$expected" ]]; then
    printf 'ERROR: expected HTTP %s, received %s\n' "$expected" "$actual" >&2
    return 1
  fi
}

expect_status 200 "$API/health"
expect_status 421 -H 'Host: attacker.example:8080' "$API/health"
expect_status 403 -H 'Origin: http://attacker.example' "$API/health"
expect_status 200 \
  -H 'Host: localhost:8080' \
  -H 'Origin: http://localhost:8080' \
  "$API/health"
expect_status 401 \
  -H 'Authorization: Bearer definitely-not-the-admin-token' \
  "$API/usage"
expect_status 200 \
  -H "Authorization: Bearer $PAAS_TOKEN" \
  "$API/usage"

echo "OK: API Host allowlist, same-origin policy, Bearer auth and security status codes"
