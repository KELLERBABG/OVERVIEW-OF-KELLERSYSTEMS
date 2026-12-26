#!/usr/bin/env bash
# Re-run the Rust benchmark corpus serially and snapshot each crate's report.json.
# Parallel crate runs collide on the shared target/cache, so this is one at a time.
set -u
root="$PWD"
# KELLER_BENCH_TAG suffixes the snapshot directory so a variant run (e.g. with
# --assume-trait-contracts) never overwrites the unconditional baseline.
out="$root/reports/rust-bench${KELLER_BENCH_TAG:+-"$KELLER_BENCH_TAG"}"
mkdir -p "$out"
export PATH="$(dirname "$(rustup which rustc --toolchain nightly-2026-07-24)"):$root/.z3/current/bin:$PATH"
export RUSTUP_TOOLCHAIN=nightly-2026-07-24
bin="$root/target/release/keller-verify.exe"
crates="${*:-bstr glam-rs image-png nalgebra nom rayon rust-snappy rustls winnow zip2}"
for c in $crates; do
  d="$root/benchmarks/repos/rust/$c"
  [ -d "$d" ] || { echo "$c MISSING-DIR" >> "$out/summary.txt"; continue; }
  start=$(date +%s)
  # shellcheck disable=SC2086  # KELLER_BENCH_FLAGS is a flag list on purpose
  ( cd "$d" && "$bin" verify --run-timeout 180 ${KELLER_BENCH_FLAGS:-} --json > "$out/$c.stdout.json" 2> "$out/$c.stderr.txt" )
  code=$?
  end=$(date +%s)
  [ -f "$d/report.json" ] && cp "$d/report.json" "$out/$c.findings.json"
  [ -f "$d/report.run.json" ] && cp "$d/report.run.json" "$out/$c.run.json"
  echo "$c exit=$code $((end-start))s" >> "$out/summary.txt"
  rm -f "$d/report.json"
done
echo ALL-DONE >> "$out/summary.txt"
