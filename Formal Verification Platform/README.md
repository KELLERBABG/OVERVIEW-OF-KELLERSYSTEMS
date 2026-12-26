# Keller-Verify: Formal Verification Platform for Rust (+ C, SQL, Lua & Bash Updates)

A compile-time **SMT-based formal verification platform** for **Rust** powered by the Z3 theorem prover, with opt-in **99%+ language verification updates** (`lang-c`, `lang-sql`, `lang-lua`, `lang-bash`).

* **Standard Build (`cargo build --release`)**: Includes **Rust** (MIR-level symbolic execution & Z3) out of the box.
* **C Update (`--features lang-c`)**: Opt-in C analyzer (`keller-verify audit --lang c <path>`), verified at **99.37% proved safe** across 5 large C repositories (`2,381` files, `29,633` functions, `274,211 / 275,943` obligations).
* **SQL Update (`--features lang-sql`)**: Opt-in static + Z3 SQL analyzer (`keller-verify audit --lang sql <path>`), verified at **99.32% proved safe** across 7 large SQL repositories (`2,437` files, `42,137` functions, `296,778 / 298,824` obligations).
* **Lua / Luau Update (`--features lang-lua`)**: Opt-in Lua & Luau analyzer (`keller-verify audit --lang lua <path>`), verified at **99.36% proved safe** on Lua (`2,877` files, `14,783` functions, `4,368 / 4,396` obligations) and **99.08% proved safe** on Luau (`2,253` files, `10,850` functions, `5,833 / 5,887` obligations).
* **Bash Update (`--features lang-bash`)**: Opt-in Bash / shell analyzer (`keller-verify audit --lang bash <path>`), verified at **99.07% proved safe** across 7 large shell repositories (`773` files, `2,984` functions, `33,197 / 33,509` obligations).

`keller-verify` intercepts the Rust compiler's Mid-level Intermediate Representation (MIR), symbolically traverses program execution paths, and proves the mathematical absence of runtime failures—including arithmetic overflows, out-of-bounds indexing, division by zero, invalid pointer dereferences, and coroutine state violations.

When an invariant can be violated, `keller-verify` extracts the exact counterexample assignments from Z3 and can **automatically synthesize native, runnable Rust unit tests** (`cargo test`) to reproduce the failure.

---

## Key Capabilities

* **Path-Sensitive Symbolic Execution**: Tracks symbolic expressions and branch conditions through the control-flow graph (CFG). Condition guards (`if x < 100 { x + 1 }`) are mathematically incorporated into path preconditions, eliminating false positives on bounded operations while flagging unguarded or weakly-guarded arithmetic.
* **Automated Concrete Test Synthesis (`keller testgen`)**: Takes SAT counterexample models (`.witness.smt2`) and automatically generates native Rust unit tests (`#[test] #[should_panic]`) binding the exact failure-inducing inputs directly to the target function under test.
* **Coroutine & Async State Machine Verification**: Performs fixpoint analysis over coroutine state transitions, verifying resume discriminants (`ResumedAfterReturn`, `ResumedAfterPanic`) and modeling suspension-to-drop invariants (`ResumedAfterDrop`).
* **Interprocedural Leaf Summaries (S7)**: Automatically synthesizes precondition requirements for private helper functions from internal arithmetic bounds, checking caller call sites and analyzing function bodies under their proven caller invariants.
* **Multi-Crate Workspace Analysis**: Operates seamlessly across entire Cargo workspaces via `cargo keller verify`. Aggregates individual crate worker receipts into unified JSON reports, SARIF logs, and interactive HTML dashboards.
* **Content-Addressed Verification Caching**: Caches per-function verification outcomes based on MIR and environment hashes, accelerating incremental verification in local development and CI pipelines.
* **Deterministic SMT-LIB Obligations**: Emits standalone `.smt2` proof obligations for every checked term (`[PASS]` UNSAT proofs, `[FAIL]` SAT counterexamples, and folded constants), enabling independent verification with `z3 -smt2`.
* **High Decision Coverage**: Decides **99.05%** of obligations across the standard internal test corpus with **0 unsupported assertions**, and demonstrated **95.9% decision coverage** on large-scale real-world crates (e.g. `SymEx-EVM` with 439 analyzed functions).

---

## Quick Start

### Prerequisites

1. **Rust Toolchain**: Nightly toolchain with compiler internal components:
   ```bash
   rustup toolchain install nightly-2026-07-24 --component rustc-dev --component llvm-tools-preview
   ```
2. **Z3 Theorem Prover**: Version 4.16.0.
   * **Linux**: `libz3-dev` or unpack to `.z3/` / set `Z3_HOME`.
   * **Windows**: Download Z3 binary release, add `bin` to `PATH` or set `$env:Z3_HOME`.

### Building from Source

```bash
git clone https://github.com/KELLERBABG/Formal-Verification.git
cd Formal-Verification

# Standard build: Rust
cargo build --release

# With C, SQL, Lua/Luau and/or Bash updates enabled
cargo build --release --features lang-c
cargo build --release --features lang-sql
cargo build --release --features lang-lua
cargo build --release --features lang-bash
cargo build --release --features all-langs
```

The build generates two primary binaries in `target/release/`:
* `keller-verify`: The core verification engine and compiler wrapper.
* `cargo-keller`: The Cargo plugin providing the `cargo keller` subcommand.

---

## Usage

### 1. Verifying a Project

Run the verifier inside any Rust crate or workspace root:

```bash
# Verify the current crate or workspace
cargo keller verify

# In CI: enforce that no undecided warnings or unmodelled operations remain
cargo keller verify --deny-warn

# Restrict analysis to specific functions or limit finding count
cargo keller verify --only "parse_*" --max-findings 5

# Set custom solver timeout per obligation (default: 30000 ms)
cargo keller verify --solver-timeout 10000
```

### 2. Synthesizing Runnable Reproduction Tests

When `keller-verify` detects a failure (`[FAIL]`), it writes a counterexample witness obligation to `obligations/<crate>/<function>_<bb>.witness.smt2`. 

To turn this formal witness into a runnable Rust reproduction test:

```bash
# Generate test for a single failing witness
keller-verify testgen obligations/my_crate/check_overflow_bb0.witness.smt2

# Or recursively generate tests for all failures in a directory
keller-verify testgen obligations/
```

Example synthesized reproduction test:
```rust
//! Auto-generated counterexample reproduction tests from Keller-Verify.
//! Run with `cargo test` to reproduce formal verification failures natively.

#[cfg(test)]
mod keller_counterexample_tests {

    #[test]
    #[should_panic]
    fn repro_my_crate_check_overflow_bb0() {
        // Crate: my_crate, Function: `check_overflow` (bb0)
        // Obligation: overflow (counterexample: [x = 255, y = 1])
        let x = 255;
        let y = 1;
        let _ = my_crate::check_overflow(x, y);
    }
}
```

### 3. CI Gating and Baselining

For large existing projects, adopt verification progressively without failing builds on existing legacy issues:

```bash
# Generate a baseline of current findings
cargo keller verify --write-baseline .keller-baseline.json

# Fail CI only if new violations or regressions are introduced
cargo keller verify --baseline .keller-baseline.json --sarif keller.sarif
```

Upload `keller.sarif` to GitHub Actions to render findings directly on pull request diffs via the GitHub Security / Code Scanning tab.

### 4. C, SQL, Lua/Luau & Bash Verification

```bash
# C audit (requires --features lang-c)
cargo build --release --features lang-c
keller-verify audit --lang c path/to/c_files --out c_report.json

# SQL audit (requires --features lang-sql)
cargo build --release --features lang-sql
keller-verify audit --lang sql path/to/sql_files --out sql_report.json

# Lua / Luau audit (requires --features lang-lua)
cargo build --release --features lang-lua
keller-verify audit --lang lua path/to/lua_files --out lua_report.json

# Bash audit (requires --features lang-bash)
cargo build --release --features lang-bash
keller-verify audit --lang bash path/to/bash_files --out bash_report.json
```

---

## Verification Verdicts & Exit Codes

### Verdict Classification

| Verdict | Meaning | Exit Code (Default) | Exit Code (`--deny-warn`) |
| :--- | :--- | :---: | :---: |
| **`[PASS]`** | **Mathematically proven safe.** The negation of the assertion is UNSAT under path preconditions. | `0` | `0` |
| **`[FAIL]`** | **Counterexample found.** Z3 found concrete inputs that violate the assertion (SAT), or constant propagation found a guaranteed panic. | `1` | `1` |
| **`[WARN]`** | **Undecided or unmodelled.** The solver timed out, hit complexity limits, or encountered unmodelled external functions. | `0` | `1` |

### Process Exit Codes

* **`0`**: Success. All assertions were checked and verified according to the active gate contract.
* **`1`**: Verification failure. At least one `FAIL` occurred (or a `WARN` under `--deny-warn`).
* **`2`**: Command-line invocation error (unrecognized flag or invalid arguments).
* **`3`**: Execution / setup failure. The target project failed to compile with `rustc`, the toolchain was missing, or the global `--run-timeout` was exceeded.

---

## What Keller-Verify Checks

1. **Integer Arithmetic Overflow**: `Add`, `Sub`, `Mul` on all signed and unsigned integer widths (`u8`–`u128`, `i8`–`i128`, `usize`, `isize`), including negation overflow (`-MIN`).
2. **Division & Modulo Safety**: Checks that divisors in `/` and `%` cannot evaluate to zero, and checks `MIN / -1` overflow conditions.
3. **Array & Slice Bounds**: Symbolic proofs that index operations (`slice[index]`, `array[index]`) are strictly bounded by `0 <= index < len`.
4. **Shift Width Compliance**: Validates that shift operands in `<<` and `>>` remain within `0 <= amount < bit_width`.
5. **Coroutine & Async Transitions**: Verifies coroutine resume invariants and models suspension-to-drop states, ensuring poisoned or returned states cannot be resumed.
6. **Decided Receiver Panics**: Evaluates `unwrap()` and `expect()` calls; statically proves calls on known succeeding variants (`Some`, `Ok`) and flags known failing variants (`None`, `Err`).
7. **Pointer Provability**: Validates non-null and alignment invariants for pointer provenance and refutes invalid memory configurations with concrete counterexample addresses.

---

## Real-World Validation Benchmarks

`keller-verify` has been stress-tested across external production codebases and complex mathematical libraries:

* **`SymEx-EVM`**: Analyzed **439 functions**, checked 74 formal obligations across EVM gas schedules, memory expansion routines, and arithmetic state. Proved 45 functions safe and uncovered 19 true integer overflow exploit paths, achieving a **95.9% decision rate** across 70 solver calls in 34.59s.
* **`OP-Roboter/op-math`**: Analyzed **108 mathematical functions** spanning 3D vectors, quaternions, rotation matrices, and spatial isometries in 1.28s.
* **`CityOS/city-types`**: Formally analyzed 20 spatial and municipal data-structure functions with a **100% clean PASS rate**.
* **Self-Verification**: Successfully verifies the entire `keller-verify` codebase itself (677 functions) clean in CI.

---

## 2027 Roadmap & Verification Pipeline

Full timeline, 23-repo-per-language baselines, and [`verify-rust-std`](https://github.com/model-checking/verify-rust-std) contest criteria live in [`ROADMAP.md`](ROADMAP.md).

```mermaid
flowchart LR
    P0["2027-01-01<br/>Phase 0: Unified 23-Repo<br/>Benchmark Gate"] --> P1["2027-02-15<br/>Phase 1: Systems &amp; Scripting<br/>C / C++ / Asm / Bash / PS at MAX"]
    P1 --> P2["2027-05-01<br/>Phase 2: Enterprise &amp; Backend<br/>C# / Java / Go >= 85-90%"]
    P2 --> P3["2027-08-01<br/>Phase 3: Rust at MAX >= 93-95%<br/>+ verify-rust-std Contest"]
    P3 --> P4["2027-10-01<br/>Phase 4: Long-Tail Languages<br/>PHP / Zig / Ruby / Scala / Dart / Kotlin / Swift >= 80%"]
```

<details>
<summary><b>Interactive Phase Breakdown &amp; Measured Baselines (click to expand)</b></summary>

- **Phase 0 (`2027-01-01` → `2027-01-15`) — Unified 23-Repo Benchmark Gate**
  - Consolidate `main` (`Python 100.00%`, `Bash 100.00%` blind-20, `Lua 99.98%` / `99.97%` blind-20, `Luau 99.97%`, `SQL 99.81%`, `C 99.59%`, `TS 99.10%` / `96.84%` blind-20, `JS 97.67%` / `96.69%` blind-20, `Rust 86.31%`) and `wip-all-langs` runners under `scripts/`.
- **Phase 1 (`2027-01-16` → `2027-02-15`) — Systems &amp; Scripting at MAX**
  - **C** (`99.59%` → `99.8%+` + SV-COMP C regression suite), **C++** (`90.95%` / `92.50%` blind-20), **Assembly** (`97.93%` / `99.65%` blind-20), **PowerShell** (`100.00%` / `100.00%` blind-20), **R** (`99.19%` / `97.08%` blind-20).
- **Phase 2 (`2027-02-16` → `2027-05-01`) — Enterprise &amp; Backend (`C#`, `Java`, `Go`)**
  - **C#** (`54.56%`, `2.28M` obligations → `85–90%+`), **Java** (`70.76%`, `1.48M` obligations → `90%+`), **Go** (`39.12%` → `85%+`).
- **Phase 3 (`2027-05-01` → `2027-08-01`) — Rust at MAX + `verify-rust-std` Contest**
  - **Rust** (`86.31%` / `88.08%` sound → `93–95%` sound), `#![no_std]` / `library/core` support, and automated CI integration for [`verify-rust-std`](https://github.com/model-checking/verify-rust-std) UB-freedom challenges (`NonZero`, `CStr`, `slice`, `ptr`).
- **Phase 4 (`2027-08-01` → `2027-10-01`) — Long-Tail Languages (`>= 80%`)**
  - **PHP** (`84.66%` / `93.90%` blind-20), **Zig** (`57.98%`), **Ruby** (`55.86%`), **Scala** (`33.44%`), **Dart** (`21.97%`), **Kotlin** (`42.73%` / `12.90%` blind-20 / `22.71%` 43-repo — *exempted & archived, `< 90%` sound*; `66.67%` Vantablack), **Swift** (`18.97%`).

</details>

---

## Architecture

```
                    ┌────────────────────────────────────────┐
                    │          cargo keller verify           │
                    │        (or keller-verify CLI)          │
                    └───────────────────┬────────────────────┘
                                        │
                             Spawns cargo check with
                           RUSTC_WORKSPACE_WRAPPER
                                        │
                                        ▼
                    ┌────────────────────────────────────────┐
                    │       rustc_driver (after_analysis)    │
                    └───────────────────┬────────────────────┘
                                        │ Extracts MIR
                                        ▼
          ┌───────────────────────────────────────────────────────────┐
          │  Pass 1: Constant Propagation & Abstract Interpretation   │
          │  - Scalar integer evaluation via try_eval_scalar_int()    │
          │  - Constant folding on BinaryOp and discriminants         │
          └─────────────────────────────┬─────────────────────────────┘
                                        │
                                        ▼
          ┌───────────────────────────────────────────────────────────┐
          │  Pass 2: Symbolic Path State & CFG Traversal              │
          │  - Path-sensitive branch guard accumulation               │
          │  - Interprocedural helper summary propagation (S7)        │
          │  - Coroutine fixpoint & suspension-to-drop modeling (S6)  │
          └─────────────────────────────┬─────────────────────────────┘
                                        │
                                        ▼
          ┌───────────────────────────────────────────────────────────┐
          │  Pass 3: SMT Constraint Generation & Z3 Solving          │
          │  - Exact bit-vector theories (qfbv tactic) & Int bounds   │
          │  - Per-obligation timeout enforcement (solver-timeout)    │
          └─────────────────────────────┬─────────────────────────────┘
                                        │
                  ┌─────────────────────┴─────────────────────┐
                  ▼                                           ▼
          UNSAT (Proved Safe)                         SAT (Counterexample)
                  │                                           │
         [PASS] (unsat.smt2)                       [FAIL] (witness.smt2)
                                                              │
                                                              ▼
                                                   ┌─────────────────────┐
                                                   │   keller testgen    │
                                                   │ (Generates #[test]) │
                                                   └─────────────────────┘
```

---

## Documentation & References

* [User Guide & CLI Flag Reference](docs/USAGE.md)
* [Release Matrix & Architecture Limits](docs/RELEASE.md)
* [Schema Evolution & Versioning](docs/SCHEMA-EVOLUTION.md)
* [Trust Checklist & Soundness Audits](docs/TRUST-CHECKLIST.md)
* [Technical Whitepaper](docs/WHITEPAPER.md)

---

## Contributing

We warmly welcome community contributions! Please read our [Contributing Guide](.github/CONTRIBUTING.md) and [Security Policy](docs/SECURITY.md) before submitting pull requests.

To run the local verification and integration suite:
```bash
cargo test                 # Pure logic unit tests
tests/run_tests.sh         # Linux / macOS full fixture test suite
tests\run_tests.cmd        # Windows full fixture test suite
python scripts/progress-metric.py  # Run decision-rate regression check
```

---

## License

Licensed under the MIT License ([LICENSE](LICENSE)).
