#!/usr/bin/env bash
set -u
url="${1:?usage: open-browser.sh URL}"
timeout_s="${2:-300}"

for _ in $(seq "$timeout_s"); do
  if curl -sS --connect-timeout 2 --max-time 5 -o /dev/null "$url" 2>/dev/null; then
    break
  fi
  sleep 1
done
curl -sS --connect-timeout 2 --max-time 5 -o /dev/null "$url" 2>/dev/null || exit 0

if command -v wslview >/dev/null 2>&1; then
  wslview "$url"
elif [ -n "${WSL_DISTRO_NAME:-}" ] && command -v explorer.exe >/dev/null 2>&1; then
  explorer.exe "$url" || true
elif command -v xdg-open >/dev/null 2>&1; then
  xdg-open "$url" >/dev/null 2>&1
elif command -v open >/dev/null 2>&1; then
  open "$url"
fi
