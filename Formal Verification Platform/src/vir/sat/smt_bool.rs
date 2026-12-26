//! Sound SMT-LIB2 Boolean-to-CNF Tseitin translator for in-process solving.
//!
//! Lowers pure Boolean SMT-LIB2 queries (`Bool` constants/vars with `not`,
//! `and`, `or`, `xor`, `=>`, `=`, `distinct`, `ite`) into a [`CnfFormula`],
//! solves them in-process via [`CdclSolver::new`] (with RUP proof verification
//! on UNSAT and mandatory model verification on SAT), and returns `None` for
//! any query containing non-Boolean sorts or unsupported constructs so the
//! caller cleanly falls back to Z3 / CVC5 / Bitwuzla.

use std::collections::HashMap;
use std::sync::{atomic::AtomicBool, Arc};

use super::{cdcl::CdclSolver, cnf::CnfFormula, SolveStatus};

#[derive(Debug, Clone)]
enum SExpr<'a> {
    Atom(&'a str),
    List(Vec<SExpr<'a>>),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum BoolSmtResult {
    /// Independently RUP-verified UNSAT.
    Unsat,
    /// Model-verified SAT mapping declared variable names to `"true"` / `"false"`.
    Sat(HashMap<String, String>),
}

/// Attempt to solve a pure Boolean SMT-LIB2 script in-process.
/// Returns `None` if any construct is outside pure propositional logic or if
/// the solver cannot verify its own result.
pub fn try_solve_bool_smt(smt2: &str) -> Option<BoolSmtResult> {
    let exprs = parse_sexprs(smt2)?;
    let mut builder = TseitinBuilder::default();
    let mut asserts: Vec<SExpr<'_>> = Vec::new();
    let mut saw_check_sat = false;

    for ex in &exprs {
        let SExpr::List(items) = ex else {
            return None;
        };
        let Some(SExpr::Atom(head)) = items.first() else {
            return None;
        };
        match *head {
            "declare-const" => {
                let (Some(SExpr::Atom(name)), Some(SExpr::Atom("Bool"))) =
                    (items.get(1), items.get(2))
                else {
                    return None;
                };
                if items.len() != 3 {
                    return None;
                }
                builder.declare_var(name);
            }
            "declare-fun" => {
                let (Some(SExpr::Atom(name)), Some(SExpr::List(args)), Some(SExpr::Atom("Bool"))) =
                    (items.get(1), items.get(2), items.get(3))
                else {
                    return None;
                };
                if !args.is_empty() || items.len() != 4 {
                    return None;
                }
                builder.declare_var(name);
            }
            "assert" => {
                if items.len() != 2 {
                    return None;
                }
                asserts.push(items[1].clone());
            }
            "check-sat" => saw_check_sat = true,
            "get-model" | "set-logic" | "set-option" | "set-info" | "exit" => {}
            _ => return None,
        }
    }

    if !saw_check_sat && asserts.is_empty() {
        return None;
    }

    for a in &asserts {
        let lit = builder.encode(a)?;
        builder.clauses.push(vec![lit]);
    }

    let formula = CnfFormula::new(builder.next_var as usize, builder.clauses);
    let mut solver = CdclSolver::new();
    let res = solver.solve(&formula, Arc::new(AtomicBool::new(false)));
    if !res.verified {
        return None;
    }
    match res.status {
        SolveStatus::Unsat => Some(BoolSmtResult::Unsat),
        SolveStatus::Sat(assign) => {
            let mut model = HashMap::new();
            for (name, var_id) in builder.vars {
                let val = assign.get((var_id - 1) as usize).copied().unwrap_or(false);
                model.insert(name, if val { "true" } else { "false" }.to_string());
            }
            Some(BoolSmtResult::Sat(model))
        }
        SolveStatus::Cancelled => None,
    }
}

#[derive(Default)]
struct TseitinBuilder {
    next_var: i32,
    vars: HashMap<String, i32>,
    clauses: Vec<Vec<i32>>,
    true_lit: Option<i32>,
}

impl TseitinBuilder {
    fn fresh(&mut self) -> i32 {
        self.next_var += 1;
        self.next_var
    }

    fn declare_var(&mut self, name: &str) -> i32 {
        if let Some(&v) = self.vars.get(name) {
            return v;
        }
        let v = self.fresh();
        self.vars.insert(name.to_string(), v);
        v
    }

    fn const_true(&mut self) -> i32 {
        if let Some(t) = self.true_lit {
            return t;
        }
        let t = self.fresh();
        self.clauses.push(vec![t]);
        self.true_lit = Some(t);
        t
    }

    fn encode(&mut self, ex: &SExpr<'_>) -> Option<i32> {
        match ex {
            SExpr::Atom("true") => Some(self.const_true()),
            SExpr::Atom("false") => Some(-self.const_true()),
            SExpr::Atom(name) => self.vars.get(*name).copied(),
            SExpr::List(items) => {
                let SExpr::Atom(op) = items.first()? else {
                    return None;
                };
                match *op {
                    "not" if items.len() == 2 => Some(-self.encode(&items[1])?),
                    "and" => {
                        let args: Vec<i32> = items[1..]
                            .iter()
                            .map(|a| self.encode(a))
                            .collect::<Option<_>>()?;
                        if args.is_empty() {
                            return Some(self.const_true());
                        }
                        if args.len() == 1 {
                            return Some(args[0]);
                        }
                        let g = self.fresh();
                        for &a in &args {
                            self.clauses.push(vec![-g, a]);
                        }
                        let mut big = Vec::with_capacity(args.len() + 1);
                        big.push(g);
                        for &a in &args {
                            big.push(-a);
                        }
                        self.clauses.push(big);
                        Some(g)
                    }
                    "or" => {
                        let args: Vec<i32> = items[1..]
                            .iter()
                            .map(|a| self.encode(a))
                            .collect::<Option<_>>()?;
                        if args.is_empty() {
                            return Some(-self.const_true());
                        }
                        if args.len() == 1 {
                            return Some(args[0]);
                        }
                        let g = self.fresh();
                        for &a in &args {
                            self.clauses.push(vec![g, -a]);
                        }
                        let mut big = Vec::with_capacity(args.len() + 1);
                        big.push(-g);
                        big.extend(args);
                        self.clauses.push(big);
                        Some(g)
                    }
                    "=>" if items.len() == 3 => {
                        let a = self.encode(&items[1])?;
                        let b = self.encode(&items[2])?;
                        let g = self.fresh();
                        // g <-> (!a | b)
                        self.clauses.push(vec![-g, -a, b]);
                        self.clauses.push(vec![g, a]);
                        self.clauses.push(vec![g, -b]);
                        Some(g)
                    }
                    "=" if items.len() == 3 => {
                        let a = self.encode(&items[1])?;
                        let b = self.encode(&items[2])?;
                        let g = self.fresh();
                        // g <-> (a <-> b)
                        self.clauses.push(vec![-g, -a, b]);
                        self.clauses.push(vec![-g, a, -b]);
                        self.clauses.push(vec![g, a, b]);
                        self.clauses.push(vec![g, -a, -b]);
                        Some(g)
                    }
                    "xor" | "distinct" if items.len() == 3 => {
                        let a = self.encode(&items[1])?;
                        let b = self.encode(&items[2])?;
                        let g = self.fresh();
                        // g <-> (a xor b)
                        self.clauses.push(vec![-g, -a, -b]);
                        self.clauses.push(vec![-g, a, b]);
                        self.clauses.push(vec![g, -a, b]);
                        self.clauses.push(vec![g, a, -b]);
                        Some(g)
                    }
                    "ite" if items.len() == 4 => {
                        let c = self.encode(&items[1])?;
                        let t = self.encode(&items[2])?;
                        let e = self.encode(&items[3])?;
                        let g = self.fresh();
                        self.clauses.push(vec![-g, -c, t]);
                        self.clauses.push(vec![-g, c, e]);
                        self.clauses.push(vec![g, -c, -t]);
                        self.clauses.push(vec![g, c, -e]);
                        Some(g)
                    }
                    _ => None,
                }
            }
        }
    }
}

fn parse_sexprs(input: &str) -> Option<Vec<SExpr<'_>>> {
    let bytes = input.as_bytes();
    let mut i = 0usize;
    let mut out = Vec::new();
    while i < bytes.len() {
        skip_ws_and_comments(bytes, &mut i);
        if i >= bytes.len() {
            break;
        }
        out.push(parse_one(input, bytes, &mut i)?);
    }
    Some(out)
}

fn skip_ws_and_comments(bytes: &[u8], i: &mut usize) {
    while *i < bytes.len() {
        match bytes[*i] {
            b' ' | b'\t' | b'\r' | b'\n' => *i += 1,
            b';' => {
                while *i < bytes.len() && bytes[*i] != b'\n' {
                    *i += 1;
                }
            }
            _ => break,
        }
    }
}

fn parse_one<'a>(input: &'a str, bytes: &[u8], i: &mut usize) -> Option<SExpr<'a>> {
    skip_ws_and_comments(bytes, i);
    if *i >= bytes.len() {
        return None;
    }
    if bytes[*i] == b'(' {
        *i += 1;
        let mut items = Vec::new();
        loop {
            skip_ws_and_comments(bytes, i);
            if *i >= bytes.len() {
                return None;
            }
            if bytes[*i] == b')' {
                *i += 1;
                return Some(SExpr::List(items));
            }
            items.push(parse_one(input, bytes, i)?);
        }
    }
    if bytes[*i] == b')' {
        return None;
    }
    let start = *i;
    while *i < bytes.len() && !matches!(bytes[*i], b' ' | b'\t' | b'\r' | b'\n' | b'(' | b')' | b';')
    {
        *i += 1;
    }
    Some(SExpr::Atom(&input[start..*i]))
}
