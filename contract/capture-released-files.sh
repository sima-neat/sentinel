#!/bin/sh
# Capture the files a released Sentinel daemon writes, for
# `files_from_released_versions_are_still_served`. Run inside a Linux
# container from a checkout of the release tag:
#
#   capture-released-files.sh <output-dir> [daemon flags...]
#
# The daemon writes its live cache, two completed runs and a run that is still
# recording when it stops.
set -eu
out="$1"; shift
work="$(mktemp -d)"
cargo build --release --locked --quiet
bin="${CARGO_TARGET_DIR:-target}/release/simaai-sentinel"
"$bin" daemon --cache "$work/cache.json" --runs-dir "$work/runs" \
  --api-socket "$work/api.sock" --interval 1 --history 30 "$@" &
daemon=$!
api() { curl -sf --unix-socket "$work/api.sock" "$@"; }
until api http://localhost/v1/health >/dev/null 2>&1; do sleep 0.2; done
sleep 3
for name in baseline candidate; do
  api -H 'Content-Type: application/json' -d "{\"name\":\"$name\",\"note\":\"captured\",\"tags\":[\"release\"]}" \
    http://localhost/v1/traces >/dev/null
  sleep 3
  api -X POST http://localhost/v1/traces/stop >/dev/null
done
api -H 'Content-Type: application/json' -d '{"name":"recording"}' http://localhost/v1/traces >/dev/null
sleep 3
kill -TERM "$daemon"
wait "$daemon" || true
mkdir -p "$out"
cp "$work/cache.json" "$out/cache.json"
mkdir -p "$out/runs"
for file in "$work"/runs/*; do
  case "$file" in *.lock) ;; *) cp "$file" "$out/runs/" ;; esac
done
ls -la "$out" "$out/runs"
