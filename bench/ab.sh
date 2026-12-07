#!/usr/bin/env bash
# 交替(ABAB)跑 Rust / Python, 抵消服务端漂移。
# 用法: ./ab.sh <mode> [arg] <rounds> <gap_ms> <out.jsonl>
set -u
cd "$(dirname "$0")"
MODE=$1
ARG=${2:-}
ROUNDS=${3:-5}
GAP=${4:-1200}
OUT=${5:-ab_out.jsonl}
RUST=../target/release/examples/bench
PY=.venv/bin/python

: > "$OUT"
for i in $(seq 1 "$ROUNDS"); do
  if [ -n "$ARG" ]; then
    R=$("$RUST" config.yaml "$MODE" "$ARG" 1 0 2>/dev/null | head -1)
  else
    R=$("$RUST" config.yaml "$MODE" 1 0 2>/dev/null | head -1)
  fi
  echo "{\"impl\":\"rust\",\"round\":$i,\"r\":$R}" >> "$OUT"
  echo "rust r$i $R" >&2
  sleep "$(awk "BEGIN{print $GAP/1000}")"

  if [ -n "$ARG" ]; then
    P=$("$PY" bench.py "$MODE" "$ARG" 1 0 2>/dev/null | head -1)
  else
    P=$("$PY" bench.py "$MODE" 1 0 2>/dev/null | head -1)
  fi
  echo "{\"impl\":\"python\",\"round\":$i,\"r\":$P}" >> "$OUT"
  echo "py   r$i $P" >&2
  sleep "$(awk "BEGIN{print $GAP/1000}")"
done
echo "写入 $OUT" >&2
