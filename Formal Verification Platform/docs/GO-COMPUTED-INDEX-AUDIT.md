# Go slice-safety audit — computed-index pass

Enumeration and reconciliation for the computed-index (`%` dividend, clamp, and
length-division) work on the Go benchmark corpus.

* Corpus: `benchmarks/repos/go` — 494 files, 0 unparsed, 1304 functions,
  **1758 obligations** (unchanged from the pre-pass baseline).
* Baseline report (776 proved): `go_check.json`.
* This pass's report: `go_j1.json`.
* Every number below is derived from those two JSON files by set/count diff, not from
  memory. Obligations that have no finding are proved-safe by definition of the audit
  (`proved = total - findings`).

## 1. Totals and reconciliation

| measure | baseline (776) | now | delta |
|---|---|---|---|
| obligations | 1758 | 1758 | 0 |
| proved safe | 776 | **794** | **+18** |
| proved-defect findings (Z3 witness) | 9 | **21** | **+12** |
| possible-defect findings (unresolved) | 973 | **943** | **−30** |
| all findings | 982 | **964** | **−18** |

Identity check, from the report itself:

```
1758 = 794 proved + 964 findings = 794 + 21 + 943        OK
proved   :  776 + 21 - 3 =  794                          OK   (21 possible->proved, 3 safe->defect)
defects  :    9 +  9 + 3 =   21                          OK   (9 possible->defect, 3 safe->defect)
possible :  973 - 21 -  9 =  943                          OK
```

The "safe→defect" term is why proved rises by 18 while 21 obligations were proved: three
obligations that the baseline counted as *safely discharged* are now correctly reported as
definite defects. That correction is part of this pass (it comes from giving `len(x)` the
sound range `[0, +inf)` instead of "unknown", which lets the solver instantiate the
underflow query it previously skipped).

## 2. Prove-side deltas — all 21 obligations

`+n` is the number of obligations proved at that site. Split is by the rule that actually
discharged the obligation.

### 2a. Computed-index class — `%` residuals and `%` dividends (6 obligations)

| # | site | exact index expression | +n | proving rule |
|---|---|---|---|---|
| 1 | `conversion/inttoroman.go:41` | `r0[n % 10]` | 1 | residue of a positive constant is the bound (`10`) vs the captured table extent `len(r0)=10` |
| 2 | `conversion/inttoroman.go:41` | `r1[n % 100 / 10]` | 1 | modulo-then-div bound `(100-1)/10 = 9 < len(r1)=10` |
| 3 | `conversion/inttoroman.go:41` | `r2[n % 1e3 / 1e2]` | 1 | integral float constants (`1e3` = 1000) feed the same modulo-then-div bound |
| 4 | `conversion/inttoroman.go:41` | `r3[n % 1e4 / 1e3]` | 1 | dividend-range-aware modulo-then-div: `n`'s range `[1,3999]` from the negated disjunction guard gives `3999/1000 = 3 < len(r3)=4` |
| 5 | `other/password/generator.go:42` | `chars[c % charLen]` | 1 | `[]byte(string)` extent + lossless narrowing `byte(len(chars))` + `%`-by-variable bound `charLen == len(chars)` |
| 6 | `other/password/generator.go:42` | `% charLen` divisor | 1 | pinned interval `charLen = len(chars) = 85 != 0` (modulo-by-zero obligation) |

### 2b. Computed-index class — division of a slice length (2 obligations)

| # | site | exact index expression | +n | proving rule |
|---|---|---|---|---|
| 7 | `math/median.go:25` | `values[l / 2]` | 1 | `len(values) == l` recorded at `l := len(values)`; `l >= 1` from the preceding `case l == 0: return`, so `l/2 <= l-1 < len(values)` |
| 8 | `math/median.go:28` | `values[l / 2]` | 1 | same fact via switch-case negation refinement (reaching `default` implies `l != 0` and `l % 2 != 0`) |

### 2c. Non-computed-index class — constant-table extents and loop bounds (13 obligations)

| # | site | exact index expression | +n | proving rule |
|---|---|---|---|---|
| 9 | `checksum/md5.go:96` | `K[i]` | 1 | package-level table extent (`K` = 64 elements) |
| 10 | `checksum/md5.go:100` | `s[i]` | 1 | extent of the constructed `[]byte` buffer |
| 11 | `checksum/sha256.go:79` | `K[i]` | 1 | package-level table extent |
| 12 | `conversion/rgbhex_test.go:20` | `RGB[i]` | 1 | package-level table extent |
| 13 | `conversion/rgbhex_test.go:38` | `HEX[i]` | 1 | package-level table extent |
| 14 | `math/prime_test.go:16` | `primeList[arrayIndex]` | 1 | package-level table extent |
| 15 | `projects/problem11.go:47` | `grid[i]` | 1 | package-level `grid` extent + loop bound over the same table |
| 16 | `projects/problem11.go:55` | `grid[i]` (4 occurrences) | 4 | package-level `grid` extent + loop bound |
| 17 | `projects/problem11.go:63` | `grid[i]` | 1 | package-level `grid` extent + loop bound |
| 18 | `projects/problem11.go:71` | `grid[i]` | 1 | package-level `grid` extent + loop bound |

Sum: **6 + 2 + 13 = 21** prove-side deltas, matching `776 + 21 - 3 = 794`.

## 3. Defect-side deltas — 12 new proved defects

### 3a. possible → proved-defect (9 obligations, all `problem11.go`)

`problem11.go` is a fixed 20×20 `grid`; the loop bound is `i < len(grid) = 20`, so
`grid[i+1]`, `grid[i+2]`, `grid[i+3]` genuinely run off the end. The baseline could only
say "possible", because `grid`'s length was unknown; with the extent known the solver
returns a model.

| site | expression now proved out of bounds | witnesses |
|---|---|---|
| `projects/problem11.go:47` | `grid[i + 1]`, `grid[i + 2]`, `grid[i + 3]` | `[Z3 witness: i=19]`, `[Z3 witness: i=18]`, `[Z3 witness: i=18]` |
| `projects/problem11.go:63` | `grid[i + 1]`, `grid[i + 2]`, `grid[i + 3]` | `[Z3 witness: i=19]`, `[Z3 witness: i=18]`, `[Z3 witness: i=18]` |
| `projects/problem11.go:71` | `grid[i + 1]`, `grid[i + 2]`, `grid[i + 3]` | `[Z3 witness: i=19]`, `[Z3 witness: i=18]`, `[Z3 witness: i=18]` |

Message text: `slice index out of bounds: index exceeds bound 20`.

### 3b. previously-counted-safe → proved-defect (3 obligations)

| site | expression | witness |
|---|---|---|
| `other/next_permutation.go:31` | `nums[succ]` (2 occurrence paths) | `slice index underflow on nums[succ]: negative index reachable [Z3 witness: succ=-1]` |
| `structure/stack/stackarray.go:52` | `s.elements[index]` | `slice index underflow on s.elements[index]: negative index reachable [Z3 witness: index=-1]` |

Both are real: `succ` is found by a suffix scan that leaves it at `-1` when no greater
permutation exists, and the stack `index` reaches `-1` on an empty pop. The baseline had no
finding at `stackarray.go:52` at all (counted discharged); it now does.

## 4. Definitive corpus computed-index enumeration

Method: every `.go` file in the corpus is scanned with bracket matching over
string/comment-stripped text; every bracket whose contents contain `%` or a call to
`min`/`max`/`Min`/`Max`/`clamp`/`Clamp` and whose left neighbour is an identifier, `]` or
`)` is a candidate index site. Result: **13 sites** (12 `%`, 1 clamp).

| # | site | index expression | class | status |
|---|---|---|---|---|
| 1 | `cipher/polybius/polybius.go:69` | `chars[i:int(math.Min(float64(i+2), float64(len(chars))))]` | clamp | **proved** (pre-existing; `min` gives the upper bound) |
| 2 | `conversion/inttoroman.go:41` | `r3[n%1e4/1e3]` | `%` | **proved this pass** |
| 3 | `conversion/inttoroman.go:41` | `r2[n%1e3/1e2]` | `%` | **proved this pass** |
| 4 | `conversion/inttoroman.go:41` | `r1[n%100/10]` | `%` | **proved this pass** |
| 5 | `conversion/inttoroman.go:41` | `r0[n%10]` | `%` | **proved this pass** |
| 6 | `math/krishnamurthy.go:30` | `digitFact[n%10]` | `%` | **proved** (pre-existing; loop invariant `n > 0`) |
| 7 | `other/password/generator.go:42` | `chars[c%charLen]` | `%` | **proved this pass** |
| 8 | `sort/radixsort.go:21` | `digits[(item/exp)%10]` | `%` | **reports** — missing capability below |
| 9 | `sort/radixsort.go:28` | `output[digits[(arr[i]/exp)%10]-1]` | `%` | **reports** — missing capability below |
| 10 | `sort/radixsort.go:29` | `digits[(arr[i]/exp)%10]` | `%` | **reports** — missing capability below |
| 11 | `structure/trie/trie_bench_test.go:50` | `arr[i%3000]` | `%` | **proved** (pre-existing) |
| 12 | `structure/trie/trie_bench_test.go:64` | `arr[i%3000]` | `%` | **proved** (pre-existing) |
| 13 | `structure/trie/trie_bench_test.go:78` | `arr[i%3000]` | `%` | **proved** (pre-existing) |

**13 sites: 10 proved, 3 reporting.** Five were proved before the 776 baseline
(polybius, krishnamurthy, trie ×3); five were proved across this pass and the previous one
(inttoroman ×4, generator). The corpus contains **zero** other clamp-in-index sites and
**zero** other `%`-in-index sites, so there is no further computed-index gain available in
this corpus beyond the three `radixsort.go` obligations.

### 4a. Why the three `radixsort.go` sites cannot be proved soundly here

```go
16  func countSort[T constraints.Integer](arr []T, exp T) []T {
17      var digits [10]int
20      for _, item := range arr {
21          digits[(item/exp)%10]++                      // <-- site 21
28          output[digits[(arr[i]/exp)%10]-1] = arr[i]   // <-- site 28
29          digits[(arr[i]/exp)%10]--                    // <-- site 29
```

The upper bounds are already fine (`%10 <= 9 = len(digits)-1` and `digits` is a `[10]int`).
What is missing is on the other side:

* **Sites 21 and 29 — sign of the dividend.** `T` is `constraints.Integer`, i.e. possibly
  signed and possibly negative; Go's `%` keeps the dividend's sign, so `item/exp` being
  negative makes the index negative and panics. Non-negativity is *not* a local fact: it
  holds only because every call path supplies non-negative arrays —
  `unsignedRadixSort` (`radixsort.go:41`) always receives either `negatives`, built at
  line 54 as `-item` under `item < 0`, or `nonNegatives`, built at line 56 as `item` under
  `item >= 0` (calls at lines 59 and 65). Discharging this needs an **interprocedural
  element-sign contract** (a summary "all elements of this `[]T` argument are >= 0"
  propagated into `countSort`); the analyzer has only per-scalar guard/interval facts and
  no element-property contracts on slices.
* **Sites 21 and 29 — `exp > 0`.** `exp` comes from `for exp := T(1); ...; exp *= 10`
  (`radixsort.go:40`). It is non-zero by construction, but the analyzer does not evaluate a
  conversion of a constant through a type parameter (`T(1)`), so the divisor has no
  non-zero fact and the division obligation is also still open.
* **Site 28 — bucket count >= 1.** `digits[b]-1` needs `digits[b] >= 1`, where `digits` was
  prefix-summed at line 24 over counts accumulated in the loop at line 21 that includes the
  current element. That is a **counting invariant** relating an array cell to a loop that
  incremented it — outside the interval/guard abstraction.

A proof of any of these without those facts would be unsound (negative input is reachable
for `RadixSort` on a negative array if the sign-split were removed), so they keep reporting.

### 4b. Why the other reporting sites need no computed-index rule

The remaining possible-defect findings are *not* computed-index sites by this definition.
The largest families are `x` plain (696), `x − k` (126 distinct expressions), `x + k` (55):
their blockers are slice extents unknown at parameters, affine offsets bounded against a
different slice, and `values[l/2]`-style midpoints with an unproven range — none involve
`%` or a clamp helper.

## 5. Verdict on the computed-index share of the gain

```
computed-index proofs   : 6 (%) + 2 (length-division) = 8   -> 8/21  = 38.1 %
non-computed-index      : 13 (table extents / loop bounds)   -> 13/21 = 61.9 %
-------------------
total prove-side deltas : 21
```

**Computed-index rules do not carry at least half of the gain, and cannot on this corpus.**
The reason is arithmetic, not assertion: after this pass the corpus holds 13 computed-index
sites in total (10 proved, 3 unsound to prove without the missing facts in §4a), so the
maximum remaining computed-index gain is 3, which would make 8 + 3 = 11 < 18 of the 21
net-safe slots. The `%`-family alone is 6, capped at 9 with the radixsort sites.

## 6. Negative controls still reporting

| control | location | status |
|---|---|---|
| `ClampByteLen` — `chars[c % charLen]`, `chars` a parameter, no `<256` bound | probe `goprobe14` | reports |
| `ClampByteLenBad` | probe `goprobe14` | reports |
| `s[x % len(s)]` — dividend sign unknown | probe `goprobe13` | reports |
| `u[v % 8]` — divisor exceeds unknown extent | probe `goprobe13` | reports |
| `s[x % k]` (+ modulo-by-zero) | probe `goprobe13` | reports |
| `s[min(i, len(s) - 1)]` — `i` may be negative | probe `goprobe13` | reports |
| `s[max(0, i)]` — `i` may exceed `len-1` | probe `goprobe13` | reports |
| `s[clampInt(i, 0, len(s) - 1)]` — helper not modelled | probe `goprobe13` | reports |
| `values[l / 2 - 1]` with only `l >= 1` (panics at `l == 1`) | probe `gv6`, corpus `median.go:25` | reports |
| `q := len(s) / 2; s[q]` with unknown `len` (panics at `len == 0`) | probe `gv6` | reports |

No control was admitted; none of the corpus sites above is proved through a loosened
expectation. No test or expectation file was modified.

## 7. Verification

Run on the binary that produced `go_j1.json`:

* `cargo build --release` — clean (pre-existing warnings only).
* `cargo test --release --bin keller-verify` — 376 passed, 0 failed, 1 ignored.
* `python tests/trust_checks.py` — exit 0.
* `tests/lang_audit_smoke.ps1` — 19/19 passed.
* Debug-instrumentation grep (`GO_.*_DEBUG`, `eprintln!`) in `src/go/lower.rs`,
  `src/go/parser.rs` — 0 matches.
* `git status` — `src/**` only.
* Eleven other language audits on the same binary, all unchanged from the previous pass:
  ts 5860/6698, scala 1/1, php 279/325, java 35675/45285, asm 5971/7858, cpp 993/1295,
  ruby 136/177, powershell 16/21, csharp 11373/15046, dart 83/143, kotlin 8/32.
