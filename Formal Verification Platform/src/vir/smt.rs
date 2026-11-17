//! SMT-LIB 2.6 Constraint Generation Engine for Keller-VIR.
//!
//! Emits bitvector (QF_BV), linear integer (QF_LIA), and memory/array constraints (QF_ABV).

use crate::vir::ast::*;

pub struct SmtEmitter {
    logic: &'static str,
    signed_bv: bool,
    default_bv_bits: u32,
    declarations: Vec<String>,
    assertions: Vec<String>,
}

impl SmtEmitter {
    pub fn new(logic: &'static str) -> Self {
        Self {
            logic,
            signed_bv: false,
            default_bv_bits: 64,
            declarations: Vec::new(),
            assertions: Vec::new(),
        }
    }

    /// Creates an SMT emitter configured for signed fixed-width bitvectors (`QF_BV`).
    pub fn new_signed_bv(bits: u32) -> Self {
        Self {
            logic: "QF_BV",
            signed_bv: true,
            default_bv_bits: bits.max(1),
            declarations: Vec::new(),
            assertions: Vec::new(),
        }
    }

    /// Creates an SMT emitter configured for bitvector array theory (`QF_ABV`).
    pub fn new_abv(bits: u32) -> Self {
        Self {
            logic: "QF_ABV",
            signed_bv: true,
            default_bv_bits: bits.max(1),
            declarations: Vec::new(),
            assertions: Vec::new(),
        }
    }

    pub fn declare_const(&mut self, name: &str, sort: &str) {
        let decl = format!("(declare-const {} {})", name, sort);
        if !self.declarations.contains(&decl) {
            self.declarations.push(decl);
        }
    }

    /// Declares an SMT array `(Array (_ BitVec idx_bits) (_ BitVec val_bits))`.
    pub fn declare_array(&mut self, name: &str, idx_bits: u32, val_bits: u32) {
        let sort = format!("(Array (_ BitVec {idx_bits}) (_ BitVec {val_bits}))");
        self.declare_const(name, &sort);
    }

    /// Asserts functional array write `next_mem = (store prev_mem idx val)`.
    pub fn assert_store(&mut self, next_mem: &str, prev_mem: &str, idx: &VirExpr, val: &VirExpr) {
        let idx_smt = self.lower_expr(idx);
        let val_smt = self.lower_expr(val);
        self.assert_formula(&format!("(= {next_mem} (store {prev_mem} {idx_smt} {val_smt}))"));
    }

    /// Lowers an array read `(select mem idx)`.
    pub fn lower_select(&mut self, mem: &str, idx: &VirExpr) -> String {
        let idx_smt = self.lower_expr(idx);
        format!("(select {mem} {idx_smt})")
    }

    pub fn assert_formula(&mut self, expr: &str) {
        self.assertions.push(format!("(assert {})", expr));
    }

    pub fn is_bitvector_logic(&self) -> bool {
        self.logic.contains("BV")
    }

    pub fn lower_expr(&mut self, expr: &VirExpr) -> String {
        let is_bv = self.is_bitvector_logic();
        match expr {
            VirExpr::Var(name) => name.clone(),
            VirExpr::ConstInt(val, bits) => {
                if is_bv {
                    let w = if *bits > 0 { *bits } else { self.default_bv_bits };
                    if *val < 0 {
                        format!("(bvneg (_ bv{} {}))", val.unsigned_abs(), w)
                    } else {
                        format!("(_ bv{} {})", val, w)
                    }
                } else if *val < 0 {
                    format!("(- {})", val.abs())
                } else {
                    val.to_string()
                }
            }
            VirExpr::ConstFloat(s) => {
                if s.starts_with('-') {
                    format!("(- {})", &s[1..])
                } else {
                    s.clone()
                }
            }
            VirExpr::ConstBool(b) => if *b { "true" } else { "false" }.to_string(),
            VirExpr::Binary(op, lhs, rhs) => {
                let l_smt = self.lower_expr(lhs);
                let r_smt = self.lower_expr(rhs);
                let op_smt = if is_bv {
                    match op {
                        VirBinaryOp::Add => "bvadd",
                        VirBinaryOp::Sub => "bvsub",
                        VirBinaryOp::Mul => "bvmul",
                        VirBinaryOp::Div => if self.signed_bv { "bvsdiv" } else { "bvudiv" },
                        VirBinaryOp::Rem => if self.signed_bv { "bvsrem" } else { "bvurem" },
                        VirBinaryOp::BitAnd => "bvand",
                        VirBinaryOp::BitOr => "bvor",
                        VirBinaryOp::BitXor => "bvxor",
                        VirBinaryOp::Shl => "bvshl",
                        VirBinaryOp::Shr => if self.signed_bv { "bvashr" } else { "bvlshr" },
                        VirBinaryOp::Eq => "=",
                        VirBinaryOp::Ne => "distinct",
                        VirBinaryOp::Lt => if self.signed_bv { "bvslt" } else { "bvult" },
                        VirBinaryOp::Le => if self.signed_bv { "bvsle" } else { "bvule" },
                        VirBinaryOp::Gt => if self.signed_bv { "bvsgt" } else { "bvugt" },
                        VirBinaryOp::Ge => if self.signed_bv { "bvsge" } else { "bvuge" },
                        VirBinaryOp::And => "and",
                        VirBinaryOp::Or => "or",
                    }
                } else {
                    match op {
                        VirBinaryOp::Add => "+",
                        VirBinaryOp::Sub => "-",
                        VirBinaryOp::Mul => "*",
                        VirBinaryOp::Div => "div",
                        VirBinaryOp::Rem => "mod",
                        VirBinaryOp::BitAnd => "bvand",
                        VirBinaryOp::BitOr => "bvor",
                        VirBinaryOp::BitXor => "bvxor",
                        VirBinaryOp::Shl => "bvshl",
                        VirBinaryOp::Shr => "bvlshr",
                        VirBinaryOp::Eq => "=",
                        VirBinaryOp::Ne => "distinct",
                        VirBinaryOp::Lt => "<",
                        VirBinaryOp::Le => "<=",
                        VirBinaryOp::Gt => ">",
                        VirBinaryOp::Ge => ">=",
                        VirBinaryOp::And => "and",
                        VirBinaryOp::Or => "or",
                    }
                };
                format!("({} {} {})", op_smt, l_smt, r_smt)
            }
            VirExpr::Unary(VirUnaryOp::Neg, inner) => {
                let inner_smt = self.lower_expr(inner);
                if is_bv {
                    format!("(bvneg {inner_smt})")
                } else {
                    format!("(- {inner_smt})")
                }
            }
            VirExpr::Unary(VirUnaryOp::Not, inner) => {
                format!("(not {})", self.lower_expr(inner))
            }
            VirExpr::Ite(cond, then_e, else_e) => {
                let c = self.lower_expr(cond);
                let t = self.lower_expr(then_e);
                let e = self.lower_expr(else_e);
                format!("(ite {c} {t} {e})")
            }
            VirExpr::Load { mem_token, address, .. } => {
                let addr_smt = self.lower_expr(address);
                format!("(select {} {})", mem_token, addr_smt)
            }
            VirExpr::Call { target, args } => {
                let mut s = format!("({target}");
                for arg in args {
                    s.push(' ');
                    s.push_str(&self.lower_expr(arg));
                }
                s.push(')');
                s
            }
        }
    }

    pub fn emit_script(&self) -> String {
        let mut script = String::new();
        script.push_str(&format!("(set-logic {})\n", self.logic));
        script.push_str("(set-option :produce-models true)\n");
        for decl in &self.declarations {
            script.push_str(decl);
            script.push('\n');
        }
        for ass in &self.assertions {
            script.push_str(ass);
            script.push('\n');
        }
        script.push_str("(check-sat)\n(get-model)\n");
        script
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_vir_smt_lowering() {
        let mut emitter = SmtEmitter::new("QF_BV");
        emitter.declare_const("x", "(_ BitVec 32)");
        emitter.declare_const("y", "(_ BitVec 32)");
        
        let expr = VirExpr::Binary(
            VirBinaryOp::Add,
            Box::new(VirExpr::Var("x".to_string())),
            Box::new(VirExpr::ConstInt(1, 32)),
        );
        let smt_expr = emitter.lower_expr(&expr);
        assert_eq!(smt_expr, "(bvadd x (_ bv1 32))");

        emitter.assert_formula(&format!("(= y {})", smt_expr));
        let script = emitter.emit_script();
        assert!(script.contains("(set-logic QF_BV)"));
        assert!(script.contains("(assert (= y (bvadd x (_ bv1 32))))"));
        assert!(script.contains("(check-sat)"));
    }

    #[test]
    fn test_vir_signed_bv_negative_and_comparisons() {
        let mut emitter = SmtEmitter::new_signed_bv(32);
        emitter.declare_const("x", "(_ BitVec 32)");
        let cond = VirExpr::Binary(
            VirBinaryOp::Lt,
            Box::new(VirExpr::Var("x".to_string())),
            Box::new(VirExpr::ConstInt(-1, 0)),
        );
        assert_eq!(emitter.lower_expr(&cond), "(bvslt x (bvneg (_ bv1 32)))");
    }

    #[test]
    fn test_qf_abv_script_emission() {
        let mut emitter = SmtEmitter::new_abv(32);
        emitter.declare_array("m0", 32, 32);
        emitter.declare_array("m1", 32, 32);
        emitter.declare_const("idx", "(_ BitVec 32)");
        emitter.declare_const("val", "(_ BitVec 32)");
        let idx = VirExpr::Var("idx".to_string());
        let val = VirExpr::Var("val".to_string());
        emitter.assert_store("m1", "m0", &idx, &val);
        let sel = emitter.lower_select("m1", &idx);
        emitter.assert_formula(&format!("(distinct {sel} val)"));

        let script = emitter.emit_script();
        assert!(script.contains("(set-logic QF_ABV)"));
        assert!(script.contains("(declare-const m0 (Array (_ BitVec 32) (_ BitVec 32)))"));
        assert!(script.contains("(assert (= m1 (store m0 idx val)))"));
        assert!(script.contains("(assert (distinct (select m1 idx) val))"));
    }

    #[test]
    fn test_qf_abv_z3_read_after_write_unsat() {
        use crate::python::solver::SolverVerdict;
        use crate::vir::portfolio::{discover_portfolio_solvers, solve_with_backend, SolverBackendKind};

        let solvers = discover_portfolio_solvers();
        let Some(z3) = solvers.iter().find(|s| s.kind == SolverBackendKind::Z3) else {
            return;
        };

        let mut emitter = SmtEmitter::new_abv(32);
        emitter.declare_array("m0", 32, 32);
        emitter.declare_array("m1", 32, 32);
        emitter.declare_const("idx", "(_ BitVec 32)");
        emitter.declare_const("val", "(_ BitVec 32)");
        let idx = VirExpr::Var("idx".to_string());
        let val = VirExpr::Var("val".to_string());
        emitter.assert_store("m1", "m0", &idx, &val);
        let sel = emitter.lower_select("m1", &idx);
        emitter.assert_formula(&format!("(distinct {sel} val)"));

        let script = emitter.emit_script();
        let verdict = solve_with_backend(&script, z3, 5000);
        assert!(matches!(verdict, SolverVerdict::Pass));
    }
}
