#!/usr/bin/env bash
# Compile-and-run generated SymEx-EVM Foundry witness harnesses with `forge test`.
#
# Honesty boundary: this script claims verification ONLY when forge actually
# compiles and runs the harness. Exit codes:
#   0  forge compiled and ran the harness; every witness test passed (VERIFIED)
#   2  no verified witness for the input; nothing to compile (INCONCLUSIVE)
#   3  forge not found; harness generated but NOT compile-verified (SKIPPED)
#   *  harness generation or forge execution failed
#
# forge/solc are absent in this repository's development environment, so the
# forge step is exercised by the `foundry-verify` CI job (.github/workflows/ci.yml),
# which installs Foundry. Locally without forge this script exits 3 and never
# fabricates a pass.
set -euo pipefail

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
CLI="${SYMEX_CLI:-$ROOT/target/debug/symbolic-execution-cli}"
INPUT="${1:-$ROOT/tests/fixtures/reentrancy.hex}"
WORKDIR="${2:-$ROOT/target/foundry-verify}"

if [[ ! -f "$INPUT" ]]; then
  echo "ERROR: input bytecode file not found: $INPUT" >&2
  exit 1
fi

# 1. Build the CLI if it is missing.
if [[ ! -x "$CLI" && ! -f "$CLI" ]]; then
  echo "Building symbolic-execution-cli..."
  (cd "$ROOT" && cargo build --offline -p symbolic-execution-cli)
fi

# 2. Generate a harness from a verified witness. The CLI refuses to overwrite an
#    existing file, so clear our own scratch output first. Exit 2 is ambiguous
#    (inconclusive OR error), so disambiguate via the documented stdout message.
mkdir -p "$WORKDIR/test" "$WORKDIR/src"
HARNESS="$WORKDIR/test/SymExWitness.t.sol"
rm -f "$HARNESS"
GEN_LOG="$WORKDIR/testgen.log"
echo "Generating harness from $INPUT ..."
set +e
"$CLI" testgen -i "$INPUT" -o "$HARNESS" >"$GEN_LOG" 2>&1
GEN=$?
set -e
cat "$GEN_LOG"
if [[ "$GEN" -eq 0 ]]; then
  :
elif [[ "$GEN" -eq 2 ]] && grep -q "No verified witness" "$GEN_LOG"; then
  echo "INCONCLUSIVE: no verified witness for $INPUT; no harness to compile." >&2
  exit 2
else
  echo "ERROR: harness generation failed (exit $GEN)." >&2
  exit 1
fi

# 3. Compile/run with forge when available; otherwise report an honest skip.
if ! command -v forge >/dev/null 2>&1; then
  echo "SKIPPED: forge not found. Harness written to $HARNESS but NOT compile-verified." >&2
  echo "Install Foundry (https://book.getfoundry.sh/getting-started/installation) or run the foundry-verify CI job." >&2
  exit 3
fi

# The harness is standalone (inline Vm interface, no forge-std import), so a
# minimal project suffices. Pin solc/EVM to match the ^0.8.20 pragma and the
# PUSH0-bearing runtime bytecode.
cat > "$WORKDIR/foundry.toml" <<'TOML'
[profile.default]
src = "src"
test = "test"
out = "out"
libs = []
solc_version = "0.8.20"
evm_version = "shanghai"
TOML

echo "Running forge test in $WORKDIR ..."
cd "$WORKDIR"
forge test --match-contract SymExWitnessTest -vvv