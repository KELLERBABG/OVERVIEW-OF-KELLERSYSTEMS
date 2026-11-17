//! # Symbolic Execution Engine — Core Library
//!
//! A formal verification engine for smart contracts using abstract interpretation,
//! symbolic execution, SMT solving (Z3), path constraint generation, vulnerability
//! pattern matching, taint analysis, and counter-example generation.
//!
//! ## Architecture
//!
//! The engine is organized into the following modules:
//!
//! - **[`types`]**: Core domain types (addresses, values, execution state, errors)
//! - **[`evm`]**: EVM bytecode parsing, opcode definitions, symbolic executor, gas costs
//! - **[`ir`]**: Intermediate representation & control flow graph construction
//! - **[`abstract_interpretation`]**: Abstract domain engine for symbolic state
//! - **[`path_constraints`]**: Branch condition collection and path constraint building
//! - **[`state_explorer`]**: State space exploration strategies (BFS, DFS, heuristic)
//! - **[`smt`]**: SMT solver interface (SMT-LIB translation, Z3 integration)
//! - **[`verification`]**: Formal verification of invariants and properties
//! - **[`counter_examples`]**: Exploit input synthesis from SMT models
//! - **[`vulnerabilities`]**: Vulnerability pattern matching (reentrancy, overflow, etc.)
//! - **[`gas`]**: Gas consumption analysis and unbounded loop detection
//! - **[`taint`]**: Taint analysis for untrusted input flow tracking
//! - **[`spec_gen`]**: Automated formal specification generation
//! - **[`analysis`]**: Top-level analysis orchestration

// Public API
pub mod abstract_interpretation;
pub mod analysis;
pub mod baseline;
pub mod counter_examples;
pub mod disasm;
pub mod evm;
pub mod flash_loan;
pub mod gas;
pub mod ir;
pub mod path_constraints;
pub mod smt;
pub mod spec_gen;
pub mod state_explorer;
pub mod summaries;
pub mod taint;
pub mod testgen;
pub mod types;
pub mod verification;
pub mod vulnerabilities;

// New high-value architectural modules
pub mod concolic;
pub mod hash;
pub mod z3_backend;

// Re-export key types for convenience
pub use analysis::{AnalysisConfig, AnalysisEngine, AnalysisReport};
pub use baseline::{Baseline, BaselineEntry};
pub use concolic::{ConcolicConfig, ConcolicEngine, ConcreteEVM, ConcreteTrace};
pub use disasm::{disassemble, DisasmLine};
pub use evm::{executor::SymbolicExecutor, opcodes::Instruction, parser::ParsedBytecode};
pub use flash_loan::{
    analyze as analyze_price_manipulation, ConstantProductPool, ManipulationQuery,
    ManipulationVerdict, PriceThreshold,
};
pub use hash::{
    mapping_slot, provably_disjoint, slot_relation, structural_relation, SlotRelation,
    SymbolicHashTable,
};
pub use ir::loops::{natural_loops, LoopRegion};
pub use ir::{build_ir, ContractIR, ControlFlowGraph};
pub use smt::{SmtConfig, SmtResult, SmtSolver};
pub use summaries::{
    chainlink_freshness, erc20_transfer_postconditions, uniswap_constant_product, InterfaceKind,
    SummaryRegistry,
};
pub use types::{
    Address, ExecutionError, ExecutionState, ExecutionStatus, SymExpr, SymVarId, SymbolicValue,
    U256,
};
pub use verification::{
    prove_inductive, InductionProblem, InductionProof, InvariantSeverity, Transition,
    VerificationResult, Verifier,
};
pub use vulnerabilities::{ScanResult, Vulnerability, VulnerabilityScanner};
pub use z3_backend::{SmtLibBackend, SolverBackend, Z3NativeBackend, Z3Solver};

/// The current version of the symbolic execution engine.
pub const VERSION: &str = env!("CARGO_PKG_VERSION");

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_version_exists() {
        assert!(!VERSION.is_empty());
    }

    #[test]
    fn test_core_types_reexported() {
        let _addr = Address::zero();
        let _val = SymbolicValue::concrete(42);
        let _state = ExecutionState::default();
    }
}
