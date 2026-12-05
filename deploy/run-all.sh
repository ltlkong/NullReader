#!/usr/bin/env bash
# Supervise the same role entrypoints used by the distributed deployment.
set -euo pipefail

readonly entrypoint=/usr/local/bin/nullreader-entrypoint
readonly state_dir=/tmp/nullreader-bundled
readonly roles_file="$state_dir/roles"

if [[ ${1:-} == health ]]; then
  test -s "$roles_file"
  while read -r pid role; do
    [[ $(readlink "/proc/$pid/exe") == "/opt/nullreader/bin/nr-$role" ]] || exit 1
  done < "$roles_file"
  exec curl -fsS --max-time 3 -o /dev/null http://127.0.0.1:8088/healthz
fi

mkdir -p "$state_dir"
rm -f "$roles_file" "$state_dir/starting"
pids=()

stop_roles() {
  trap '' TERM INT
  if (( ${#pids[@]} )); then
    kill -TERM "${pids[@]}" 2>/dev/null || true
    wait "${pids[@]}" 2>/dev/null || true
  fi
}
trap stop_roles EXIT
trap 'exit 0' TERM INT

start_role() {
  "$entrypoint" "$1" &
  pids+=("$!")
  printf '%s %s\n' "$!" "$1" >> "$state_dir/starting"
}

"$entrypoint" relay-ca
start_role worker

if [[ -z ${NR_CONFIG:-} ]]; then
  # The worker creates and prepares the default configuration. Other roles
  # use a stable copy once initialization and migrations have finished.
  deadline=$((SECONDS + 180))
  until curl -fsS --max-time 2 -o /dev/null "${WORKER_URL:?}/healthz" 2>/dev/null; do
    if ! kill -0 "${pids[0]}" 2>/dev/null || (( SECONDS >= deadline )); then
      echo '[nullreader] worker failed to become ready' >&2
      exit 1
    fi
    sleep 1
  done
  cp /tmp/nullreader/config.yaml "$state_dir/config.yaml"
  export NR_CONFIG="$state_dir/config.yaml"
fi

for role in planner parser scraper-wreq scraper-wreqlightpanda scraper-chrome gateway; do
  start_role "$role"
done
mv "$state_dir/starting" "$roles_file"

while true; do
  while read -r pid role; do
    if ! kill -0 "$pid" 2>/dev/null; then
      status=0
      wait "$pid" || status=$?
      echo "[nullreader] $role exited with status $status" >&2
      exit "$(( status == 0 ? 1 : status ))"
    fi
  done < "$roles_file"
  sleep 1
done
