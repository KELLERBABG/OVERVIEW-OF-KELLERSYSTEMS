//! VIR obligations: spatial and temporal memory safety properties.

use std::fmt;

/// A spatial obligation (buffer overflow/underflow).
#[derive(Debug, Clone)]
pub enum SpatialObligation {
    BufferOverflow {
        func: String,
        variable: String,
        index: usize,
        bound: usize,
    },
    BufferUnderflow {
        func: String,
        variable: String,
        offset: i64,
    },
}

impl fmt::Display for SpatialObligation {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            SpatialObligation::BufferOverflow { func, variable, index, bound } => {
                write!(f, "BUFFER_OVERFLOW: {}[{}] in {} (bound={})", variable, index, func, bound)
            }
            SpatialObligation::BufferUnderflow { func, variable, offset } => {
                write!(f, "BUFFER_UNDERFLOW: {}{} in {}", variable, offset, func)
            }
        }
    }
}

impl SpatialObligation {
    pub fn func(&self) -> &str {
        match self {
            SpatialObligation::BufferOverflow { func, .. } => func,
            SpatialObligation::BufferUnderflow { func, .. } => func,
        }
    }

    pub fn variable(&self) -> &str {
        match self {
            SpatialObligation::BufferOverflow { variable, .. } => variable,
            SpatialObligation::BufferUnderflow { variable, .. } => variable,
        }
    }

    pub fn index(&self) -> Option<usize> {
        match self {
            SpatialObligation::BufferOverflow { index, .. } => Some(*index),
            _ => None,
        }
    }
}

/// A temporal obligation (use-after-free, double-free, leak).
#[derive(Debug, Clone)]
pub enum TemporalObligation {
    UseAfterFree {
        func: String,
        variable: String,
    },
    DoubleFree {
        func: String,
        variable: String,
    },
    MemoryLeak {
        func: String,
        variable: String,
    },
}

impl fmt::Display for TemporalObligation {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            TemporalObligation::UseAfterFree { func, variable } => {
                write!(f, "USE_AFTER_FREE: {} in {}", variable, func)
            }
            TemporalObligation::DoubleFree { func, variable } => {
                write!(f, "DOUBLE_FREE: {} in {}", variable, func)
            }
            TemporalObligation::MemoryLeak { func, variable } => {
                write!(f, "MEMORY_LEAK: {} in {}", variable, func)
            }
        }
    }
}

impl TemporalObligation {
    pub fn func(&self) -> &str {
        match self {
            TemporalObligation::UseAfterFree { func, .. } => func,
            TemporalObligation::DoubleFree { func, .. } => func,
            TemporalObligation::MemoryLeak { func, .. } => func,
        }
    }

    pub fn variable(&self) -> &str {
        match self {
            TemporalObligation::UseAfterFree { variable, .. } => variable,
            TemporalObligation::DoubleFree { variable, .. } => variable,
            TemporalObligation::MemoryLeak { variable, .. } => variable,
        }
    }
}

/// A set of all obligations for a verification run.
#[derive(Debug, Clone)]
pub struct ObligationSet {
    pub spatial: Vec<SpatialObligation>,
    pub temporal: Vec<TemporalObligation>,
}

impl ObligationSet {
    pub fn new() -> Self {
        Self { spatial: Vec::new(), temporal: Vec::new() }
    }

    pub fn total_count(&self) -> usize {
        self.spatial.len() + self.temporal.len()
    }

    pub fn is_empty(&self) -> bool {
        self.total_count() == 0
    }
}

impl Default for ObligationSet {
    fn default() -> Self {
        Self::new()
    }
}

fn expr_uses_bitwise(expr: &crate::vir::ast::VirExpr) -> bool {
    use crate::vir::ast::{VirBinaryOp, VirExpr};
    match expr {
        VirExpr::Binary(op, l, r) => {
            matches!(
                op,
                VirBinaryOp::BitAnd
                    | VirBinaryOp::BitOr
                    | VirBinaryOp::BitXor
                    | VirBinaryOp::Shl
                    | VirBinaryOp::Shr
            ) || expr_uses_bitwise(l)
                || expr_uses_bitwise(r)
        }
        VirExpr::Unary(_, inner) | VirExpr::Load { address: inner, .. } => {
            expr_uses_bitwise(inner)
        }
        VirExpr::Ite(c, t, e) => {
            expr_uses_bitwise(c) || expr_uses_bitwise(t) || expr_uses_bitwise(e)
        }
        VirExpr::Call { args, .. } => args.iter().any(expr_uses_bitwise),
        _ => false,
    }
}

/// Discharges a VIR verification obligation over fixed-width bitvectors (`QF_BV`).
///
/// Used automatically by [`discharge_vir_obligation`] when expressions contain
/// bitwise operators (`&`, `|`, `^`, `<<`, `>>`), and directly when fixed-width
/// two's-complement wraparound semantics are required.
pub fn discharge_vir_obligation_bv(
    assumptions: &[crate::vir::ast::VirExpr],
    violation_cond: &crate::vir::ast::VirExpr,
    bv_vars: &[String],
    bv_bits: u32,
    signed: bool,
    timeout_ms: u64,
) -> crate::python::solver::SolverVerdict {
    let bits = bv_bits.max(1);
    let mut emitter = if signed {
        crate::vir::smt::SmtEmitter::new_signed_bv(bits)
    } else {
        crate::vir::smt::SmtEmitter::new("QF_BV")
    };
    let sort = format!("(_ BitVec {})", bits);
    for var in bv_vars {
        let clean = crate::python::solver::sanitize_ident(var);
        emitter.declare_const(&clean, &sort);
    }
    for assumption in assumptions {
        let smt = emitter.lower_expr(assumption);
        if !smt.is_empty() && smt != "true" {
            emitter.assert_formula(&smt);
        }
    }
    let violation_smt = emitter.lower_expr(violation_cond);
    if !violation_smt.is_empty() {
        emitter.assert_formula(&violation_smt);
    }
    let solvers = crate::vir::portfolio::discover_portfolio_solvers();
    crate::vir::portfolio::solve_racing_portfolio(&emitter.emit_script(), &solvers, timeout_ms)
}

/// Discharges a VIR verification obligation through the SMT-LIB emitter and the
/// competitive multi-solver portfolio (Z3 / CVC5 / Bitwuzla).
///
/// Automatically selects `QF_BV` (64-bit signed bitvectors) when bitwise
/// operators appear in the formula, and `QF_LIA` otherwise:
/// - `SolverVerdict::Pass` (`unsat`): the violation is unreachable under assumptions.
/// - `SolverVerdict::Fail { model }` (`sat`): concrete witness triggers the violation.
/// - `SolverVerdict::Warn { reason }`: solver unavailable or timed out.
pub fn discharge_vir_obligation(
    assumptions: &[crate::vir::ast::VirExpr],
    violation_cond: &crate::vir::ast::VirExpr,
    int_vars: &[String],
    timeout_ms: u64,
) -> crate::python::solver::SolverVerdict {
    if expr_uses_bitwise(violation_cond) || assumptions.iter().any(expr_uses_bitwise) {
        return discharge_vir_obligation_bv(
            assumptions,
            violation_cond,
            int_vars,
            64,
            true,
            timeout_ms,
        );
    }
    let mut emitter = crate::vir::smt::SmtEmitter::new("QF_LIA");
    for var in int_vars {
        let clean = crate::python::solver::sanitize_ident(var);
        emitter.declare_const(&clean, "Int");
    }
    for assumption in assumptions {
        let smt = emitter.lower_expr(assumption);
        if !smt.is_empty() && smt != "true" {
            emitter.assert_formula(&smt);
        }
    }
    let violation_smt = emitter.lower_expr(violation_cond);
    if !violation_smt.is_empty() {
        emitter.assert_formula(&violation_smt);
    }
    let solvers = crate::vir::portfolio::discover_portfolio_solvers();
    crate::vir::portfolio::solve_racing_portfolio(&emitter.emit_script(), &solvers, timeout_ms)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::python::solver::SolverVerdict;
    use crate::vir::ast::{VirBinaryOp, VirExpr};

    #[test]
    fn test_spatial_obligation_display() {
        let obl = SpatialObligation::BufferOverflow {
            func: "main".into(),
            variable: "buf".into(),
            index: 10,
            bound: 5,
        };
        let s = format!("{}", obl);
        assert!(s.contains("BUFFER_OVERFLOW"));
        assert!(s.contains("buf"));
    }

    #[test]
    fn test_temporal_obligation_display() {
        let obl = TemporalObligation::DoubleFree {
            func: "cleanup".into(),
            variable: "ptr".into(),
        };
        let s = format!("{}", obl);
        assert!(s.contains("DOUBLE_FREE"));
    }

    #[test]
    fn test_obligation_set() {
        let set = ObligationSet {
            spatial: vec![SpatialObligation::BufferUnderflow {
                func: "f".into(),
                variable: "p".into(),
                offset: -1,
            }],
            temporal: vec![],
        };
        assert_eq!(set.total_count(), 1);
    }

    #[test]
    fn test_discharge_vir_obligation_unsat_is_safe() {
        let i_var = VirExpr::Var("i".to_string());
        let assumption = VirExpr::Binary(
            VirBinaryOp::And,
            Box::new(VirExpr::Binary(
                VirBinaryOp::Ge,
                Box::new(i_var.clone()),
                Box::new(VirExpr::ConstInt(0, 0)),
            )),
            Box::new(VirExpr::Binary(
                VirBinaryOp::Lt,
                Box::new(i_var.clone()),
                Box::new(VirExpr::ConstInt(10, 0)),
            )),
        );
        let violation = VirExpr::Binary(
            VirBinaryOp::Ge,
            Box::new(i_var),
            Box::new(VirExpr::ConstInt(10, 0)),
        );
        let verdict = discharge_vir_obligation(&[assumption], &violation, &["i".to_string()], 3000);
        assert_eq!(verdict, SolverVerdict::Pass);
    }

    #[test]
    fn test_discharge_vir_obligation_sat_finds_witness() {
        let i_var = VirExpr::Var("i".to_string());
        let assumption = VirExpr::Binary(
            VirBinaryOp::And,
            Box::new(VirExpr::Binary(
                VirBinaryOp::Ge,
                Box::new(i_var.clone()),
                Box::new(VirExpr::ConstInt(0, 0)),
            )),
            Box::new(VirExpr::Binary(
                VirBinaryOp::Le,
                Box::new(i_var.clone()),
                Box::new(VirExpr::ConstInt(10, 0)),
            )),
        );
        let violation = VirExpr::Binary(
            VirBinaryOp::Ge,
            Box::new(i_var),
            Box::new(VirExpr::ConstInt(10, 0)),
        );
        let verdict = discharge_vir_obligation(&[assumption], &violation, &["i".to_string()], 3000);
        match verdict {
            SolverVerdict::Fail { model } => {
                assert_eq!(model.get("i").map(String::as_str), Some("10"));
            }
            other => panic!("Expected SolverVerdict::Fail witness, got {:?}", other),
        }
    }

    #[test]
    fn test_discharge_vir_obligation_bv_bitwise_mask_unsat() {
        let x = VirExpr::Var("x".to_string());
        let masked = VirExpr::Binary(
            VirBinaryOp::BitAnd,
            Box::new(x),
            Box::new(VirExpr::ConstInt(7, 64)),
        );
        let lt_zero = VirExpr::Binary(
            VirBinaryOp::Lt,
            Box::new(masked.clone()),
            Box::new(VirExpr::ConstInt(0, 64)),
        );
        let ge_eight = VirExpr::Binary(
            VirBinaryOp::Ge,
            Box::new(masked),
            Box::new(VirExpr::ConstInt(8, 64)),
        );
        let violation = VirExpr::Binary(VirBinaryOp::Or, Box::new(lt_zero), Box::new(ge_eight));
        let verdict = discharge_vir_obligation(&[], &violation, &["x".to_string()], 3000);
        assert_eq!(verdict, SolverVerdict::Pass);
    }

    #[test]
    fn test_discharge_vir_obligation_bv_bitwise_overflow_sat() {
        let x = VirExpr::Var("x".to_string());
        let masked = VirExpr::Binary(
            VirBinaryOp::BitAnd,
            Box::new(x),
            Box::new(VirExpr::ConstInt(7, 64)),
        );
        let violation = VirExpr::Binary(
            VirBinaryOp::Ge,
            Box::new(masked),
            Box::new(VirExpr::ConstInt(7, 64)),
        );
        let verdict = discharge_vir_obligation(&[], &violation, &["x".to_string()], 3000);
        match verdict {
            SolverVerdict::Fail { model } => {
                assert!(model.contains_key("x"), "expected witness for x, got {:?}", model);
            }
            other => panic!("expected Fail with witness, got {:?}", other),
        }
    }
}
