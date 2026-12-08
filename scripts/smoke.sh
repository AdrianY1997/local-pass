#!/usr/bin/env bash
set -euo pipefail
cd "$(dirname "$0")/.."
: "${PAAS_TOKEN:?Export PAAS_TOKEN first}"
work="$(mktemp -d)"
trap 'rm -rf "$work"' EXIT
site="smoke-$(date +%s)-$RANDOM"
api="http://127.0.0.1:8080/sites/$site"
url="http://$site.localhost:8081/"
zip_site() {
  local version="$1"
  printf '<h1>version-%s</h1>\n' "$version" > "$work/index.html"
  (cd "$work" && zip -q "$version.zip" index.html)
}
request() { curl --noproxy '*' -fsS -H "Authorization: Bearer $PAAS_TOKEN" "$@"; }
site_get() { curl --noproxy '*' -fsS --resolve "$site.localhost:8081:127.0.0.1" "$url"; }
zip_site 1
first=$(request -H 'Content-Type: application/zip' --data-binary "@$work/1.zip" "$api/deployments" | jq -er .release)
site_get | grep -q version-1
project_api="http://127.0.0.1:8080/api/v1/projects/$site"
project=$(request "$project_api")
[[ "$(jq -er .project.slug <<< "$project")" == "$site" ]]
[[ "$(jq -er .project.current_release <<< "$project")" == "$first" ]]
zip_site 2
second=$(request -H 'Content-Type: application/zip' --data-binary "@$work/2.zip" "$api/deployments" | jq -er .release)
site_get | grep -q version-2
project=$(request "$project_api")
[[ "$(jq -er .project.current_release <<< "$project")" == "$second" ]]
[[ "$(jq -er .project.release_count <<< "$project")" == "2" ]]
[[ "$(request "$api/deployments" | jq -er .current)" == "$second" ]]
# A rejected archive must not change the live release.
printf 'not a ZIP' > "$work/bad.zip"
status=$(curl --noproxy '*' -sS -o /dev/null -w '%{http_code}' -H "Authorization: Bearer $PAAS_TOKEN" --data-binary "@$work/bad.zip" "$api/deployments")
[[ "$status" == 400 ]]
site_get | grep -q version-2
# Unauthorized rollback must not work.
status=$(curl --noproxy '*' -sS -o /dev/null -w '%{http_code}' -X POST "$api/rollback/$first")
[[ "$status" == 401 ]]
request -X POST "$api/rollback/$first" | jq -e --arg first "$first" '.current == $first' >/dev/null
site_get | grep -q version-1
project=$(request "$project_api")
[[ "$(jq -er .project.current_release <<< "$project")" == "$first" ]]
printf 'OK: deploy, history, catalog, rejected archive, auth, rollback (%s)\n' "$site"
