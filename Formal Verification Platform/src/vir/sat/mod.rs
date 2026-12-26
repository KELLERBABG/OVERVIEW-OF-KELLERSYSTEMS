//! In-process pure-Rust CDCL SAT solver, Level-0 CNF preprocessor, and
//! independent RUP (DRAT-add) UNSAT proof verifier.
//!
//! Extracted from `PeqNP` (`sat_workbench`) with zero additional crate
//! dependencies (`std` + `serde`).

pub mod cdcl;
pub mod cnf;
pub mod drat;
pub mod preprocess;
pub mod smt_bool;

pub use cdcl::CdclSolver;
pub use cnf::CnfFormula;
pub use drat::{verify_rup_proof, verify_rup_proof_at};
pub use preprocess::{preprocess, PreprocessReport};
pub use smt_bool::{try_solve_bool_smt, BoolSmtResult};

use serde::{Deserialize, Serialize};
use std::sync::{atomic::AtomicBool, Arc};

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(tag = "type", content = "data")]
pub enum SolveStatus {
    Sat(Vec<bool>),
    Unsat,
    Cancelled,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SolveResult {
    pub solver_name: String,
    pub status: SolveStatus,
    pub elapsed_ns: u128,
    pub decisions: u64,
    pub propagations: u64,
    pub conflicts: u64,
    pub learned_clauses: u64,
    /// For `Sat`: verified by `CnfFormula::verify`.
    /// For `Unsat`: verified by the independent RUP checker (`drat::verify_rup_proof`).
    pub verified: bool,
}

/// Convenience helper: solve `formula` with RUP proof checking enabled.
pub fn solve_verified(formula: &CnfFormula) -> SolveResult {
    let mut solver = CdclSolver::new();
    solver.solve(formula, Arc::new(AtomicBool::new(false)))
}

/// Convenience helper: solve `formula` with Level-0 preprocessing enabled (no RUP proof).
pub fn solve_fast(formula: &CnfFormula) -> SolveResult {
    let mut solver = CdclSolver::without_proof();
    solver.solve(formula, Arc::new(AtomicBool::new(false)))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pigeonhole(holes: usize) -> CnfFormula {
        let pigeons = holes + 1;
        let num_vars = pigeons * holes;
        let var = |p: usize, hole: usize| -> i32 { (p * holes + hole + 1) as i32 };
        let mut clauses = Vec::new();
        for p in 0..pigeons {
            clauses.push((0..holes).map(|h| var(p, h)).collect());
        }
        for h in 0..holes {
            for p1 in 0..pigeons {
                for p2 in (p1 + 1)..pigeons {
                    clauses.push(vec![-var(p1, h), -var(p2, h)]);
                }
            }
        }
        CnfFormula::new(num_vars, clauses)
    }

    #[test]
    fn test_dimacs_roundtrip_and_sat() {
        let dimacs = "c sample 3-var SAT\np cnf 3 3\n1 2 0\n-1 3 0\n-2 -3 0\n";
        let f = CnfFormula::parse_dimacs(dimacs).expect("valid DIMACS");
        assert_eq!(f.num_vars, 3);
        assert_eq!(f.clauses.len(), 3);

        let rt = CnfFormula::parse_dimacs(&f.to_dimacs()).expect("roundtrip DIMACS");
        assert_eq!(f, rt);

        let res = solve_verified(&f);
        match res.status {
            SolveStatus::Sat(ref model) => {
                assert!(res.verified);
                assert!(f.verify(model));
                assert!(f.broken_clauses(model).is_empty());
            }
            other => panic!("expected SAT, got {other:?}"),
        }

        let fast = solve_fast(&f);
        assert!(matches!(fast.status, SolveStatus::Sat(_)));
        assert!(fast.verified);
    }

    #[test]
    fn test_pigeonhole_unsat_rup_verified() {
        let php = pigeonhole(3); // 4 pigeons, 3 holes -> UNSAT
        let res = solve_verified(&php);
        assert_eq!(res.status, SolveStatus::Unsat);
        assert!(res.verified, "RUP proof check must succeed for PHP(3)");

        let fast = solve_fast(&php);
        assert_eq!(fast.status, SolveStatus::Unsat);
    }

    #[test]
    fn test_rup_rejects_bogus_proof() {
        let f = CnfFormula::new(2, vec![vec![1, 2], vec![-1, 2]]);
        let cancel = AtomicBool::new(false);
        // Empty clause alone is not RUP-implied by a satisfiable formula.
        assert_eq!(verify_rup_proof_at(&f, &[vec![]], &cancel), Some(0));
        assert!(!verify_rup_proof(&f, &[vec![-2], vec![]], &cancel));
    }

    #[test]
    fn test_preprocess_reconstruct_model() {
        let f = CnfFormula::new(
            4,
            vec![vec![1, 2], vec![-1, 3], vec![2, 4], vec![-3, -4], vec![1]],
        );
        let (reduced, report) = preprocess(&f, true);
        assert!(!report.unsat);
        let res = solve_fast(&reduced);
        let SolveStatus::Sat(mut model) = res.status else {
            panic!("expected SAT after preprocess");
        };
        model.resize(f.num_vars, false);
        for &(v, b) in &report.assignments {
            model[v] = b;
        }
        report.reconstruct(&mut model);
        assert!(f.verify(&model), "reconstructed model must satisfy original CNF");
    }
}
