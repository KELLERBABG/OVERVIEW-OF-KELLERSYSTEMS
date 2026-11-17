#!/usr/bin/env bash
# Sequential audit of every language corpus; one log line per language.
set -u
ROOT="C:/Users/lukas/Downloads/SYSTEMS & CREATIONS/Formal Verification Platform"
BIN="$ROOT/tmp_audit/wt/target/release/keller-verify.exe"
OUT="$ROOT/tmp_audit/final"
LOG="$ROOT/tmp_audit/all_langs.log"
mkdir -p "$OUT"
: > "$LOG"

for d in asm bash c cpp csharp dart go java kotlin lua luau php powershell python r ruby scala sql swift typescript zig; do
  lang="$d"
  if [ "$d" = "typescript" ]; then lang="ts"; fi
  start=$(date +%s)
  "$BIN" audit --lang "$lang" "$ROOT/benchmarks/repos/$d" --out "$OUT/$lang.json" > "$OUT/$lang.log" 2>&1
  rc=$?
  dur=$(( $(date +%s) - start ))
  line=$(grep -o "[0-9]*/[0-9]* obligations proved safe, [0-9]* findings" "$OUT/$lang.log" | tail -1)
  echo "$lang rc=$rc ${dur}s $line" >> "$LOG"
done
echo "ALL_DONE" >> "$LOG"
