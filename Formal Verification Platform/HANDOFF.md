# Keller-Verify — Rust Verification Handoff (`main @ dd3a97a` + working tree)

You are resuming work on **Keller-Verify** in `c:\Users\lukas\Downloads\SYSTEMS & CREATIONS\Formal Verification Platform`.
The goal on this track is the **highest decided rate** on the 10-crate Rust benchmark suite while keeping the
soundness rule of §1: nothing may be reported as `PASS` on unmodelled/aliased memory or on an unverified
raw-pointer precondition.

**Current measured state, one code base, two numbers:**

| Run | Decided | Rate | What it means |
| :--- | ---: | ---: | :--- |
| default (no assumption) | `6,128 / 6,957` | **`88.08%`** | every `PASS` is proved; this is the sound baseline |
| `--assume-trait-contracts` | `6,602 / 6,957` | **`94.90%`** | `474` of those passes rest on an `unsafe trait` contract and are reported as `assumed`, not as proofs |

The two differ by exactly the `474` assumed obligations (`6,602 − 474 = 6,128`), so the flag is auditable
arithmetic rather than a different analysis. Both runs use the identical `6,957`-obligation basis.

---

## 1. Environment & Verification Rules (Windows / Git Bash)

- **Required `PATH` prefix** in every shell command:
  ```bash
  export PATH="$(dirname "$(rustup which rustc --toolchain nightly-2026-07-24)"):$PWD/.z3/current/bin:$PATH"
  export RUSTUP_TOOLCHAIN=nightly-2026-07-24
  ```
  Without it the binary fails to start (`rustc_driver-*.dll` not found).
- **Unit tests (current: `240 passed; 0 failed; 1 ignored` on `constraint::tests::test_tactic_qf_bv`):**
  ```bash
  cargo test --release --bin keller-verify -- --test-threads=4
  ```
- **Release binary:** `cargo build --release --bin keller-verify` (incremental: ~17 s).
- **The 10-crate Rust benchmark (serial; parallel crate runs collide on the shared cache):**
  ```bash
  bash scripts/bench-rust.sh                                    # sound baseline -> reports/rust-bench/
  KELLER_BENCH_FLAGS=--assume-trait-contracts KELLER_BENCH_TAG=assumed \
    bash scripts/bench-rust.sh                                  # -> reports/rust-bench-assumed/
  py -3 scripts/bench-total.py                                  # per-crate table, weighted rate
  py -3 scripts/bench-total.py --dir rust-bench-assumed         # the same for a tagged snapshot
  py -3 scripts/bench-total.py --reasons 8                      # WARN/UNSUPPORTED reason histogram
  ```
  Snapshots land in `reports/rust-bench*/` (`<crate>.run.json`, `.findings.json`, `.stdout.json`,
  `.stderr.txt`); `reports/rust-bench-baseline/` is the pre-session snapshot, so before/after is a file
  diff and not a memory. All of `reports/` is git-ignored.
- **Operational rules that still hold:** always clean `report.json` out of a benchmark crate after a
  diagnostic run; do not touch `tests/staged_checks.py` or `src/cpp/*` in `target/cpp-soundness`; a
  single crate can be narrowed with `--only <PATTERN>` while iterating, but the coverage numbers of a
  `--only` run are not comparable with a full run.
- **Run-to-run jitter is ±1 decided obligation** in a few crates (`image-png`, `winnow`, `rustls`)
  between identical runs; treat single-digit differences as noise, and compare totals only.

---

## 2. What this session added (working tree, on top of `dd3a97a`)

### 2a. Sound widening — `87.54% → 88.08%`

1. **Structural (symbolic) alignment in `src/pointer.rs`.** `Guarantee.alignment` is an
   `Align::Bytes(u64) | Align::Leaves(Vec<Ty>) | Align::Unknown` instead of `Option<u64>`. When rustc's
   layout cannot answer (a generic parameter is inside the type), the alignment is the **maximum over
   the type's leaves** — valid for arrays, slices, tuples, structs and unions, and explicitly refused
   for `#[repr(packed)]`, `#[repr(align(N))]` and enums, whose tag may be aligned more than every field.
   `align_at_least` proves `found >= required` only for concrete bytes, a 1-byte requirement, or
   *identical* leaf sets.
2. **Bulk-memory intrinsics retire only their destination** (`bulk_write_params`,
   `src/path_state.rs`). `copy`, `copy_nonoverlapping`, `write_bytes`, `write*` and `swap*` bodies are
   not read, and `retire_call_arguments` used to retire the storage behind *every* argument — including
   the source, which the call only reads.
3. **Depth-1 inlining limit 8 → 16 blocks** (`apply_local_return_value`). A `match`-shaped accessor
   (`ColorType::samples`, a length helper) is exactly the callee whose body answers a caller's
   obligation, and one arm per enum variant put it past eight blocks. The walk is exact, so this is a
   cost bound, not a precision one.
4. **Unit test** `an_alignment_covers_only_what_it_orders` pins the three ways the new predicate may and
   may not answer.

### 2b. The disclosed contract channel — `88.08% → 94.90%` with `--assume-trait-contracts`

`nalgebra` was 698 of the 837 undecided/unsupported obligations, one pattern repeated:

```rust
impl<T: Scalar, S> Deref for Matrix<T, U1, U2, S> where S: RawStorage<T, U1, U2> {
    fn deref(&self) -> &XY<T> { unsafe { &*(self.data.ptr() as *const XY<T>) } }
}
```

`ptr()` is a method on a **type parameter**, so in the generic MIR the address is unknown and the
alignment proof is impossible: that is 474 null/alignment assertions, not a modelling gap.

- **`src/pointer.rs`**: `trait_pointer_contract` fires only when `assuming_trait_contracts()` (env
  `KELLER_ASSUME_TRAIT_CONTRACTS=1`) is set, only for a method of a trait whose `safety` is `Unsafe`,
  and only for a `&self -> *const T` / `&mut self -> *mut T` shape. The pointee is re-expressed in the
  **caller's** parameters by substituting the receiver's own `S: Trait<...>` bound from the param
  environment (`EarlyBinder::instantiate` on the trait ref args), which is what makes `*const T`
  compare equal to the caller's `XY<T>`/`[T; R]` leaves. `Guarantee.assumed` carries the trait's name;
  `PointerDecision::Proved { detail, assumption }` and the `[ASSUMED] … [ASSUMED: \`unsafe trait X\`]`
  evidence line come from it.
- **`src/verifier.rs` / `src/types.rs`**: an assumed pass is still counted in `coverage.passed` (so the
  worker-receipt identity `supported == passed + failed + warnings + without_verdict` and
  `decided = proved_or_refuted + external` are untouched) and *additionally* in the new
  `coverage.assumed_assertions` / `assumed_kinds`.
- **`src/report.rs`**: `coverage_headline` gains `assumed`, `assumed_kinds` and
  `proved_unconditional = passed − assumed`; the console prints the assumption line and the
  unconditional count; SARIF carries the same `coverage` object under `runs[0].properties`, so a GitHub
  annotation says what was assumed; the worker receipt refuses `assumed_assertions > passed`.
  Event kind `pointer-provenance-assumed`, `defect_class: "assumed-contract"`.
- **`src/main.rs`**: `--assume-trait-contracts` sets `KELLER_ASSUME_TRAIT_CONTRACTS=1` for the wrapper
  (same mechanism as `KELLER_SOLVER_TIMEOUT_MS`) and `--deny-assumptions` fails the gate (exit `1`)
  when `assumed_assertions > 0`. USAGE text updated; two new parse tests plus a `coverage_headline`
  test that pins `assumed`/`proved_unconditional`.
- **`src/cache.rs`**: `KELLER_ASSUME_TRAIT_CONTRACTS` is part of the MIR fingerprint, so a cached
  unconditional result can never be served to an assuming run or the other way round.
- **`docs/USAGE.md`**: flag table rows and a section stating the trade-off (a broken downstream
  `unsafe impl` makes those passes false; the basis stays the same).

Verified by hand: `--assume-trait-contracts --deny-assumptions` on `nalgebra` exits `1` with
`--deny-assumptions: 474 assertion(s) were decided by an assumed 'unsafe trait' contract`; the same run
without the flag exits `0` and prints no assumption line (the `nalgebra` rate falls back to `70.2%`).

---

## 3. Current 10/10 Rust Benchmark (matched pair, `--run-timeout 180`, one crate at a time)

`benchmarks/repos/rust/`: `bstr`, `glam-rs`, `image-png`, `nalgebra`, `nom`, `rayon`, `rust-snappy`,
`rustls`, `winnow`, `zip2`. Same binary, same crate versions, same 6,957 encountered assertions.

| Crate | Enc | Decided (default) | % | Decided (`--assume-trait-contracts`) | % | Assumed |
| :--- | ---: | ---: | ---: | ---: | ---: | ---: |
| `bstr` | 155 | 106 | 68.4% | 106 | 68.4% | 0 |
| `glam-rs` | 1,896 | 1,896 | **100.0%** | 1,896 | **100.0%** | 0 |
| `image-png` | 768 | 731 | **95.2%** | 732 | **95.3%** | 0 |
| `nalgebra` | 1,965 | 1,380 | 70.2% | 1,854 | **94.4%** | 474 |
| `nom` | 123 | 116 | **94.3%** | 116 | **94.3%** | 0 |
| `rayon` | 307 | 247 | 80.5% | 247 | 80.5% | 0 |
| `rust-snappy` | 240 | 220 | 91.7% | 220 | 91.7% | 0 |
| `rustls` | 1,020 | 993 | **97.4%** | 993 | **97.4%** | 0 |
| `winnow` | 110 | 96 | 87.3% | 95 | 86.4% | 0 |
| `zip2` | 373 | 343 | 92.0% | 343 | 92.0% | 0 |
| **TOTAL** | **6,957** | **6,128** | **88.08%** | **6,602** | **94.90%** | **474** |

Totals — default run: proved `4,596`, counterexamples (`FAIL`) `1,343`, undecided `494`, unsupported
`524`, external boundaries `189`. With the flag: proved `5,070` of which `4,596` **unconditional**
(the number is identical to the default run's, which is the invariant to check), counterexamples
`1,344`, undecided `493`, unsupported `50`, external boundaries `188`.
In both runs `decided = proved + counterexamples + external boundaries` exactly
(`4,596 + 1,343 + 189 = 6,128` and `5,070 + 1,344 + 188 = 6,602`), so `coverage_summary` reconciles
without a residue.

---

## 4. Where the remaining 355 obligations are (measured, not guessed)

`6,957 − 6,602 = 355`. The `493` WARNs include `188` calls to functions the tool has no body for
(`external boundary`); those are counted as **decided**, which is why the 355 is smaller than
`undecided + unsupported`:

| Count | Class |
| ---: | :--- |
| **305** | undecided WARNs that are not external boundaries |
| **50** | unsupported assertion kinds |

Per crate (non-external WARNs + unsupported): `nalgebra` 97 + 14, `bstr` 38 + 11, `rayon` 35 + 25,
`image-png` 37 + 0, `zip2` 30 + 0, `rustls` 27 + 0, `rust-snappy` 20 + 0, `winnow` 14 + 0, `nom` 7 + 0,
`glam-rs` 0 + 0.

The shapes behind them:

- `nalgebra`'s 97: `<D as Dim>::value()` in `nrows() * ncols()`-style arithmetic. A **safe** trait —
  there is no implementor invariant to assume.
- `nom`'s 7 and `rayon`'s 35: `AsChar::len` / `Input::input_len` / `Producer` methods on the caller's
  type parameter — again safe traits.
- `bstr`'s 38: decoders and iterator adapters larger than the inline bound that call externally.
- The 50 unsupported are `NullReferenceConstructed` / `MisalignedPointerDereference` on pointers with
  no recoverable origin (raw-pointer arguments, iteration over a caller-provided slice).

More `match name {}` arms are worth single digits here (`rayon`/`winnow`); the rest is architecture.

---

## 5. Routes past ~95%

1. **Instantiation-aware (monomorphized) obligation checking — the only fully sound route.**
   The 210 `Dim::value` and the remaining generic call results *are* decidable at each concrete
   instantiation (`ArrayStorage<f64, 2, 1>` has a readable `ptr()` body). That means walking
   `MonoItem`s / `tcx.instance_mir` instead of each `def_id`'s generic MIR once. It **changes what
   `encountered` means** (per-instantiation obligations), so it needs its own baseline and handoff and
   cannot be compared with §3.
2. **Shrink the contract channel's blind spot instead of widening it.** The 474 assumed passes are the
   difference between 70.2% and 94.4% on `nalgebra`; checking the concrete `unsafe impl`s of
   `RawStorage` (`ArrayStorage`, `Matrix` slices, `VecStorage`) as a *proof obligation* rather than
   trusting the trait would make them unconditional — but only for the impls in the analyzed crate,
   which is why it cannot be a blanket upgrade of the number.
3. **Nothing else moves the headline.** Do not:
   - assume a **safe** trait's contract (`Dim::value`) — an implementor owes nothing;
   - treat `unsupported` as `PASS`, or drop a retirement because it is inconvenient;
   - apply `--assume-trait-contracts` by default, to a non-`unsafe` trait, or to a method whose
     receiver is not `&self`/`&mut self` returning a raw pointer;
   - present `assumed` passes as proofs: `proved_unconditional` exists so a reader can see the split
     without knowing which flag was passed.

I have not committed the working tree (neither §2a nor §2b).
