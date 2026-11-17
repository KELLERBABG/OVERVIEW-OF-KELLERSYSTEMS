# Multi-language frontends (experimental)

> **Status:** The eight language engines — TypeScript/JavaScript, SQL, C, C++, Assembly, Go, Java, and C# — are **ON by default** via `default = ["all-langs"]` in `Cargo.toml` (individual features: `lang-c`, `lang-cpp`, `lang-asm`, `lang-go`, `lang-java`, `lang-csharp`, `lang-ts`, `lang-sql`) and are dispatched by both `keller-verify audit --lang <id>` and `keller verify --lang <id>`. All eight frontends (`c`, `cpp`, `asm`, `go`, `java`, `csharp`, `ts`, `sql`) lower functions or statements into Keller-VIR (`VirFunction` + `crate::vir::opt::optimize_function`) and discharge bounded integer, bounds, and division safety obligations via `discharge_vir_obligation` + Z3 (`QF_LIA`), attaching `[Z3 witness: ...]` counterexamples on reachable defects (`sat`), while leaving unconstrained obligations as static/interval `possible-defect` findings. The solver runtime (`.z3/current`) is bundled directly in the repository so default builds, `keller replay`, `keller reproduce`, and `python tests/trust_checks.py` work out of the box without manually setting `Z3_HOME` or `KELLER_Z3`.

## Build

All eight language frontends are compiled into the default `keller-verify` build (`all-langs` in `default`):

```bash
# Default build (includes all eight language engines and uses bundled .z3/current)
cargo build --bin keller-verify

# Minimal build without default features, or a single engine
cargo build --no-default-features --features lang-c
```

Because `.z3/current` (including `bin/z3.exe`, `bin/libz3.dll`, `bin/libz3.lib`, and `include/z3.h`) is bundled directly in the repository and queried as a fallback by `host_env::discover`, `keller replay`, and `keller reproduce`, default builds, audit runs, replay/reproduce commands, and `python tests/trust_checks.py` work out of the box without manually configuring `Z3_HOME` or `KELLER_Z3`.

After building, `keller-verify` supports both the `audit` subcommand and `verify --lang <id>` for each enabled language.

## Usage

```text
keller-verify audit --lang <c|cpp|asm|go|java|csharp|ts|sql> <path> [--out report.json]
keller verify --lang <c|cpp|asm|go|java|csharp|ts|sql>
```

| Argument / flag | Meaning |
|---|---|
| `--lang` | One of the eight language IDs: `c`, `cpp`, `asm`, `go`, `java`, `csharp`, `ts`, `sql`. |
| `<path>` | A source file or directory to scan. Directories are walked recursively; VCS and build directories (`.git`, `node_modules`, `target`, `build`, `dist`, `bin`, `obj`, `.venv`, `vendor`) are skipped. |
| `--out` | Optional path for the JSON report. Must not lie inside the scanned tree. |

### Exit codes

| Code | Meaning |
|---|---|
| `0` | Audit completed. Findings in the report are **data**, not verdicts of unsoundness. |
| `2` | The audit could not run (unknown language, missing feature, unreadable path, or output path inside the scanned tree). |

### Report format

The report is a `LangAudit` JSON object with these fields:

| Field | Type | Description |
|---|---|---|
| `language` | string | The language ID that was audited. |
| `root` | string | Path that was scanned. |
| `files_scanned` | number | Count of source files the frontend attempted to parse. |
| `files_unparsed` | number | Files the frontend could not parse. Reported, never silently dropped. |
| `functions_lowered` | number | Functions the scanner recognized and analyzed. |
| `obligations_total` | number | Total safety obligations and checks emitted. |
| `obligations_proved_safe` | number | Checks/obligations proved safe (all eight frontends lower functions/statements to Keller-VIR and may discharge bounded integer/bounds/division obligations as `unsat` via `discharge_vir_obligation` + Z3 (`QF_LIA`), alongside static/interval checks). |
| `findings` | array of `Finding` | One entry per defect or unproven obligation (see below). |
| `notes` | array of string | Honest limits of this run: unsupported constructs, partial parses, etc. |

Each `Finding` object contains:

| Field | Type | Description |
|---|---|---|
| `file` | string | Path of the file where the finding was located. |
| `line` | number | 1-based line number. |
| `class` | string | Stable defect class, e.g. `c-buffer-overflow`, `go-nil-deref`. |
| `verdict` | string | `proved-defect`, `possible-defect`, or `info`. Across all eight frontends, reachable bounded violations discharged as `sat` via `discharge_vir_obligation` + Z3 attach `[Z3 witness: ...]` counterexamples and are marked `proved-defect`; unconstrained or pattern-only findings remain `possible-defect` or `info`. |
| `message` | string | Human-readable description. |

> **Note:** All eight multi-language frontends lower functions or statements into Keller-VIR (`VirFunction` + `crate::vir::opt::optimize_function`) and invoke Z3 (`QF_LIA`) via `discharge_vir_obligation` when index, size, stack-offset, or divisor expressions carry non-trivial path or interval constraints (never spawning Z3 on unconstrained variables).

## Language support matrix

| ID | Fixture directory | VIR lowering (`optimize_function`) | Bounded VIR + Z3 (`QF_LIA`) checks | All defect classes attempted |
|---|---|---|---|---|
| `c` | `tests/c_cases/` | `CrmmLowering::to_vir_function` | `buffer-overflow`, `div-by-zero` | `buffer-overflow`, `div-by-zero`, `null-deref`, `signed-overflow`, `use-after-free`, `double-free` |
| `cpp` | `tests/cpp_cases/` | `lower_function_to_vir` / `to_vir_function` | `vector-oob`, `div-by-zero` | `vector-oob`, `null-deref`, `div-by-zero`, `use-after-delete`, `iterator-invalidation`, `pure-virtual-call`, `double-delete` |
| `asm` | `tests/asm_cases/` | `Verifier::to_vir_function` | `div-by-zero`, indexed `stack-smash` | `stack-smash`, `stack-imbalance`, `div-by-zero`, `callee-saved-clobber`, `unaligned-simd` |
| `go` | `tests/go_cases/` | `lower_to_vir_function` | `slice-oob`, `div-by-zero` | `div-by-zero`, `data-race`, `channel-deadlock`, `slice-oob`, `nil-deref` |
| `java` | `tests/java_cases/` | `lower_unit_to_vir` / `lower_method_to_vir` / `lower_constructor_to_vir` | `array-oob`, `negative-array-size`, `div-by-zero` | `npe`, `div-by-zero`, `array-oob`, `negative-array-size`, `class-cast` |
| `csharp` | `tests/csharp_cases/` | `lower_unit_to_vir` / `lower_method_to_vir` / `lower_constructor_to_vir` / `lower_property_accessor_to_vir` | `index-out-of-range`, `span-oob`, `div-by-zero` | `null-reference`, `div-by-zero`, `index-out-of-range`, `span-oob`, `invalid-cast` |
| `ts` | `tests/typescript_cases/` | `lower_source_file_to_vir` / `lower_callable_to_vir` / `lower_function_to_vir` / `lower_arrow_to_vir` | `array-oob`, `div-by-zero` | `null-undefined-deref`, `prototype-pollution`, `div-by-zero`, `array-oob`, `nan-propagation`, `type-error-call` |
| `sql` | `tests/sql_cases/` | `statement_to_vir_function` | `division-by-zero` | `unguarded-update-delete`, `null-comparison`, `division-by-zero`, `not-null-violation`, `recursive-cte-unbounded` |

Bounded integer, bounds, and division safety obligations with non-trivial path or interval bounds are discharged via Keller-VIR + `discharge_vir_obligation` + Z3 (`QF_LIA`), yielding either an `unsat` proof (`obligations_proved_safe`) or a `proved-defect` finding with a `[Z3 witness: ...]` counterexample. Unconstrained checks and remaining defect classes rely on static/interval/heuristic analysis: a finding with verdict `possible-defect` means the scanner recognized a suspicious pattern without a concrete SMT witness.

## Running the smoke test

A local end-to-end audit smoke exercises all eight engines against their fixture directories and verifies that each produces a well-formed `LangAudit` report:

**Windows (PowerShell):**

```powershell
powershell -ExecutionPolicy Bypass -File tests/lang_audit_smoke.ps1
```

The smoke script and trust regression checks rely on the bundled `.z3/current` installation in the repository and build with default features (`all-langs` enabled), so no manual `Z3_HOME` or `KELLER_Z3` environment setup is required:

```bash
cargo build --bin keller-verify
cargo test --bin keller-verify
python tests/trust_checks.py
```

**CI:** The workflow `.github/workflows/languages.yml` runs the same eight audits on Linux in every pull request and push to the default branch. It builds with `--features all-langs`, invokes `keller-verify audit` for each language against its fixture directory, and fails if any engine exits with a non-zero code or produces a malformed report.

## Limitations and roadmap

- **Enabled by default (`all-langs`).** All eight language frontends are included in `default` features in `Cargo.toml` and compile cleanly with `cargo build --bin keller-verify`.
- **Dispatched by `keller verify --lang <id>` and `keller-verify audit`.** Passing `--lang <c|cpp|asm|go|java|csharp|ts|sql>` (or recognized aliases such as `c++`, `cs`, `js`, `typescript`, `javascript`) to `keller verify` routes to `crate::langaudit::run_audit` in the working directory; `keller-verify audit --lang <id> <path>` also supports custom target paths and `--out`.
- **VIR + Z3 coverage status.** All eight frontends (`c`, `cpp`, `asm`, `go`, `java`, `csharp`, `ts`, `sql`) lower functions or statements to `VirFunction` (`optimize_function`) and discharge bounded integer, bounds, and division safety obligations via `discharge_vir_obligation` + Z3 (`QF_LIA`), attaching `[Z3 witness: ...]` counterexamples on reachable defects (`sat`). Unconstrained expressions and non-arithmetic/concurrency/lifetime checks remain static/interval/pattern analyses.
- **Bundled solver runtime (`.z3/current`).** `.z3/current` is committed/tracked in the repository (`bin/z3.exe`, `bin/libz3.dll`, `bin/libz3.lib`, `include/z3.h`), enabling `cargo build --bin keller-verify`, `keller replay`, `keller reproduce`, and `python tests/trust_checks.py` to work out of the box without manually configuring `Z3_HOME` or `KELLER_Z3`.
- **Native test generation.** Language frontends outside Rust/Python do not yet emit standalone compiled test suites.
- **Benchmark corpora and reports are not committed.** Large-scale benchmark inputs and their output reports are excluded from version control; see the development notes in the repository for how to regenerate them locally.
- **Authoritative support matrix.** The definitive statement of which languages, constructs, and defect classes are supported (and which are not) is maintained in `docs/RELEASE.md`. This document describes the current experimental state; `RELEASE.md` governs release commitments.

## Related documents

- [Release baseline](RELEASE.md)
- [Modular architecture plan](MODULAR-ARCHITECTURE.md)
- [Usage guide](USAGE.md)
