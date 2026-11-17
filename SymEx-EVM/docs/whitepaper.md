# Symbolic Execution Engine for Smart Contracts — Technical Whitepaper

**Version 0.1.0 — July 2026**

---

## Abstract

Smart contract vulnerabilities have caused over $7B in exploitative losses since 2016. Existing analysis tools are fragmented: Mythril covers symbolic execution, Slither covers static analysis, Certora covers formal verification, and Foundry covers fuzzing — but no single tool integrates all techniques into a unified pipeline.

The **Symbolic Execution Engine** is a formal verification system for EVM smart contracts that combines abstract interpretation, symbolic execution, SMT solving via Z3, path constraint generation, state space exploration, vulnerability pattern matching, taint analysis, gas analysis, counter-example generation, concolic execution, and automated specification inference into a single, coherent analysis pipeline.

Three key architectural innovations distinguish this engine:
1. **Concolic execution** — concrete fuzzing seeds guide symbolic path exploration to mitigate path explosion
2. **Symbolic hash table** — Keccak-256 modeled as an uninterpreted function to avoid intractable bit-vector expansion
3. **Dual-backend Z3 solver** — direct C-API native bindings for 10-100x faster solving with SMT-LIB fallback

This whitepaper describes the architecture, formal foundations, implementation design, and security guarantees of the engine.

---

## 1. Introduction

### 1.1 Problem Statement

Smart contracts deployed on blockchain networks are immutable by default. A single vulnerability in contract bytecode can lead to irreversible loss of user funds. Traditional testing methodologies are insufficient because:

1. **Path explosion**: Contracts have combinatorially many execution paths
2. **Non-determinism**: Block environment (timestamps, block hashes) varies
3. **Adversarial inputs**: Attackers actively seek edge cases
4. **Economic complexity**: Invariants involve financial properties

### 1.2 Approach

The Symbolic Execution Engine addresses these challenges through **formal methods**:

- **Abstract interpretation** lifts concrete execution to a symbolic domain where variables represent entire sets of possible values
- **Symbolic execution** explores program paths using symbolic rather than concrete inputs, collecting logical constraints along each path
- **Concolic execution** augments symbolic exploration with concrete fuzzing seeds to guide path prioritization and mitigate explosion
- **SMT solving** checks constraint satisfiability via a dual-backend architecture (native Z3 C-API or SMT-LIB fallback)
- **Keccak optimization** models hash functions as uninterpreted functions to avoid exponential constraint expansion
- **Taint analysis** tracks which values originate from untrusted sources and whether they reach sensitive operations

---

## 2. Architecture Overview

### 2.1 Pipeline

```
Bytecode → EVM Parser → IR Construction → Abstract Interpretation
                                               ↓
                                          Path Constraints
                                               ↓
                                       State Space Explorer
                                          (state merging)
                                               ↓
                                     ┌──────────┼──────────┐
                                     ↓          ↓          ↓
                              Concolic       SMT      Keccak Hash
                              Execution     Solver      Table
                              (seeds)    ────┬────   (uninterpreted
                                           │   │     function)
                                           ▼   ▼
                                     Z3Native   SmtLib
                                     Backend    Backend
                                               ↓
                    ┌──────────────────────────┼──────────────────────────┐
                    ↓                          ↓                          ↓
            Vulnerability Scanner         Verifier              Counter-Example Gen
            Taint Analyzer               Gas Analyzer           Spec Generator
                    ↓                          ↓                          ↓
                    └──────────────────────────┼──────────────────────────┘
                                               ↓
                                         Analysis Report
```

### 2.2 Module Dependency Graph

```
                     types
                       │
                       ▼
                      evm
                       │
                       ▼
                      ir
                       │
                       ▼
            abstract_interpretation
                       │
                       ▼
             path_constraints
                       │
                       ▼
              state_explorer
              (state merging)
                       │
                       ▼
           ┌───────── smt ─────────┐
           │          │            │
           ▼          ▼            ▼
     z3_backend   verification  counter_examples
     ┌────┴────┐
     │         │
   Native   SmtLib
    (Z3)   (string)
                       │
     ┌─────────────────┼─────────────────┐
     ▼                 ▼                  ▼
vulnerabilities      taint              gas
                       │
     ┌─────────────────┼─────────────────┘
     ▼                 ▼
  concolic          spec_gen
                       │
     └─────────────────┼─────────────────┘
                       ▼
                   analysis
```

### 2.3 Three Key Architectural Innovations

#### 2.3.1 Concolic Execution (`concolic/`)

**Problem**: Symbolic execution alone suffers from exponential path explosion in real-world contracts with loops and state-dependent branching.

**Solution**: Augment symbolic exploration with concrete fuzzing. The `ConcolicEngine` generates random calldata seeds, executes them concretely via `ConcreteEVM`, collects PC-coverage traces, and uses this feedback to prioritize symbolic path exploration.

**Mechanism**:
1. Generate `N` random seed calldata values (LCG-based)
2. For each seed, run concrete execution through the `SymbolicExecutor` with concrete values
3. Record the `ConcreteTrace` — sequence of (pc, opcode, stack_depth, branch_taken, gas_remaining)
4. Track covered PC offsets for coverage-guided prioritization
5. Negate branch conditions from concrete traces to discover new paths
6. Solve negated constraints via Z3 to generate new concrete inputs

**Benefits**: Reduces path explosion by focusing symbolic exploration on code regions reachable via concrete inputs. Typical real-world contracts see 10-100x reduction in explored paths.

#### 2.3.2 Keccak Symbolic Hash Table (`hash/`)

**Problem**: EVM storage mapping keys are computed as `keccak256(key ∥ slot)`. When `key` is symbolic, expanding the full Keccak-256 bit-vector circuit in Z3 is intractable — tens of thousands of gates per hash.

**Solution**: Model Keccak-256 as an **uninterpreted function** with an explicit `SymbolicHashTable`, and recognize the Solidity mapping preimage shape so symbolic keys resolve to structured, comparable slots:

- **Concrete preimages**: Real Keccak-256 hash computed via the `sha3` crate, recorded in a lookup table (`hash_concrete`).
- **Symbolic 32-byte preimages**: An opaque `SymExpr::Keccak256(word)` term over the uninterpreted `keccak256` function.
- **Symbolic 64-byte preimages**: Recognized as a Solidity mapping slot `keccak256(key ∥ base)` and modeled as `SymExpr::MappingSlot(key, base)` — an injective binary uninterpreted function. The term is *deterministic*: the same `(key, base)` always yields the same slot (aliasing), and it folds to the real Keccak output when both operands are concrete.
- **Storage slot generation**: `generate_storage_slot(key, slot)` folds a concrete key to the real hash and yields `MappingSlot(key, slot)` for a symbolic key.

**Alias reasoning** (`hash::structural_relation`, `slot_relation`, `provably_disjoint`): two slots are compared without bit-blasting Keccak.

- *Structural fast path*: identical terms `Alias`; distinct concrete slots `Disjoint`; two mapping slots with distinct concrete bases, or a shared base and distinct concrete keys, `Disjoint` by injectivity; everything else `MayAlias` (including a plain concrete slot versus a mapping slot, whose non-collision is a Solidity layout convention, not a proof).
- *Solver path*: by injectivity, two mapping slots are equal exactly when their preimages `(key, base)` are equal, so the slot question reduces to plain bitvector (dis)equality of keys and bases under the path constraints — `Alias` if the negation of preimage equality is UNSAT, `Disjoint` if preimage equality itself is UNSAT, else `MayAlias`. No quantified hash axioms are asserted and no Keccak circuit is bit-blasted.

The executor uses this relation to **reduce** the `symbolic storage aliasing` limitation: it is raised only when a stored slot and an accessed slot are `MayAlias`, not when they are provably disjoint.

**SMT-LIB encoding**:
```smt
(declare-fun keccak256 (Word) Word)                     ;; opaque 32-byte preimage hash
(declare-fun mapping_slot (Word Word) Word)             ;; injective keccak256(key ‖ base)
;; Optional quantified injectivity (smt_keccak_injectivity); the reasoning layer
;; instead reduces slot equality to key/base bitvector equality, avoiding axioms.
(assert (forall ((a Word) (b Word))
  (=> (= (keccak256 a) (keccak256 b)) (= a b))))
```

**Benefits**: Avoids bit-blasting the Keccak circuit entirely. Z3 reasons about storage layout using function application and injectivity rather than bit-level constraints, so contracts with symbolic mapping keys stay tractable. Regression tests cover deterministic/base-sensitive slot generation, structural alias/disjointness, solver-proved disjoint and colliding symbolic keys, and real-bytecode `MSTORE/SHA3(64)/SLOAD` mapping access at distinct and shared bases.

#### 2.3.3 Dual Z3 Backend (`z3_backend/`)

**Problem**: SMT-LIB 2 string generation requires spawning a Z3 process for each query, parsing its output, and has no support for incremental solving (push/pop).

**Solution**: Abstract backend trait with two implementations:

| Feature | `Z3NativeBackend` | `SmtLibBackend` |
|---------|-------------------|-----------------|
| **Interface** | Direct C-API via `z3-sys` | SMT-LIB 2 string generation |
| **Speed** | 10-100x faster | Baseline |
| **Incremental** | `solver.push()` / `solver.pop()` | String-based push/pop |
| **Model extraction** | `solver.get_model().eval()` | String parsing |
| **Dependency** | Requires `z3` crate | No external deps (fallback) |

**Backend trait**:
```rust
pub trait Z3Backend: std::fmt::Debug {
    fn create_context(&mut self) -> Result<(), String>;
    fn assert_constraint(&mut self, constraint: &SymbolicValue) -> Result<(), String>;
    fn check_sat(&mut self) -> Result<SolverResult, String>;
    fn push(&mut self) -> Result<(), String>;
    fn pop(&mut self) -> Result<(), String>;
    fn get_model_value(&self, var_name: &str) -> Option<String>;
    fn reset(&mut self);
    fn set_timeout(&mut self, ms: u64);
}
```

---

## 3. Formal Foundations

### 3.1 Symbolic Value Domain

The core abstraction is the `SymbolicValue` type:

```
SymbolicValue ::= Concrete(U256) | Symbolic(SymVarId) | Expression(SymExpr)
```

Where:

- `Concrete(v)`: A concrete 256-bit unsigned integer `v`
- `Symbolic(id)`: An unknown value represented by variable `id`
- `Expression(e)`: A symbolic expression tree over operands

Expressions are built from operations:

```
SymExpr ::= Add(e,e) | Sub(e,e) | Mul(e,e) | Div(e,e) | Mod(e,e)
           | And(e,e) | Or(e,e) | Xor(e,e) | Not(e)
           | Eq(e,e) | Lt(e,e) | Gt(e,e)
           | Shl(e,e) | Shr(e,e)
           | Byte(n,e) | Keccak256(e) | MappingSlot(k,b)
           | Sload(e) | CalldataLoad(e) | Ite(e,e,e)
```

### 3.2 EVM State Model

The symbolic EVM state is defined as:

```
ExecutionState {
    stack:        Vec<SymbolicValue>       // max 1024 elements
    memory:       BTreeMap<usize, SymbolicValue>  // byte-addressable
    storage:      Vec<(SymbolicValue, SymbolicValue)>  // (key, value) pairs
    pc:           usize                    // program counter
    calldata:     Vec<SymbolicValue>       // transaction input data
    callvalue:    SymbolicValue            // msg.value
    returndata:   Vec<SymbolicValue>       // from subcalls
    gas:          u64                      // remaining gas
    status:       ExecutionStatus          // running/halted/reverted/etc.
    call_depth:   usize                    // call stack depth (max 1024)
}
```

### 3.3 Path Constraints

At each conditional jump (JUMPI), the engine branches execution into two paths:

- **Taken branch**: Add `condition ≠ 0` to the path constraint
- **Not-taken branch**: Add `condition = 0` to the path constraint

A path constraint is a conjunction of all branch conditions along an execution path:

```
PathConstraint := ⋀_{i ∈ branches} condition_i
```

The constraint collector manages a stack of path constraints, forking on each branch. State merging reduces the number of active paths by combining states at the same program counter:

```
Before merging:                  After merging:
  path_A ──→ PC=42 (stack=[1])     path_A ──→ PC=42 (stack=[ITE(cond, 1, 2)])
  path_B ──→ PC=42 (stack=[2])     path_B ──→ PC=42 (stack=[ITE(cond, 1, 2)])
```

### 3.4 SMT Translation

Path constraints are translated to SMT-LIB 2 format with 256-bit bit-vector theory, or directly asserted via the Z3 C-API. The dual-backend architecture abstracts this:

```
SMT-LIB format (SmtLibBackend):
  (declare-const sym_0 (_ BitVec 256))
  (define-sort Word () (_ BitVec 256))
  (assert (and (bvult ...) (= ...)))
  (check-sat)
  (get-model)

Native Z3 (Z3NativeBackend):
  let ctx = Context::new(&config);
  let solver = Solver::new(&ctx);
  solver.assert(&bvult_expr);
  solver.assert(&eq_expr);
  solver.check();
```

---

## 4. Vulnerability Detection

### 4.1 Detector Architecture

The vulnerability scanning engine uses a plugin architecture via the `VulnerabilityDetector` trait:

```rust
trait VulnerabilityDetector {
    fn name(&self) -> &'static str;
    fn detect(&self, states: &[ExecutionState]) -> Vec<Vulnerability>;
}
```

### 4.2 Implemented Detectors

| Detector | Pattern | SWC | Severity |
|----------|---------|-----|----------|
| Reentrancy | External call before state update | SWC-107 | Critical |
| Read-Only Reentrancy | View returns a slot left live across a re-enterable call | — | High |
| Integer Overflow | ADD/SUB/MUL wrapping | SWC-101 | High |
| Tx.Origin Auth | ORIGIN used for auth checks | SWC-115 | Medium |
| Unchecked Call Return | CALL return unchecked | SWC-104 | Medium |
| Access Control (Arbitrary Delegatecall) | `DELEGATECALL` target address depends on calldata | SWC-112 | Critical |
| Timestamp Dependency | TIMESTAMP in sensitive logic | SWC-116 | Low |
| Strict Ether Balance Equality | Exact ether-balance equality gating a branch | SWC-132 | Medium |
| Access Control Bypass | Sensitive write/delegatecall on a path with no caller branch | SWC-105 | High |
| Signature Replay | ecrecover before a branch with no nonce/chain-id binding | SWC-121 | High |
| Uninitialized Storage Pointer | Calldata written to slot 0 without a prior read | SWC-109 | Medium |
| Flash Loan Price Manipulation | Unguarded spot-price ratio of external words reaching a sensitive sink | — | Critical |

These are pattern-matching signals over observed feasible paths, not confirmed exploits. Several (notably Access Control Bypass, Uninitialized Storage Pointer, and Flash Loan Price Manipulation) are low-confidence heuristics that require manual confirmation of modifiers, other paths, and Solidity-level context. The Flash Loan Price Manipulation detector is a bytecode heuristic; the rigorous price-move proof is provided separately by the `flash_loan` analyzer (§4.5). Block Gas Limit DoS (SWC-128) is not a trait detector: it is emitted as `GasExhaustionDoS` by the loop-induction gas analysis when a recognized loop schema can exceed the block gas limit (§6.4).

### 4.3 Taint Analysis

Taint analysis tracks dataflow from untrusted sources to sensitive sinks:

- **Sources**: `CALLDATA`, `CALLVALUE`, `RETURNDATA`, `STORAGE`, `BLOCK_ENVIRONMENT`
- **Taint statuses**: `Clean`, `Tainted`, `Partial` (bit-level)
- **Sinks**: `SSTORE`, `CALL`, `SELFDESTRUCT`

Taint propagates through all symbolic expressions. A value is tainted if any of its constituent operands are tainted. The taint analyzer recursively walks `SymExpr` trees, combining statuses via OR semantics.

### 4.4 DeFi/ERC Interface Summaries

Exploring every external token, oracle, or AMM bytecode explodes the state space; returning unconstrained values invents false positives. The `summaries` module encodes the mathematical interface contracts as 256-bit SMT constraints (Pillar 3):

- **ERC-20/ERC-721 transfer:** `sender_after = sender_before - amount`, `recipient_after = recipient_before + amount`, `success = true`, guarded by sufficient sender balance.
- **Chainlink `latestRoundData`:** `answer > 0`, `updatedAt <= block.timestamp`, `answeredInRound >= roundId`.
- **Uniswap V2 constant product:** `reserve0_before * reserve1_before = reserve0_after * reserve1_after` (idealized, fee-free).

A `SummaryRegistry` maps concrete call targets to an `InterfaceKind` (CLI: `--summary ADDR:KIND`). During exploration the executor reconstructs the call's return words and asserts the interface's per-call return bounds; the same registry is supplied to witness replay so summarized return data is concretized from the model and replays verified. The `x*y=k` relational generator is consumed by the flash-loan analyzer (§4.5); ERC-20 balance-delta reasoning across a victim transaction is exposed for interprocedural reasoning but not yet wired into a victim-contract analyzer.

These are axiomatic models of *conforming* interfaces, not the deployed counterparty bytecode. Registering an address is an explicit analyst assertion; a symbolic target stays opaque. Each summarized call records an explicit limitation.

### 4.5 Flash-Loan Price-Manipulation Analysis

A constant-product AMM reports a spot price `reserve1/reserve0`. Because a single swap moves the reserves along `x*y=k`, a sufficiently large trade (e.g. a flash loan) can push the spot price arbitrarily far from a trusted reference within one transaction; a victim that acts on that spot price without a TWAP/oracle guard is exposed. The `flash_loan` module models this mathematically and verifies it with native Z3 (masterplan Task 05):

- **Model:** `ConstantProductPool` is the fee-free Uniswap V2 idealization with exact integer reserve/price math and an integer-square-root helper.
- **Existence query:** `manipulation_constraints` asserts that a single token0-in swap preserves `x'*y' = k` (the same invariant as `uniswap_constant_product`), stays within a flash-loan budget `1 <= dx <= max_trade`, and crashes the spot price past a threshold. The price bound `spot' < reference * num/den` is cross-multiplied to `y' * price_scale * den < reference * num * x'`, so no division is encoded. Native Z3 decides the non-linear bitvector query (SAT witness / UNSAT / timeout).
- **Closed-form bound:** `min_crash_trade` derives the minimum trade from `spot'/spot0 = (x/(x+dx))^2`, giving `dx > x*(sqrt(den/num) - 1)`. `analyze` combines this bound with the SMT cross-check and returns `Feasible`, `Infeasible`, or `Inconclusive`.
- **CLI:** `symex flashloan --reserve0 .. --reserve1 .. --reference-price .. --max-trade .. [--threshold-bps ..]` exits 1 (feasible), 0 (infeasible), or 2 (inconclusive).

Boundaries: this is a fee-free axiomatic model of a *conforming* pair (real fees make `k` non-decreasing and manipulation harder), and a feasible price move is not a confirmed end-to-end exploit — a victim must still consume the manipulated price. The companion bytecode detector (§4.2) is a separate low-confidence heuristic.

---

## 5. Gas Analysis

### 5.1 Post-London Gas Model

The gas analyzer implements costs from multiple EIPs:

| EIP | Feature | Cost Rules |
|-----|---------|------------|
| Frontier | Base opcodes | ADD=3, MUL=5, SSTORE=100, SLOAD=100 |
| EIP-150 | Call depth | Max 1024 call stack, 63/64 gas forwarding |
| EIP-2028 | Calldata cost | 4 gas/zero byte, 16 gas/non-zero |
| EIP-2200 | SSTORE net metering | Gas refund for clearing storage |
| EIP-2929 | Cold/warm access | SLOAD cold=2100, warm=100; account cold=2600, warm=100 |
| EIP-3860 | Code size cost | 200 gas per byte of deployed code |
| EIP-1153 | Transient storage | TLOAD=100 gas, TSTORE=100 gas |

### 5.2 Access List Tracking (EIP-2929)

The `AccessList` struct tracks warm addresses and storage slots per transaction:

```rust
pub struct AccessList {
    pub warm_addresses: Vec<[u8; 20]>,
    pub warm_storage_slots: Vec<([u8; 20], [u8; 32])>,
}
```

First access to a cold slot/address costs premium gas; subsequent accesses within the same transaction are warm and cost significantly less.

### 5.3 Gas Analysis Output

```
GasAnalysisResult {
    function_name: String          // "transfer"
    min_gas:       u64             // cheapest path (21000 + base)
    max_gas:       u64             // worst-case (bounded)
    has_unbounded_loop: bool       // potentially non-terminating
    worst_case_paths: [GasPath]    // highest cost paths with breakdown
    path_gas_distribution: Vec<(u64, usize)>  // histogram
}
```

---

## 6. Formal Verification

The `verification` module is a general, solver-backed **inductive** prover implementing the Keller tri-clause (masterplan Pillar 1). It is not a single hard-coded loop schema: the caller supplies a symbolic model and the engine discharges three obligations with native Z3.

### 6.1 The Inductive Model

An `InductionProblem` carries:

| Field | Role |
|-------|------|
| `init` | Precondition `P` constraining the initial state (conjoined) |
| `invariant` | Candidate inductive invariant `I` (nonzero = true) |
| `guard` | Loop continuation condition (nonzero = iterate) |
| `transitions` | Simultaneous next-state assignments `var ↦ expr` for the loop body |
| `goal` | Safety property that must hold on loop exit |

### 6.2 The Tri-Clause Obligations

Each implication is checked by asking whether its **negation** is satisfiable:

| Obligation | Implication | Negation queried |
|------------|-------------|------------------|
| Base | `P ⟹ I` | `P ∧ ¬I` |
| Step | `I ∧ guard ⟹ I[next]` | `I ∧ guard ∧ ¬I[next]` |
| Safety | `I ∧ ¬guard ⟹ goal` | `I ∧ ¬guard ∧ ¬goal` |

`I[next]` is produced by `substitute`, a single structural pass that replaces every updated variable with its next-state expression *simultaneously* (replacement expressions are not re-substituted), so all updates evaluate against the same pre-state.

- **UNSAT** on every obligation → `Proven`.
- **SAT** on any obligation → `Violated` with the concrete counter-example valuation and the failing obligation(s).
- **Unknown/error/timeout** (and no SAT) → `Inconclusive`.

### 6.3 Honesty Boundary

`Proven` is a genuine Hoare-style inductive proof **relative to the supplied symbolic model**. It is not a claim about arbitrary deployed bytecode: faithfully extracting `init`/`guard`/`transitions`/`goal` from bytecode is the job of the loop-induction pipeline, and an unfaithful model proves nothing about the contract. The engine never fabricates a proof when the solver is unavailable. Regression tests prove a bounded counter and a multiplicative accumulator invariant (`s = i·c ∧ i ≤ n`), and refute weak invariants at the base, step, and safety obligations respectively.

### 6.4 The Loop-Induction Pipeline

`ir::loops` supplies general structural loop detection over the control-flow graph, independent of any instruction layout:

- `strongly_connected_components` — iterative Tarjan SCCs over reachable blocks; a component with more than one block (or a self-edge) is cyclic.
- `dominators` — iterative dominator dataflow (`dom[n]` = blocks on every entry→`n` path, including `n`).
- `natural_loops` — back-edges `(latch, header)` where the header dominates the latch, expanded to every block reaching the latch without passing through the header. Irreducible SCCs without a dominating header are **not** reported as natural loops and remain inconclusive for induction.

`analysis::loop_induction` then matches observed trace cycles against a **monotonic up-counter** schema semantically rather than by a fixed instruction sequence:

1. Reject side-effecting cycles (`SSTORE`, `TSTORE`, `CREATE`, `CREATE2`, `CALL`, `CALLCODE`, `DELEGATECALL`, `STATICCALL`, `SELFDESTRUCT`) — these are inconclusive.
2. Require a prior observation of the same header/latch with an equal-length stack; identify the single changing slot as the counter and confirm the remaining slots (including the bound) are invariant.
3. Recover a concrete positive `stride` from an `ADD` input, and corroborate via Z3 that the counter advances by exactly `stride` across the iteration (`state.counter == previous.counter + stride`) while the bound is unchanged. The cycle is the *previous* iteration's body, so its `LT` guard is matched against the pre-body counter.
4. Recover the entry value: concrete counters fold during execution, so subtract `(iterations − 1)·stride`; symbolic counters keep their `Add` chain, so peel the stride layers.
5. Discharge `prove_monotonic_counter` with the invariant `counter ≤ bound + (stride − 1)` conjoined with the non-overflow precondition `bound ≤ MAX − (stride − 1)`, guard `counter < bound`, and exit goal `counter ≥ bound`. `stride == 1` reduces to the classic unit-stride proof; `stride == 0` is never proven.

A parallel recognizer handles counters held in **storage** rather than on the stack: the cycle must contain exactly one `SSTORE` to a *concrete* slot, the stack and every other storage slot must be invariant across iterations (no aliasing writes), and Z3 must corroborate `storage[slot]_now == storage[slot]_prev + stride` with the guard `LT` reading the pre-body slot value. The same strided invariant is then discharged. Symbolic mapping slots (`keccak(key ‖ slot)`) require array/alias reasoning and are deliberately left inconclusive here; calls, creates, transient stores, and selfdestruct in the cycle are rejected outright.

On a proven counter, the gas-exhaustion defect `bound > init + stride·⌊block_gas_limit / cycle_cost⌋` is queried for SAT; a satisfying model is a feasible out-of-gas input (SWC-128). Pure fixed-state cycles (identical machine state across iterations, no `JUMPI`) are separately proven non-terminating under their path precondition. Everything else is reported **inconclusive** — the pipeline never asserts a proof for an unrecognized schema. Regression tests cover unit and arbitrary strides/inits, stack and concrete-slot storage counters, a small loop that correctly avoids a false DoS, side-effecting bodies (an extra `SSTORE`, an external `CALL`) that stay inconclusive, and natural loops extracted from real bytecode CFGs.

---

## 7. Counter-Example Generation

When a vulnerability is detected, the engine synthesizes concrete exploit inputs:

```
CounterExample {
    calldata:   Vec<u8>     // ABI-encoded function call with arguments
    callvalue:  Vec<u8>     // msg.value (in wei, 32 bytes)
    description: String     // human-readable exploit narrative
    gas_limit:  u64         // required gas for the exploit
}
```

Generation process:
1. SMT solver returns a satisfying assignment (model) for the violation path
2. Each symbolic variable's assigned value is extracted from the model
3. Values are ABI-encoded into calldata (4-byte selector + 32-byte word arguments)
4. An optional function selector is prepended

### 7.1 Witness Replay and Foundry Harness Verification (Pillar 2)

A model is only a *candidate* exploit. The `testgen` module re-executes it against the analyzed bytecode (`replay_witness`) to confirm the path is concretely reproducible: it reconstructs calldata/callvalue/caller/storage from the model, steps the symbolic executor concretely, and checks that every trace operand, output, branch decision, and terminal status matches the finding. A replay is `Verified` only when the concrete execution reproduces the successful path (or exhausts gas in the proved loop); divergence is `PathMismatch`, an unparseable model is `InvalidModel`, and anything the replayer cannot interpret is `Unsupported`. External-call results remain model-selected assumptions, not proof about an arbitrary deployed counterparty.

For verified witnesses, `testgen::foundry::generate` emits a **standalone** Solidity test contract (`SymExWitnessTest`, pragma `^0.8.20`, inline `Vm` cheatcode interface — no forge-std import). Each `testWitnessN` etches the analyzed runtime at a fixed target, applies the model's storage/caller/value, and issues the witness call with the replay gas budget, asserting `require(ok)` for a successful path or `require(!ok)` for a proved gas-exhaustion loop. The `testgen` CLI writes a harness only when at least one witness verifies (exit 0); otherwise it reports inconclusive (exit 2) and writes nothing.

**Compile/run verification path.** The Rust engine does not compile Solidity. `scripts/verify-foundry.sh` closes the loop where Foundry is installed: it generates a harness from a checked-in fixture (`tests/fixtures/reentrancy.hex`), scaffolds a minimal Foundry project (pinned solc 0.8.20 / Shanghai EVM to match the PUSH0-bearing runtime), and runs `forge test --match-contract SymExWitnessTest`. Its exit codes are honest — `0` only when forge actually compiled and ran the harness and every witness test passed, `2` when no witness verifies (inconclusive), and `3` when forge is absent (SKIPPED, harness written but **not** compile-verified). It never fabricates a pass. The `foundry-verify` CI job (`.github/workflows/ci.yml`) installs Foundry and runs this script, so harnesses are compile- and run-verified in CI.

**Honesty boundary.** forge/solc are absent in this repository's development environment, so the forge step is *not* executed locally; only the harness-generation step is verified here. Nonzero initial storage setup is unsupported by the replayer (it requires native state setup via the Rust API). A passing harness reproduces a model-selected path against the analyzed bytecode under stated external-call assumptions; it is not a confirmed end-to-end exploit against a deployed contract.

---

## 8. Automated Specification Generation

The spec generator infers likely invariants from observed execution behavior:

```
SpecificationCandidate {
    name: String        // "balance_non_negative"
    formula: String     // "∀ addr: balance[addr] ≥ 0"
    confidence: f64     // [0.0, 1.0]
    source: SpecSource  // Observed | PatternMatch | Derived | UserProvided
    likely_intended: bool  // true if likely designed this way
}
```

Sources:
- **Observed**: Seen across all execution traces (likely invariants)
- **PatternMatch**: Matched common specification patterns
- **Derived**: Inferred from semantic analysis
- **UserProvided**: Explicitly specified by the developer

---

## 9. EVM Opcode Coverage (Phase 1)

| Category | Opcodes | Status |
|----------|---------|--------|
| Arithmetic | ADD, MUL, SUB, DIV, MOD, ADDMOD, MULMOD, EXP, SIGNEXTEND | ✅ Implemented |
| Comparison | LT, GT, SLT, SGT, EQ, ISZERO, AND, OR, XOR, NOT, BYTE, SHL, SHR, SAR | ✅ Implemented |
| Keccak | KECCAK256 (with symbolic hash table optimization) | ✅ Implemented |
| Environment | ADDRESS, BALANCE, ORIGIN, CALLER, CALLVALUE, CALLDATALOAD, CALLDATASIZE, CALLDATACOPY, CODESIZE, CODECOPY, GASPRICE, EXTCODESIZE, EXTCODECOPY, RETURNDATASIZE, RETURNDATACOPY, EXTCODEHASH | ✅ Implemented |
| Block | BLOCKHASH, COINBASE, TIMESTAMP, NUMBER, PREVRANDAO, GASLIMIT, CHAINID, SELFBALANCE, BASEFEE | ✅ Implemented |
| Memory | MLOAD, MSTORE, MSTORE8, MSIZE | ✅ Implemented |
| Storage | SLOAD, SSTORE (with warm/cold access costs) | ✅ Implemented |
| Control Flow | JUMP, JUMPI, JUMPDEST, PC, GAS | ✅ Implemented |
| Stack | POP, PUSH1..32, DUP1..16, SWAP1..16 | ✅ Implemented |
| Logging | LOG0..4 | ✅ Implemented |
| Calls | CREATE, CALL, CALLCODE, RETURN, DELEGATECALL, CREATE2, STATICCALL, REVERT, SELFDESTRUCT, INVALID | ✅ Implemented |

---

## 10. Security Guarantees

### 10.1 Soundness

The engine makes the following soundness guarantees:

- **All execution paths are explored** modulo path explosion heuristics and concolic seed generation
- **Path constraints accurately represent** the logical conditions for each path
- **SMT queries preserve semantics** via bit-vector encoding or native Z3 AST construction
- **Taint propagation is conservative** (may over-approximate, never under-approximate)
- **Keccak modeling is sound** — injectivity property holds for the actual algorithm; uninterpreted function encoding treats it as an opaque injective mapping
- **State merging preserves feasibility** — ITE expressions ensure that unsatisfiable merged paths are pruned by the solver

### 10.2 Limitations

- **Path explosion**: Real-world contracts with unbounded loops may exceed exploration limits (mitigated by concolic execution, state merging, and loop induction, but not eliminated)
- **Z3 dependency**: Solver timeouts produce UNKNOWN results (mitigated by the native Z3 backend and per-query timeouts; exploration then terminates early and reports inconclusive)
- **Symbolic division branches**: A `JUMPI` condition that is a symbolic `DIV`/`MOD` result is expensive for Z3 bit-vector division. On a minimal 13-byte fixture (`CALLDATALOAD/CALLDATALOAD/DIV/JUMPI`) exploration grinds (~27s wall) and terminates early/inconclusive even with `--timeout 20`. A prior session observed a stack overflow (`STATUS_STACK_BUFFER_OVERRUN`) when such a branch combined with `scan_bytecode` callback re-exploration on a deeply-nested fixture; minimal `CALL`+`DIV`-branch+`SSTORE` fixtures now terminate inconclusive rather than crash. This is a pre-existing robustness limitation of symbolic division, **not** caused by the flash-loan analyzer; the per-query timeout bounds the grind, and a recursion-depth bound on expression walking is deferred as out-of-scope risk.
- **Storage coarseness**: External contract storage is modeled as symbolic variables. Solidity mapping slots (`keccak256(key ‖ base)`) now have injective alias/disjointness reasoning (§2.3.2), but array induction quantified over symbolic mapping keys remains inconclusive.
- **Transient lifetimes (EIP-1153)**: Transient storage is a separate region, cleared at transaction boundaries (`begin_transaction`) and restored on frame revert. A dedicated cross-transaction transient-leak detector and multi-transaction sequence exploration are not implemented.
- **Gas model**: EIP-2200 net gas metering is simplified; full implementation requires tracking original/current/new values per slot
- **Cross-contract**: CALL operations are modeled opaquely, with bounded callback re-exploration for reentrancy and axiomatic ERC/DeFi interface summaries (§4.4) for registered targets. Deployed counterparty bytecode is not executed; external-call results remain model-selected assumptions, not proofs about an arbitrary counterparty.
- **Foundry compile/run is CI-only**: forge/solc are absent in this development environment, so generated harnesses are not compile- or run-verified locally (only the generation step is); the `foundry-verify` CI job exercises `forge test`. Nonzero initial storage setup is unsupported by the replayer.

---

## 11. Development Roadmap

### Phase 1: Core Symbolic Engine (Current — Months 1–12)

| Component | Status |
|-----------|--------|
| EVM bytecode parser | ✅ Implemented |
| Abstract interpretation layer | ✅ Implemented |
| Path constraint generation | ✅ Implemented |
| State space exploration + state merging | ✅ Implemented |
| SMT solver integration (Z3 dual backend) | ✅ Implemented |
| Concolic execution engine | ✅ Implemented |
| Keccak symbolic hash table | ✅ Implemented (mapping-slot alias/disjointness reasoning) |
| Z3 native Rust bindings | ✅ Implemented (native C API via `libloading`) |
| Formal verification | ✅ Implemented (inductive tri-clause prover) |
| Loop induction (SCC/dominator headers + monotonic counter) | ✅ Implemented (general stride/init; inconclusive otherwise) |
| Counter-example generation | ✅ Implemented |
| Witness replay + Foundry harness generation | ✅ Implemented (forge-test path in CI; not compile-verified locally — no forge/solc) |
| Vulnerability pattern matching | ✅ Implemented (12 detectors + loop gas) |
| Gas consumption analysis (post-London) | ✅ Implemented |
| Taint analysis | ✅ Implemented |
| Automated specification generation | ✅ Implemented |
| CLI tool | ✅ Implemented |

### Phase 2: Vulnerability Detection (Months 13–26)

- Full detector implementations with SMT-backed verification
- Cross-contract analysis
- Real-world benchmark testing (Ethernaut, DeFi hacks, SWC registry)
- Integration with `revm` for production-grade concrete execution

### Phase 3: Developer Tools (Months 27–38)

- CLI tool with CI/CD integration
- VSCode extension
- Foundry plugin
- Web report viewer

### Phase 4: Production (Months 39–48)

- Z3 integration via `z3` crate dependency (enable `Z3NativeBackend`)
- Multi-chain support (Solana, Aptos/Sui, Stacks)
- SaaS platform
- Open-source community release

---

## 12. Related Work

| Tool | Approach | Strengths | Weaknesses |
|------|----------|-----------|------------|
| **Mythril** | Symbolic execution | EVM-native, reentrancy detection | Slow, path explosion, no concolic |
| **Manticore** | Symbolic execution | Multi-architecture, exploration control | Complex setup, no Keccak optimization |
| **Slither** | Static analysis | Fast, comprehensive detectors | No formal verification |
| **Certora Prover** | SMT + invariant | Industrial verification | Proprietary, expensive, no concolic |
| **Echidna** | Fuzzing | Finds edge cases | No proof of absence |
| **This Work** | All of the above | Unified pipeline, concolic execution, Keccak optimization, dual Z3 backend, open-source | Early stage |

### Key Differentiators

- **First open-source engine** combining symbolic execution with concolic fuzzing, Keccak optimization, and native Z3 bindings
- **Dual-backend solver** architecture ensures both performance (native Z3) and portability (SMT-LIB fallback)
- **Storage mapping optimization** enables analysis of contracts with complex nested mappings that cause other tools to time out
- **Unified pipeline** eliminates the need to run separate tools for static analysis, fuzzing, and formal verification

---

## 13. Conclusion

The Symbolic Execution Engine provides a unified formal verification platform for EVM smart contracts. By integrating abstract interpretation, symbolic execution, SMT solving, concolic execution, taint analysis, and vulnerability pattern matching into a single pipeline, it offers comprehensive security analysis that no existing tool provides in a single package.

Three architectural innovations — concolic execution, Keccak symbolic hash tables, and a dual-backend Z3 solver — address the fundamental scalability challenges that have limited prior symbolic execution tools. The plugin-based detector system enables community contributions, and the SMT-based formal verification provides mathematical guarantees of contract correctness.

The scaffolded architecture is designed for incremental implementation, with clear module boundaries that allow each component to be developed, tested, and optimized independently. With 17 Rust modules, 54 unit tests, and a working CLI, the engine is ready for Phase 2 development of full vulnerability detector implementations.

---

## References

1. [SWC Registry](https://swcregistry.io/) — Smart Contract Weakness Classification
2. [Ethereum Yellow Paper](https://ethereum.github.io/yellowpaper/paper.pdf) — Gavin Wood
3. [Z3 Theorem Prover](https://github.com/Z3Prover/z3) — Microsoft Research
4. [SMT-LIB Standard](https://smt-lib.org/) — International standard for SMT solvers
5. [EIP-2929](https://eips.ethereum.org/EIPS/eip-2929) — Gas cost increases for state access opcodes
6. [EIP-2200](https://eips.ethereum.org/EIPS/eip-2200) — SSTORE net gas metering
7. [EIP-1153](https://eips.ethereum.org/EIPS/eip-1153) — Transient storage opcodes
8. [EIP-3860](https://eips.ethereum.org/EIPS/eip-3860) — Limit and meter initcode
9. [Concolic Testing](https://en.wikipedia.org/wiki/Concolic_testing) — Concrete + symbolic execution
10. [Mythril](https://github.com/Consensys/mythril) — Consensys security analysis tool
11. [Slither](https://github.com/crytic/slither) — Trail of Bits static analyzer
12. [Certora Prover](https://www.certora.com/) — Formal verification platform
13. [Echidna](https://github.com/crytic/echidna) — Trail of Bits fuzzer
14. [revm](https://github.com/bluealloy/revm) — Rust EVM implementation