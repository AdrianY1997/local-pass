#!/usr/bin/env bash
set -euo pipefail

if [[ "${EUID}" -ne 0 ]]; then
  echo "Run with: sudo bash scripts/install-systemd.sh" >&2
  exit 1
fi

PROJECT_ROOT="$(cd -- "$(dirname -- "${BASH_SOURCE[0]}")/.." && pwd)"
BINARY="$PROJECT_ROOT/target/release/local-paas"
UNIT_SOURCE="$PROJECT_ROOT/packaging/systemd/local-paas.service"
TOKEN_FILE="/etc/local-paas/api-token"

for command in systemctl useradd openssl install; do
  command -v "$command" >/dev/null 2>&1 || {
    echo "Missing required command: $command" >&2
    exit 1
  }
done

[[ -d /run/systemd/system ]] || {
  echo "systemd is not running. Enable systemd in this WSL distro or use a systemd-based Linux host." >&2
  exit 1
}
[[ -x "$BINARY" ]] || {
  echo "Release binary not found. Run: cargo build --release --locked" >&2
  exit 1
}
[[ -f "$UNIT_SOURCE" ]] || {
  echo "Unit file not found: $UNIT_SOURCE" >&2
  exit 1
}

if ! id local-paas >/dev/null 2>&1; then
  useradd --system --user-group --home-dir /var/lib/local-paas --shell /usr/sbin/nologin local-paas
fi

install -d -o root -g root -m 0755 /etc/local-paas
if [[ ! -s "$TOKEN_FILE" ]]; then
  token_tmp="$(mktemp)"
  trap 'rm -f "$token_tmp"' EXIT
  openssl rand -hex 32 > "$token_tmp"
  install -o root -g root -m 0600 "$token_tmp" "$TOKEN_FILE"
  rm -f "$token_tmp"
  trap - EXIT
else
  chown root:root "$TOKEN_FILE"
  chmod 0600 "$TOKEN_FILE"
fi

install -d -o local-paas -g local-paas -m 0750 /var/lib/local-paas/deployments
install -D -o root -g root -m 0755 "$BINARY" /usr/local/bin/local-paas
install -D -o root -g root -m 0644 "$UNIT_SOURCE" /etc/systemd/system/local-paas.service
install -D -o root -g root -m 0644 "$PROJECT_ROOT/docs/SYSTEMD.md" /usr/local/share/doc/local-paas/SYSTEMD.md

systemctl daemon-reload
systemctl enable local-paas.service
systemctl restart local-paas.service
if ! systemctl is-active --quiet local-paas.service; then
  systemctl --no-pager --full status local-paas.service || true
  journalctl -u local-paas.service -n 60 --no-pager || true
  exit 1
fi

echo "Local PaaS is active as the dedicated local-paas user."
echo "API:     http://127.0.0.1:8080"
echo "Gateway: http://<site>.localhost:8081"
echo "Admin token: sudo cat $TOKEN_FILE"
echo "Data:    /var/lib/local-paas/deployments"
echo "Logs:    sudo journalctl -u local-paas -f"
