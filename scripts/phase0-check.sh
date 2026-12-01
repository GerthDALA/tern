#!/usr/bin/env bash
# Reproducible Phase 0 check: discovery, mutual TLS, offline/reconnect,
# unknown-node rejection, and `tern nodes`. Uses throwaway XDG dirs.
set -euo pipefail
cd "$(dirname "$0")/.."
cargo build -q --features tern-node/nvidia
BIN=$PWD/target/debug
W=$(mktemp -d)
export XDG_DATA_HOME=$W/data XDG_CONFIG_HOME=$W/config
mkdir -p "$XDG_CONFIG_HOME/tern"
PIDS=()
cleanup() { kill "${PIDS[@]}" 2>/dev/null || true; rm -rf "$W"; }
trap cleanup EXIT
fail() { echo "FAIL: $*"; exit 1; }

# "chk-0c" sorts before "chk-a", so it is the one that dials: that exercises rejection.
FA=$("$BIN/ternd" --name chk-a --fingerprint)
FB=$("$BIN/ternd" --name chk-b --fingerprint)
cat > "$XDG_CONFIG_HOME/tern/peers.toml" <<T
[[peer]]
name = "chk-a"
fingerprint = "$FA"
[[peer]]
name = "chk-b"
fingerprint = "$FB"
T
cp "$XDG_CONFIG_HOME/tern/peers.toml" "$W/peers-c.toml"   # c trusts a and b; they don't trust c

start() { "$BIN/ternd" --name "$1" --port "$2" "${@:3}" >"$W/$1.log" 2>&1 & PIDS+=($!); LAST=$!; }
status_of() { "$BIN/tern" --node "$1" nodes 2>/dev/null | awk -v n="$2" '$1==n {print $3}'; }
wait_status() { # node peer want timeout
  for _ in $(seq "$4"); do [ "$(status_of "$1" "$2" || true)" = "$3" ] && return 0; sleep 1; done
  return 1
}

start chk-a 7011; start chk-b 7012; B_PID=$LAST
wait_status chk-a chk-b online 15 || fail "a never saw b online"
wait_status chk-b chk-a online 15 || fail "b never saw a online"
echo "ok: a and b connected"; "$BIN/tern" --node chk-a nodes

kill -9 "$B_PID"; T0=$SECONDS
wait_status chk-a chk-b offline 10 || fail "b not marked offline"
echo "ok: b offline after $((SECONDS - T0))s"

start chk-b 7012
wait_status chk-a chk-b online 15 || fail "b did not reconnect"
echo "ok: b reconnected"

start chk-0c 7013 --peers "$W/peers-c.toml"
sleep 8
grep -q "rejected connection" "$W/chk-a.log" || fail "a did not reject the unknown node"
! grep -q "chk-0c ONLINE" "$W/chk-a.log" "$W/chk-b.log" || fail "unknown node got in"
[ -z "$(status_of chk-a chk-0c)" ] || fail "unknown node is listed"
echo "ok: unknown node rejected"
echo "PHASE 0 CHECK PASSED"
