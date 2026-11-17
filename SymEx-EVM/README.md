# Symbolic Execution Engine for Smart Contracts

A formal verification engine for EVM smart contracts combining abstract interpretation, symbolic execution, SMT solving (Z3), path constraint generation, vulnerability pattern matching, taint analysis, and counter-example generation.

## Features

- **EVM Bytecode Analysis**: Instruction-aligned parsing and bounded execution of supported arithmetic, control-flow, memory, storage, and call instructions; unsupported instructions are reported.
- **Symbolic Execution**: Concrete, symbolic, and expression values with 256-bit arithmetic, solver-pruned branches, and explicit depth/path/loop limits.
- **State Exploration**: BFS and DFS execution; an ITE merge helper is available but runtime merging and coverage-guided prioritization are not integrated.
- **SMT Solving**: SMT-LIB 2 serialization evaluated through the dynamically loaded native Z3 C API, with timeout, memory limits, SAT models, UNSAT, and unknown/error reporting. Buffered push/pop scopes do not reuse native solver contexts.
- **Memory and Storage**: Byte-addressable memory, zero-padded calldata, persistent storage, and transaction-scoped transient storage. Solidity mapping slots `keccak256(key ‖ base)` are modeled as an injective uninterpreted function (`SymExpr::MappingSlot`), so identical terms alias and distinct concrete bases — or keys constrained distinct — are provably disjoint, reducing the symbolic-aliasing limitation where separation is proved. Symbolic memory offsets and unconstrained key collisions remain limited.
- **Vulnerability Detection**: Twelve partial detectors plus recognized-loop gas exhaustion; bounded callback entry exploration checks call/write ordering and mutex guards, and a cross-path read-only reentrancy check flags views that expose storage slots left live across a re-enterable call. Findings are not automatically confirmed exploits.
- **Taint Analysis**: Observed CALLDATA/CALLVALUE flows to storage writes and calls, without inferring authorization correctness.
- **DeFi/ERC Interface Summaries**: Axiomatic SMT models for ERC-20/ERC-721 transfer balance deltas, Chainlink oracle freshness (`answer > 0`, `updatedAt <= block.timestamp`, `answeredInRound >= roundId`), and the Uniswap V2 `x*y=k` constant product. Registered per concrete call target (`--summary ADDR:KIND`), they constrain summarized return values during exploration and replay; they model conforming interfaces, not the deployed counterparty bytecode.
- **Flash-Loan Price-Manipulation Analysis**: A constant-product AMM model with a native-Z3 existence query that proves whether a single swap within a flash-loan budget can push the spot price past a deviation threshold (`x*y=k` preserved, cross-multiplied price bound), plus a closed-form minimum-trade bound. The `flashloan` CLI command reports feasible/infeasible/inconclusive; a bytecode detector flags unguarded spot-price ratios reaching sensitive sinks. This is a fee-free axiomatic price-move proof, not a confirmed end-to-end exploit.
- **Gas Analysis**: Quadratic memory expansion, supported opcode costs, cold/warm accesses, concrete SSTORE transitions, and monotonic-counter loop induction. Opaque external execution and refunds prevent complete gas bounds.
- **Loop Induction & CFG Analysis**: Tarjan strongly-connected components, iterative dominator dataflow, and natural-loop extraction (`ir::loops`) recognize loop headers independently of any instruction layout. Trace cycles are matched semantically against a monotonic up-counter schema — a stack counter or a single concrete storage slot, any concrete positive stride and initial value, with Z3-corroborated cross-iteration deltas — and discharged by the inductive tri-clause; side-effecting, symbolic-mapping, or unrecognized cycles stay explicitly inconclusive.
- **Path Witnesses**: Byte-level calldata and callvalue reconstructed from native solver models; initial storage and external-world assumptions are not fully concretized.
- **Verified Witness Replay**: Re-executes model-selected paths against the analyzed bytecode, checking operands, outputs, branches, and terminal status; only replays that reproduce the path are marked verified. External-call results remain explicit assumptions.
- **Foundry Harness Generation**: Emits a standalone Solidity test contract (`vm.etch`/`store`/`deal`/`prank`, no forge-std import) that replays verified witnesses. The engine itself does not compile Solidity; `scripts/verify-foundry.sh` and the `foundry-verify` CI job compile and run the harness with `forge test` where Foundry is installed. forge/solc are absent in this development environment, so harnesses are **not** compile-verified locally — the script exits 3 (SKIPPED) rather than fabricating a pass.
- **Observed Specifications**: Concrete storage values shared by observed terminal paths, not proved global invariants.
- **Inductive Invariant Verification**: A general Z3-backed tri-clause prover — base (`P ⟹ I`), step (`I ∧ guard ⟹ I[next]` via simultaneous next-state substitution), and safety (`I ∧ ¬guard ⟹ goal`). Each obligation is discharged by checking its negation for UNSAT; SAT yields a concrete counter-example and unknown/error is inconclusive. `Proven` is a Hoare-style proof relative to the supplied symbolic model, not a claim about arbitrary deployed bytecode.
- **CLI Reports**: Human, JSON, and SARIF output; strict verification fails closed on incomplete analysis.
- **Concrete Seed Execution**: Bounded seed execution and trace collection; solver-driven seed mutation is not integrated.

## Project Structure

```
├── Cargo.toml                          # Workspace root
├── crates/
│   ├── core/                           # Core analysis library
│   │   └── src/
│   │       ├── lib.rs                  # Public API & re-exports
│   │       ├── types/                  # Address, U256, SymbolicValue (Concrete|Symbolic|Expression), SymExpr, ExecutionState, ExecutionError
│   │       ├── evm/                    # 256-entry opcode table, bytecode parser, symbolic executor, post-London gas costs
│   │       ├── ir/                     # BasicBlock, ControlFlowGraph, ContractIR, build_ir()
│   │       ├── abstract_interpretation/ # Abstract domain engine (Symbolic|Interval|Concrete)
│   │       ├── path_constraints/       # Branch condition collection & constraint forking
│   │       ├── state_explorer/         # Bounded BFS/DFS exploration + optional merge helper
│   │       ├── summaries/              # Axiomatic DeFi/ERC interface models (ERC-20/721, Chainlink, Uniswap)
│   │       ├── flash_loan/             # Constant-product AMM spot-price manipulation analyzer (Z3)
│   │       ├── smt/                    # High-level SMT solver interface
│   │       ├── z3_backend/             # Native Z3 library loading + SMT-LIB wrapper
│   │       ├── hash/                   # SymbolicHashTable — Keccak uninterpreted function optimization
│   │       ├── concolic/               # Concolic execution engine (concrete seeds + symbolic constraints)
│   │       ├── verification/           # Invariant proving & formal verification
│   │       ├── counter_examples/       # Exploit input synthesis from SMT models
│   │       ├── vulnerabilities/        # 12 pattern-matching detectors
│   │       ├── gas/                    # Gas consumption analysis
│   │       ├── taint/                  # Data flow tracking (sources → sinks)
│   │       ├── spec_gen/               # Automated specification inference
│   │       ├── analysis/               # Full pipeline orchestrator
│   │       └── testgen/                # Verified witness replay + Foundry harness generation
│   └── cli/                            # `symex` command-line tool
│       └── src/main.rs                 # analyze, scan, gas, verify, explain, testgen, flashloan, detectors, version
├── docs/
│   ├── architecture.md                 # Architecture diagrams, module dependencies, data flow
│   └── whitepaper.md                   # 13-section technical whitepaper
├── tests/
│   ├── integration_test.rs             # Integration tests
│   └── fixtures/                       # Checked-in bytecode + audit baseline
├── scripts/verify-foundry.sh           # forge-test verification path for generated harnesses
└── .github/workflows/ci.yml            # CI: build/test/clippy/fmt/docs, audit gate, foundry-verify
```

## Implementation Status

The executable pipeline now performs bytecode parsing, bounded symbolic path exploration, native Z3 satisfiability checks, call/write ordering analysis with bounded callback entry exploration, cross-path read-only reentrancy precondition matching, trace-based taint and gas accounting, and narrowly recognized loop induction. Findings distinguish feasible path conditions from demonstrated exploitability. External calls remain opaque unless a registered DeFi/ERC interface summary applies, symbolic storage aliasing and unsupported instructions make results incomplete, and general smart-contract safety is not proved.

The larger enterprise upgrade blueprint remains only partially implemented: comprehensive cross-contract reentrancy (executing deployed counterparty bytecode) and arbitrary loop invariants beyond monotonic counters (e.g. invariants quantified over symbolic mapping arrays) are not available yet. Axiomatic interface summaries (ERC-20/ERC-721 transfer, Chainlink freshness, Uniswap constant product) now exist and constrain registered external calls during exploration and replay, but they model conforming interfaces rather than deployed counterparty bytecode. A flash-loan analyzer now verifies `x*y=k` across a swap and proves whether a single swap within a budget can move the spot price past a deviation threshold (native Z3 plus a closed-form minimum-trade bound); it is a fee-free price-move proof for a conforming pair, not a confirmed exploit, and ERC-20 balance-delta reasoning across a victim transaction is still not wired into an interprocedural analyzer. Read-only reentrancy precondition matching and baseline regression gating now exist; the baseline gate is a regression check against explicitly accepted findings, never a proof of global safety. Witness replay and Foundry harness generation now exist for model-selected paths, and `scripts/verify-foundry.sh` plus the `foundry-verify` CI job compile and run them with `forge test` where Foundry is installed; forge/solc are absent in this development environment, so harnesses are not compile-verified locally, and nonzero initial storage setup is unsupported. No latency or zero-false-positive guarantees are made. Transient storage persists across frames of a transaction and is reset by `begin_transaction`, not at every frame return. A pre-existing robustness limitation (not caused by the flash-loan analyzer) affects symbolic division branches: a `JUMPI` condition that is a symbolic `DIV`/`MOD` result is expensive for Z3 bit-vector division, so exploration grinds and terminates early/inconclusive under `--timeout`; a prior session observed a stack overflow when such a branch combined with callback re-exploration on a deeply-nested fixture (minimal fixtures now terminate inconclusive rather than crash).

## Quick Start

Install a native Z3 shared library before running solver-backed analysis or integration tests. On Linux, install `libz3-dev`; on Windows or macOS, set `SYMEX_Z3_LIBRARY` to the absolute path of `libz3.dll` or `libz3.dylib`. The `z3-solver` Python package also distributes this library; Python is not used during analysis. Solver unavailability is reported explicitly, never treated as UNSAT.

The CLI supports `--format json` and `--format sarif`, plus `verify <bytecode-file> --profile strict --sarif <new-file>`. Verification returns 1 for a supported gas-exhaustion proof and 2 for incomplete or inconclusive verification; it currently never claims global safety with exit 0. With `--baseline <file>`, verification becomes a regression gate: it exits 0 when every finding is already accepted in the baseline and 1 when a new finding appears. Record or refresh the accepted set with `--baseline <file> --update-baseline` (this overwrites the baseline by explicit request). The gate compares per-rule, per-program-counter fingerprints and warns when the contract hash differs from the baseline; passing it means "no new finding relative to the baseline", never a safety proof. The `testgen -i <bytecode-file> -o <new-file.sol>` command writes a Foundry harness only when at least one witness replays successfully (exit 0); otherwise it reports inconclusive and exits 2 without writing. Use `--gas-limit` to bound replay cost for unbounded loops. The `explain -i <bytecode-file>` command prints each finding with its disassembled witness path (the finding's program counter marked), the solver model valuation, the concrete replay status, and the assumptions behind it; its `--gas-limit` bounds the replay budget (default 10000) so gas-exhaustion replays stay responsive. Input files are EVM bytecode, not Solidity source. `.hex` accepts whitespace and a `0x` prefix; `.bin` and `.bytecode` are always raw binary. SARIF and harness artifacts are created only if the output path does not already exist.

```bash
# Build the workspace
cargo build --workspace

# Run unit and integration tests (native Z3 required)
cargo test --workspace

# Run the example
cargo run --example basic_analysis -p symbolic-execution-core

# Use the CLI
cargo run -p symbolic-execution-cli -- --help
```

## CLI Usage

```bash
# Full analysis of a contract bytecode file
cargo run -p symbolic-execution-cli -- analyze -i contract.hex

# Vulnerability scan
cargo run -p symbolic-execution-cli -- scan -i contract.hex

# Summarize external calls to known interfaces (repeatable; ADDR:KIND)
cargo run -p symbolic-execution-cli -- analyze -i contract.hex --summary 0x1234:erc20 --summary 0x2000:chainlink

# Gas analysis
cargo run -p symbolic-execution-cli -- gas -i contract.hex

# Flash-loan price-manipulation feasibility (exit 1 feasible, 0 infeasible, 2 inconclusive)
cargo run -p symbolic-execution-cli -- flashloan --reserve0 1000 --reserve1 1000 --reference-price 1 --max-trade 100000 --threshold-bps 5000

# Replay verified witnesses and emit a Foundry harness (exit 2 if none verify)
cargo run -p symbolic-execution-cli -- testgen -i contract.hex -o Witness.t.sol

# Compile-and-run a generated harness with forge test (exit 0 verified, 2 inconclusive,
# 3 forge absent/SKIPPED). Defaults to tests/fixtures/reentrancy.hex; runs in the
# foundry-verify CI job where Foundry is installed.
bash scripts/verify-foundry.sh [input.hex] [workdir]

# Explain findings: disassembled witness path, model valuation, replay status, assumptions
cargo run -p symbolic-execution-cli -- explain -i contract.hex
cargo run -p symbolic-execution-cli -- explain -i contract.hex --format json --gas-limit 10000

# Record accepted findings, then gate future runs against them (exit 1 on a new finding)
cargo run -p symbolic-execution-cli -- verify contract.hex --baseline accepted.json --update-baseline
cargo run -p symbolic-execution-cli -- verify contract.hex --baseline accepted.json

# List available vulnerability detectors
cargo run -p symbolic-execution-cli -- detectors

# Show version
cargo run -p symbolic-execution-cli -- version
```

## Architecture

The executable pipeline builds instruction-aligned IR, initializes bounded symbolic calldata, explores feasible branches, and analyzes successful traces plus loop cutoffs. Native Z3 evaluates serialized 256-bit SMT-LIB constraints; both backend wrappers require the same shared library.

Concrete Keccak preimages are hashed exactly. Symbolic 32-byte preimages use an uninterpreted `keccak256` function; symbolic 64-byte preimages are recognized as Solidity mapping slots `keccak256(key ‖ base)` and modeled as an injective uninterpreted `mapping_slot` function, with structural and Z3-backed alias/disjointness reasoning (`hash::slot_relation`, `provably_disjoint`). Other symbolic preimage sizes are unsupported. Every symbolic Keccak carries an explicit limitation; the hash-table and concrete-seed APIs are not complete feedback or cross-contract reasoning systems.

### Pipeline Stages

1. **EVM Parser** → Instruction stream and validated jump destinations.
2. **IR Construction** → Basic blocks, conservative control-flow edges, and selector patterns.
3. **Symbolic Initialization** → Byte-constrained calldata, callvalue, and optional selector constraints.
4. **Bounded Exploration** → Supported instruction stepping, branch forking, and UNSAT pruning.
5. **Trace Analysis** → Partial detectors, bounded callback entry checks, observed taint and gas.
6. **Loop Assessment** → Recognized monotonic-counter induction (any concrete stride/init) or pure fixed-state cycles; side-effecting and unrecognized schemas are inconclusive.
7. **Reporting** → Feasible input models, observed storage candidates, and explicit limitations.

## Module Overview

| Module | Description | Key Types |
|--------|-------------|-----------|
| `types` | Core domain types | `Address`, `U256`, `SymVarId`, `SymbolicValue`, `SymExpr` (20 variants), `ExecutionState`, `ExecutionStatus`, `ExecutionError` |
| `evm` | EVM instruction set & symbolic executor | `Instruction` (256-entry table), `ParsedBytecode`, `SymbolicExecutor`, `BranchConstraints`, `StepResult`, `AccessList` |
| `ir` | Intermediate representation + structural loop detection | `BasicBlock`, `BlockId`, `ControlFlowGraph`, `ContractIR`, `ContractMetadata`, `loops::{LoopRegion, natural_loops, strongly_connected_components, dominators}` |
| `abstract_interpretation` | Symbolic state management | `AbstractDomain` (Symbolic/Interval/Concrete), `AbstractConfig`, `AbstractInterpreter` |
| `path_constraints` | Branch condition collection | `PathConstraint`, `ConstraintCollector` |
| `state_explorer` | State space search + merging | `SearchStrategy` (BFS/DFS/Coverage/Heuristic), `MergedState`, `ExplorerConfig`, `StateSnapshot`, `ExplorationResult` |
| `summaries` | Axiomatic DeFi/ERC interface models | `InterfaceKind`, `SummaryRegistry`, `erc20_transfer_postconditions`, `chainlink_freshness`, `uniswap_constant_product` |
| `flash_loan` | Constant-product AMM price-manipulation analysis | `ConstantProductPool`, `ManipulationQuery`, `PriceThreshold`, `ManipulationVerdict`, `manipulation_constraints`, `analyze` |
| `smt` | High-level SMT solver | `SmtConfig`, `SmtSolver`, `SmtResult`, `SmtModelValue` |
| `z3_backend` | Dual Z3 solver backend | `Z3Backend` trait, `Z3NativeBackend`, `SmtLibBackend`, `Z3Solver`, `SolverBackend` |
| `hash` | Keccak uninterpreted function + mapping-slot alias reasoning | `HashEntry`, `SymbolicHashTable`, `SlotRelation`, `mapping_slot`, `structural_relation`, `slot_relation`, `provably_disjoint` |
| `concolic` | Concolic execution engine | `ConcolicConfig`, `ConcreteTrace`, `TraceStep`, `ConcreteEVM`, `ConcolicEngine` |
| `verification` | Inductive tri-clause verification (Z3) | `InductionProblem`, `InductionProof`, `Transition`, `Obligation`, `ObligationReport`, `VerificationResult`, `Verifier`, `prove_inductive`, `substitute` |
| `counter_examples` | Exploit input synthesis | `CounterExample`, `CounterExampleGenerator` |
| `vulnerabilities` | Vulnerability pattern matching | `Severity` (Critical/High/Medium/Low/Info), `Vulnerability`, `ScanResult`, `VulnerabilityDetector` trait, `VulnerabilityScanner` |
| `gas` | Gas consumption analysis | `GasAnalysisResult`, `GasPath`, `GasBreakdown`, `GasAnalyzerConfig`, `GasAnalyzer` |
| `taint` | Taint tracking | `TaintStatus` (Clean/Tainted/Partial), `TaintSource` (Calldata/Callvalue/Returndata/Storage/Block), `TaintSink` (Sstore/Call/SelfDestruct), `TaintFlow`, `TaintAnalyzer` |
| `spec_gen` | Automated specification generation | `SpecificationCandidate`, `SpecSource` (Observed/PatternMatch/Derived/UserProvided), `SpecGenConfig`, `SpecGenerator` |
| `analysis` | Full pipeline orchestration + loop induction | `AnalysisConfig`, `AnalysisReport`, `AnalysisEngine`, `loop_induction::{LoopAssessment, assess_loops, prove_monotonic_counter, prove_unit_stride}` |
| `testgen` | Verified witness replay + Foundry harnesses | `WitnessReplay`, `ReplayStatus`, `replay_witness`, `foundry::generate` |
| `baseline` | Audit regression gating | `Baseline`, `BaselineEntry`, `fingerprint`, `contract_hash` |
| `disasm` | Instruction-aligned disassembly | `DisasmLine`, `disassemble` |

## License

Apache 2.0