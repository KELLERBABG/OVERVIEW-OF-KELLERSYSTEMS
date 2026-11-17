use crate::path_constraints::PathConstraint;
use crate::types::{SymExpr, SymbolicValue, U256};
use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum SmtResult {
    Sat(Vec<SmtModelValue>),
    Unsat,
    Unknown,
    Error(String),
}
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SmtModelValue {
    pub variable: String,
    pub value: String,
}
#[derive(Debug, Clone)]
pub struct SmtConfig {
    pub timeout_ms: u64,
    pub produce_models: bool,
    pub memory_limit_mb: u64,
}
impl Default for SmtConfig {
    fn default() -> Self {
        Self {
            timeout_ms: 30_000,
            produce_models: true,
            memory_limit_mb: 1024,
        }
    }
}
#[derive(Debug, Clone)]
pub struct SmtSolver {
    pub config: SmtConfig,
}
impl SmtSolver {
    pub fn new(config: SmtConfig) -> Self {
        Self { config }
    }
    pub fn check_sat(&self, constraint: &PathConstraint) -> SmtResult {
        if !constraint.feasible
            || constraint
                .conditions
                .iter()
                .any(|c| c.as_concrete() == Some(U256::ZERO))
        {
            return SmtResult::Unsat;
        }
        if constraint
            .conditions
            .iter()
            .all(|c| c.as_concrete().is_some())
        {
            return SmtResult::Sat(Vec::new());
        }
        crate::z3_backend::solve_native(self, constraint)
    }
    pub fn is_unsat(&self, constraint: &PathConstraint) -> bool {
        matches!(self.check_sat(constraint), SmtResult::Unsat)
    }
    pub fn get_model(&self, constraint: &PathConstraint) -> Option<Vec<SmtModelValue>> {
        if let SmtResult::Sat(model) = self.check_sat(constraint) {
            Some(model)
        } else {
            None
        }
    }
    pub fn symbols(constraint: &PathConstraint) -> BTreeSet<u64> {
        fn collect(value: &SymbolicValue, result: &mut BTreeSet<u64>) {
            if let SymbolicValue::Symbolic(id) = value {
                result.insert(id.0);
            }
            for operand in value.operands() {
                collect(operand, result);
            }
        }
        let mut result = BTreeSet::new();
        for value in &constraint.conditions {
            collect(value, &mut result);
        }
        result
    }
    pub fn to_smt_lib(&self, value: &SymbolicValue) -> String {
        fn term(value: &SymbolicValue) -> String {
            match value {
                SymbolicValue::Concrete(u) => format!("#x{u:064x}"),
                SymbolicValue::Symbolic(id) => format!("sym_{}", id.0),
                SymbolicValue::Expression(expr) => {
                    let binary = |op: &str, a: &SymbolicValue, b: &SymbolicValue| {
                        format!("({op} {} {})", term(a), term(b))
                    };
                    let boolean = |op: &str, a: &SymbolicValue, b: &SymbolicValue| {
                        format!(
                            "(ite {} {} {})",
                            binary(op, a, b),
                            term(&SymbolicValue::concrete(1)),
                            term(&SymbolicValue::concrete(0))
                        )
                    };
                    match expr.as_ref() {
                        SymExpr::Add(a, b) => binary("bvadd", a, b),
                        SymExpr::Sub(a, b) => binary("bvsub", a, b),
                        SymExpr::Mul(a, b) => binary("bvmul", a, b),
                        SymExpr::Div(a, b) | SymExpr::Mod(a, b) => format!(
                            "(ite (= {} {}) {} {})",
                            term(b),
                            term(&SymbolicValue::concrete(0)),
                            term(&SymbolicValue::concrete(0)),
                            binary(
                                if matches!(expr.as_ref(), SymExpr::Div(_, _)) {
                                    "bvudiv"
                                } else {
                                    "bvurem"
                                },
                                a,
                                b
                            )
                        ),
                        SymExpr::And(a, b) => binary("bvand", a, b),
                        SymExpr::Or(a, b) => binary("bvor", a, b),
                        SymExpr::Xor(a, b) => binary("bvxor", a, b),
                        SymExpr::Not(a) => format!("(bvnot {})", term(a)),
                        SymExpr::Shl(a, b) => binary("bvshl", a, b),
                        SymExpr::Shr(a, b) => binary("bvlshr", a, b),
                        SymExpr::Eq(a, b) => boolean("=", a, b),
                        SymExpr::Lt(a, b) => boolean("bvult", a, b),
                        SymExpr::Gt(a, b) => boolean("bvugt", a, b),
                        SymExpr::Byte(n, a) => {
                            if *n < 32 {
                                format!(
                                    "((_ zero_extend 248) ((_ extract {} {}) {}))",
                                    255 - *n as usize * 8,
                                    248 - *n as usize * 8,
                                    term(a)
                                )
                            } else {
                                term(&SymbolicValue::concrete(0))
                            }
                        }
                        SymExpr::Keccak256(a) => format!("(keccak256 {})", term(a)),
                        SymExpr::MappingSlot(k, b) => {
                            format!("(mapping_slot {} {})", term(k), term(b))
                        }
                        SymExpr::Sload(a) => format!("(storage {})", term(a)),
                        SymExpr::CalldataLoad(a) => format!("(calldata {})", term(a)),
                        SymExpr::Ite(c, a, b) => format!(
                            "(ite (not (= {} {})) {} {})",
                            term(c),
                            term(&SymbolicValue::concrete(0)),
                            term(a),
                            term(b)
                        ),
                    }
                }
            }
        }
        term(value)
    }
    pub fn constraint_to_smt_lib(&self, constraint: &PathConstraint) -> String {
        let mut result = format!("(set-option :timeout {})\n(set-option :memory_max_size {})\n(set-option :produce-models {})\n(define-sort Word () (_ BitVec 256))\n(declare-fun keccak256 (Word) Word)\n(declare-fun mapping_slot (Word Word) Word)\n(declare-fun storage (Word) Word)\n(declare-fun calldata (Word) Word)\n", self.config.timeout_ms, self.config.memory_limit_mb, self.config.produce_models);
        for id in Self::symbols(constraint) {
            result.push_str(&format!("(declare-const sym_{id} Word)\n"));
        }
        if !constraint.feasible {
            result.push_str("(assert false)\n");
        }
        for condition in &constraint.conditions {
            result.push_str(&format!(
                "(assert (not (= {} #x{})))\n",
                self.to_smt_lib(condition),
                "0".repeat(64)
            ));
        }
        result.push_str("(check-sat)\n");
        result
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn concrete_constraints() {
        let solver = SmtSolver::new(SmtConfig::default());
        assert_eq!(
            solver.check_sat(&PathConstraint::new()),
            SmtResult::Sat(vec![])
        );
        let mut path = PathConstraint::new();
        path.add_condition(SymbolicValue::concrete(0));
        assert_eq!(solver.check_sat(&path), SmtResult::Unsat);
    }
    #[test]
    fn word_terms_are_well_sorted() {
        let solver = SmtSolver::new(SmtConfig::default());
        assert_eq!(solver.to_smt_lib(&SymbolicValue::concrete(42)).len(), 66);
        let condition: SymbolicValue = SymExpr::Eq(
            SymbolicValue::fresh(crate::types::SymVarId(4)),
            SymbolicValue::concrete(7),
        )
        .into();
        let mut path = PathConstraint::new();
        path.add_condition(condition);
        let script = solver.constraint_to_smt_lib(&path);
        assert!(script.contains("declare-const sym_4"));
        assert!(script.contains("(ite (= sym_4"));
    }
}
