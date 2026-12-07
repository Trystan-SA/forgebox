#!/usr/bin/env bash
set -u
cd "$(dirname "$0")/.."
compose=(docker compose -f docker-compose.dev.yml)
interval="${1:-1}"
stamp="$(mktemp)"
trap 'rm -f "$stamp" "$stamp.next"' EXIT

wait_running() {
  until "${compose[@]}" exec -T "$1" true >/dev/null 2>&1; do sleep 1; done
}

push() {
  local service="$1" root="$2" dest="$3"; shift 3
  local files
  files="$(cd "$root" && find . "$@" -type f -newer "$stamp" -print0 | tr '\0' '\n')"
  [ -z "$files" ] && return 0
  (cd "$root" && printf '%s\n' "$files" | tar -c -T -) \
    | "${compose[@]}" exec -T "$service" tar -x -C "$dest" \
    || echo "dev-sync: $service: copy failed" >&2
}

wait_running backend
wait_running dashboard
touch "$stamp"
while sleep "$interval"; do
  touch "$stamp.next"
  push backend . /workspace \
    \( -path ./.git -o -path ./target -o -path ./bin -o -path ./tmp -o -path ./node_modules -o -path ./web \) -prune -o
  push dashboard web /app \
    \( -path ./node_modules -o -path ./.svelte-kit -o -path ./build \) -prune -o
  mv "$stamp.next" "$stamp"
done
