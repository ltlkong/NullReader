#!/usr/bin/env bash
# The image's entry (run by tini): `entrypoint.sh <role>`.
#
#   gateway | planner | worker | parser | scraper-wreq | scraper-chrome
#   scraper-wreqlightpanda | scraper-wreqmoli
#                   one service, started in place of this script (it is
#                   `nr-<role>` run on the config below)
#   relay-ca        makes the relay CA, once, and exits
#
# The services read their config file only, so a copy of nullreader.yaml is
# written with the values below set, when their variables are set:
#   VALKEY_URL POSTGRES_URL PLANNER_URL WORKER_URL S3_ENDPOINT
# NR_CONFIG names a config file of your own. An explicit relay host override
# is applied to a runtime copy. The custom configuration owns its bucket setup.
set -euo pipefail

ROLE=${1:?usage: entrypoint.sh <role>}
BIN=/opt/nullreader/bin
CA=/var/lib/nullreader/relay-ca
CA_PUBLIC=/var/lib/nullreader/relay-ca-public
RUN=/tmp/nullreader
CONFIG=$RUN/config.yaml
mkdir -p "$RUN"

log() { echo "[entrypoint] $*"; }

# ---- the relay CA --------------------------------------------------------
# The light scrapers sign the certificates of the pages their renderers load
# (the CA's key stays in the scrapers' volume); each renderer trusts the
# certificate alone (the public volume). Made once by this role with the
# openssl commands below.
if [ "$ROLE" = relay-ca ]; then
  if [ ! -s "$CA/ca.pem" ] || [ ! -s "$CA/ca.key" ]; then
    (
      umask 077
      openssl genpkey -algorithm EC -pkeyopt ec_paramgen_curve:P-256 -out "$CA/ca.key"
      umask 022
      openssl req -x509 -new -key "$CA/ca.key" -sha256 -days 3650 \
        -subj '/CN=nullreader relay CA' \
        -addext 'basicConstraints=critical,CA:TRUE' \
        -addext 'keyUsage=critical,keyCertSign,cRLSign' \
        -out "$CA/ca.pem"
    ) 2>/dev/null
    log "made the relay CA in $CA"
  fi
  cp "$CA/ca.pem" "$CA_PUBLIC/ca.pem"
  chmod 0644 "$CA_PUBLIC/ca.pem"
  exit 0
fi

# ---- the config ----------------------------------------------------------
if [ -n "${NR_CONFIG:-}" ]; then
  CONFIG=$NR_CONFIG
else
  cp /opt/nullreader/nullreader.yaml "$CONFIG"
  set_top() { # key value: a top-level `key: ...` line
    if [ -n "$2" ]; then sed -i "s#^$1:.*#$1: $2#" "$CONFIG"; fi
  }
  set_top valkey_url "${VALKEY_URL:-}"
  set_top postgres_url "${POSTGRES_URL:-}"
  set_top planner_url "${PLANNER_URL:-}"
  set_top worker_url "${WORKER_URL:-}"
  # The file has one store, so one `endpoint:` line.
  if [ -n "${S3_ENDPOINT:-}" ]; then
    sed -i "s#^\(\s*endpoint:\).*#\1 ${S3_ENDPOINT}#" "$CONFIG"
  fi
fi

# This container's address on the renderers' network: the one of its
# addresses that `alias`, its name on that network alone (compose.yml),
# resolves to (several when it is scaled, one of them its own).
render_address() { # alias
  local own ip
  own=$(awk -v h="$HOSTNAME" '$2 == h { print $1 }' /etc/hosts)
  for ip in $(getent ahostsv4 "$1" | awk '{ print $1 }' | sort -u); do
    if grep -qxF "$ip" <<<"$own"; then
      echo "$ip"
      return 0
    fi
  done
  return 1
}

# The renderer connects back to this container's relay. The standard
# configuration uses the container's address on the renderers' network. With
# a mounted configuration, an explicit override is applied to a copy so the
# mount can stay read-only.
case "$ROLE" in
  scraper-wreqlightpanda | scraper-wreqmoli)
    if [ -z "${NR_CONFIG:-}" ] || [ -n "${NR_RELAY_HOST:-}" ]; then
      relay_host=${NR_RELAY_HOST:-auto}
      if [ "$relay_host" = auto ]; then
        alias=relay-${ROLE#scraper-}
        if ! relay_host=$(render_address "$alias"); then
          log "no address of this container on the renderers' network: $alias does not resolve to one (compose.yml gives it on \`render\`)"
          exit 1
        fi
      fi
      if [ "$CONFIG" != "$RUN/config.yaml" ]; then
        cp "$CONFIG" "$RUN/config.yaml"
        CONFIG=$RUN/config.yaml
      fi
      sed -i "s#^\(\s*host:\).*#\1 $relay_host#" "$CONFIG"
    fi
    ;;
esac

# ---- waiting -------------------------------------------------------------
# wait_for what command...: until the command succeeds, at most 120 s.
wait_for() {
  local what=$1 tries=0
  shift
  until "$@" >/dev/null 2>&1; do
    tries=$((tries + 1))
    if [ "$tries" -ge 240 ]; then
      log "$what not ready after 120 s"
      exit 1
    fi
    sleep 0.5
  done
  log "$what ready"
}

# A top-level key of the config: `top worker_url`.
top() { sed -n "s#^$1:[[:space:]]*##p" "$CONFIG" | head -n1; }
# A key of a section of the config: `section_key lightpanda cdp_url`.
section_key() {
  local value
  value=$(awk -v s="$1:" -v k="$2:" '$0 == s { on = 1; next } /^[^ #]/ { on = 0 } on && $1 == k { print $2; exit }' "$CONFIG")
  case "$value" in
    \"*\"|\'*\') value=${value:1:${#value}-2} ;;
  esac
  printf '%s\n' "$value"
}
# The `host port` of a URL (scheme://[user@]host:port/...).
host_port() {
  local rest=${1#*://}
  rest=${rest##*@}
  rest=${rest%%/*}
  echo "${rest%:*} ${rest##*:}"
}
tcp_open() { (exec 3<>"/dev/tcp/$1/$2") 2>/dev/null; }

# The worker applies the database migrations and loads the seed data: the
# other services start once it answers.
wait_worker() {
  wait_for worker curl -fs -o /dev/null "$(top worker_url)/healthz"
}

# The renderer a scraper drives, once its port is open.
wait_renderer() { # section
  local address host port
  address=$(section_key "$1" cdp_address)
  if [ -n "$address" ]; then
    host=${address%:*}
    port=${address##*:}
  else
    read -r host port < <(host_port "$(section_key "$1" cdp_url)")
  fi
  host=${host#\[}
  wait_for "$1" tcp_open "${host%\]}" "$port"
}

# The store's bucket, made once (the worker needs it there). The keys are the
# file's.
ensure_bucket() {
  local endpoint
  endpoint=$(sed -n 's#^[[:space:]]*endpoint:[[:space:]]*##p' "$CONFIG" | head -n1)
  local sign=(--aws-sigv4 "aws:amz:us-east-1:s3" --user nullreader:nullreader-secret)
  wait_for "S3 at $endpoint" curl -s -o /dev/null "$endpoint"
  if ! curl -fs -o /dev/null -I "${sign[@]}" "$endpoint/nullreader"; then
    curl -fsS -o /dev/null -X PUT "${sign[@]}" "$endpoint/nullreader"
    log "made the bucket nullreader at $endpoint"
  fi
}

# ---- the service ---------------------------------------------------------
case "$ROLE" in
  worker)
    if [ -z "${NR_CONFIG:-}" ]; then ensure_bucket; fi
    ;;
  gateway | planner | parser | scraper-wreq)
    wait_worker
    ;;
  scraper-wreqlightpanda)
    wait_worker
    wait_renderer lightpanda
    ;;
  scraper-wreqmoli)
    wait_worker
    wait_renderer moli
    ;;
  scraper-chrome)
    wait_worker
    wait_renderer chrome
    ;;
  *)
    echo "unknown role $ROLE" >&2
    exit 2
    ;;
esac
exec "$BIN/nr-$ROLE" "$CONFIG"
