//! Pure `QF_BV` (Fixed-Width BitVector) translator for Z3 `Int` + `int_to_bv` obligations.
//!
//! `PathState` models Rust integers as unbounded `Int`s with explicit `mod 2^w`,
//! signed-wrap `ite`s, and `int_to_bv` / `ubv_to_int` bridges for bitwise ops.
//! When combined with non-linear arithmetic or loop merges, Z3's `Int` solver
//! frequently returns `Unknown` or exhausts its budget.
//!
//! Lowering those obligations into a wide enough signed two's-complement
//! bitvector (`130` bits for 64-bit obligations, `258` bits when 128-bit
//! magnitudes appear) eliminates all `int_to_bv` / `ubv_to_int` bridges and
//! power-of-2 `mod`s, turning the query into pure decidable `QF_BV`.

use std::collections::HashMap;
use z3::ast::{Ast, Bool, BV};
use z3::{Context, Model, Params, SatResult, Solver};

use crate::constraint::WitnessVar;
use crate::types::Witness;

/// Prepared `QF_BV` solver together with its declared bitvector variables.
pub struct QfBvAttempt<'ctx> {
    pub solver: Solver<'ctx>,
    pub vars: HashMap<String, BV<'ctx>>,
    pub width: u32,
}

#[derive(Clone, Debug)]
enum SExpr<'a> {
    Atom(&'a str),
    List(Vec<SExpr<'a>>),
}

#[derive(Clone)]
enum BvVal<'ctx> {
    Bool(Bool<'ctx>),
    Bv(BV<'ctx>, u32),
}

/// Parse SMT-LIB2 commands and lower into a pure `QF_BV` `z3::Solver`.
/// Returns `None` if any construct cannot be lowered soundly.
pub fn build_qf_bv_solver<'ctx>(
    ctx: &'ctx Context,
    smt2: &str,
    budget_ms: Option<u64>,
) -> Option<QfBvAttempt<'ctx>> {
    let exprs = parse_sexprs(smt2)?;
    let width = choose_bitwidth(&exprs);

    let solver = Solver::new(ctx);
    if let Some(ms) = budget_ms {
        let mut params = Params::new(ctx);
        params.set_u32("timeout", ms.min(u32::MAX as u64) as u32);
        solver.set_params(&params);
    }

    let mut vars: HashMap<String, BV<'ctx>> = HashMap::new();
    let mut env: HashMap<String, BvVal<'ctx>> = HashMap::new();

    for ex in &exprs {
        let SExpr::List(items) = ex else {
            continue;
        };
        let Some(SExpr::Atom(head)) = items.first() else {
            continue;
        };
        match *head {
            "declare-fun" => {
                let Some(SExpr::Atom(name)) = items.get(1) else {
                    return None;
                };
                // Only nullary Int declarations are supported.
                let Some(SExpr::List(args)) = items.get(2) else {
                    return None;
                };
                if !args.is_empty() {
                    return None;
                }
                let Some(SExpr::Atom("Int")) = items.get(3) else {
                    return None;
                };
                let bv = BV::new_const(ctx, *name, width);
                vars.insert((*name).to_string(), bv.clone());
                env.insert((*name).to_string(), BvVal::Bv(bv, width));
            }
            "assert" => {
                let body = items.get(1)?;
                let BvVal::Bool(b) = lower_expr(ctx, body, &env, width)? else {
                    return None;
                };
                solver.assert(&b);
            }
            "check-sat" | "set-logic" | "set-option" | "set-info" => {}
            _ => return None,
        }
    }

    Some(QfBvAttempt {
        solver,
        vars,
        width,
    })
}

/// Extract concrete decimal witness values from a `QF_BV` `SAT` model.
pub fn extract_bv_witness<'ctx>(
    attempt: &QfBvAttempt<'ctx>,
    model: &Model<'ctx>,
    witness_vars: &[WitnessVar],
) -> Vec<Witness> {
    let mut out = Vec::new();
    for var in witness_vars {
        let Some(bv) = attempt.vars.get(&var.symbol) else {
            continue;
        };
        let Some(evaluated) = model.eval(bv, true) else {
            continue;
        };
        let Some(val) = parse_bv_model_value(&evaluated.to_string(), attempt.width) else {
            continue;
        };
        let rendered = if var.is_bool {
            match val {
                0 => "false".to_string(),
                _ => "true".to_string(),
            }
        } else {
            val.to_string()
        };
        out.push(Witness {
            symbol: var.symbol.clone(),
            input: var.input.clone(),
            value: rendered,
        });
    }
    out
}

/// Check whether `witness` is uniquely forced by the `QF_BV` obligation.
pub fn bv_value_is_pinned<'ctx>(
    ctx: &'ctx Context,
    attempt: &QfBvAttempt<'ctx>,
    witness: &Witness,
) -> bool {
    let Some(bv) = attempt.vars.get(&witness.symbol) else {
        return false;
    };
    let val_str = match witness.value.as_str() {
        "true" => "1",
        "false" => "0",
        other => other,
    };
    let Some(lit) = bv_lit_from_str(ctx, val_str, attempt.width) else {
        return false;
    };
    let mut params = Params::new(ctx);
    params.set_u32("timeout", 50);
    attempt.solver.set_params(&params);
    attempt.solver.push();
    attempt.solver.assert(&bv._eq(&lit).not());
    let pinned = matches!(attempt.solver.check(), SatResult::Unsat);
    attempt.solver.pop(1);
    pinned
}

fn choose_bitwidth(exprs: &[SExpr<'_>]) -> u32 {
    fn has_wide_literal(e: &SExpr<'_>) -> bool {
        match e {
            SExpr::Atom(s) => {
                if let Some(n) = parse_i128_atom(s) {
                    n.unsigned_abs() > u64::MAX as u128
                } else {
                    s.parse::<u128>().is_ok_and(|u| u > u64::MAX as u128)
                }
            }
            SExpr::List(items) => items.iter().any(has_wide_literal),
        }
    }
    if exprs.iter().any(has_wide_literal) {
        258
    } else {
        130
    }
}

fn lower_expr<'ctx>(
    ctx: &'ctx Context,
    expr: &SExpr<'_>,
    env: &HashMap<String, BvVal<'ctx>>,
    width: u32,
) -> Option<BvVal<'ctx>> {
    match expr {
        SExpr::Atom(s) => match *s {
            "true" => Some(BvVal::Bool(Bool::from_bool(ctx, true))),
            "false" => Some(BvVal::Bool(Bool::from_bool(ctx, false))),
            _ => {
                if let Some(bv) = bv_lit_from_str(ctx, s, width) {
                    Some(BvVal::Bv(bv, width))
                } else {
                    env.get(*s).cloned()
                }
            }
        },
        SExpr::List(items) => {
            let first = items.first()?;
            if let SExpr::List(op_parts) = first {
                // Indexed operator such as `(_ int_to_bv 64)`.
                if let [SExpr::Atom("_"), SExpr::Atom("int_to_bv"), SExpr::Atom(w_str)] =
                    op_parts.as_slice()
                {
                    let target_w: u32 = w_str.parse().ok()?;
                    if target_w == 0 || target_w > width {
                        return None;
                    }
                    let BvVal::Bv(inner, inner_w) = lower_expr(ctx, items.get(1)?, env, width)?
                    else {
                        return None;
                    };
                    if inner_w != width {
                        return None;
                    }
                    return Some(BvVal::Bv(inner.extract(target_w - 1, 0), target_w));
                }
                return None;
            }
            let SExpr::Atom(head) = first else {
                return None;
            };
            match *head {
                "let" => {
                    let SExpr::List(bindings) = items.get(1)? else {
                        return None;
                    };
                    let mut child_env = env.clone();
                    for b in bindings {
                        let SExpr::List(pair) = b else {
                            return None;
                        };
                        let [SExpr::Atom(name), val_expr] = pair.as_slice() else {
                            return None;
                        };
                        let val = lower_expr(ctx, val_expr, env, width)?;
                        child_env.insert((*name).to_string(), val);
                    }
                    lower_expr(ctx, items.get(2)?, &child_env, width)
                }
                "and" => {
                    let mut args = Vec::with_capacity(items.len().saturating_sub(1));
                    for item in &items[1..] {
                        let BvVal::Bool(b) = lower_expr(ctx, item, env, width)? else {
                            return None;
                        };
                        args.push(b);
                    }
                    let refs: Vec<&Bool<'ctx>> = args.iter().collect();
                    Some(BvVal::Bool(Bool::and(ctx, &refs)))
                }
                "or" => {
                    let mut args = Vec::with_capacity(items.len().saturating_sub(1));
                    for item in &items[1..] {
                        let BvVal::Bool(b) = lower_expr(ctx, item, env, width)? else {
                            return None;
                        };
                        args.push(b);
                    }
                    let refs: Vec<&Bool<'ctx>> = args.iter().collect();
                    Some(BvVal::Bool(Bool::or(ctx, &refs)))
                }
                "not" => {
                    let BvVal::Bool(b) = lower_expr(ctx, items.get(1)?, env, width)? else {
                        return None;
                    };
                    Some(BvVal::Bool(b.not()))
                }
                "=>" => {
                    let BvVal::Bool(a) = lower_expr(ctx, items.get(1)?, env, width)? else {
                        return None;
                    };
                    let BvVal::Bool(b) = lower_expr(ctx, items.get(2)?, env, width)? else {
                        return None;
                    };
                    Some(BvVal::Bool(a.implies(&b)))
                }
                "=" => {
                    let lhs = lower_expr(ctx, items.get(1)?, env, width)?;
                    let rhs = lower_expr(ctx, items.get(2)?, env, width)?;
                    match (lhs, rhs) {
                        (BvVal::Bool(a), BvVal::Bool(b)) => Some(BvVal::Bool(a._eq(&b))),
                        (BvVal::Bv(a, wa), BvVal::Bv(b, wb)) if wa == wb => {
                            Some(BvVal::Bool(a._eq(&b)))
                        }
                        _ => None,
                    }
                }
                "ite" => {
                    let BvVal::Bool(cond) = lower_expr(ctx, items.get(1)?, env, width)? else {
                        return None;
                    };
                    let t_val = lower_expr(ctx, items.get(2)?, env, width)?;
                    let e_val = lower_expr(ctx, items.get(3)?, env, width)?;
                    match (t_val, e_val) {
                        (BvVal::Bool(t), BvVal::Bool(e)) => Some(BvVal::Bool(cond.ite(&t, &e))),
                        (BvVal::Bv(t, wt), BvVal::Bv(e, we)) if wt == we => {
                            Some(BvVal::Bv(cond.ite(&t, &e), wt))
                        }
                        _ => None,
                    }
                }
                "<" | "<=" | ">" | ">=" => {
                    let BvVal::Bv(a, wa) = lower_expr(ctx, items.get(1)?, env, width)? else {
                        return None;
                    };
                    let BvVal::Bv(b, wb) = lower_expr(ctx, items.get(2)?, env, width)? else {
                        return None;
                    };
                    if wa != width || wb != width {
                        return None;
                    }
                    let res = match *head {
                        "<" => a.bvslt(&b),
                        "<=" => a.bvsle(&b),
                        ">" => a.bvsgt(&b),
                        _ => a.bvsge(&b),
                    };
                    Some(BvVal::Bool(res))
                }
                "+" => fold_bv_nary(ctx, &items[1..], env, width, |acc, x| acc.bvadd(x)),
                "*" => fold_bv_nary(ctx, &items[1..], env, width, |acc, x| acc.bvmul(x)),
                "-" => {
                    if items.len() == 2 {
                        let BvVal::Bv(a, w) = lower_expr(ctx, items.get(1)?, env, width)? else {
                            return None;
                        };
                        if w != width {
                            return None;
                        }
                        Some(BvVal::Bv(a.bvneg(), width))
                    } else {
                        fold_bv_nary(ctx, &items[1..], env, width, |acc, x| acc.bvsub(x))
                    }
                }
                "mod" => {
                    let BvVal::Bv(a, w) = lower_expr(ctx, items.get(1)?, env, width)? else {
                        return None;
                    };
                    if w != width {
                        return None;
                    }
                    let SExpr::Atom(m_str) = items.get(2)? else {
                        return None;
                    };
                    if let Some(k) = pow2_exp(m_str, width) {
                        if k == 0 {
                            return Some(BvVal::Bv(BV::from_i64(ctx, 0, width), width));
                        }
                        let low = a.extract(k - 1, 0);
                        return Some(BvVal::Bv(low.zero_ext(width - k), width));
                    }
                    let m_lit = positive_bv_lit(ctx, m_str, width)?;
                    Some(BvVal::Bv(a.bvsmod(&m_lit), width))
                }
                "div" => {
                    let BvVal::Bv(a, w) = lower_expr(ctx, items.get(1)?, env, width)? else {
                        return None;
                    };
                    if w != width {
                        return None;
                    }
                    let SExpr::Atom(m_str) = items.get(2)? else {
                        return None;
                    };
                    if let Some(k) = pow2_exp(m_str, width) {
                        if k == 0 {
                            return Some(BvVal::Bv(a, width));
                        }
                        return Some(BvVal::Bv(a.bvashr(&BV::from_u64(ctx, u64::from(k), width)), width));
                    }
                    let m_lit = positive_bv_lit(ctx, m_str, width)?;
                    let rem = a.bvsmod(&m_lit);
                    Some(BvVal::Bv(a.bvsub(&rem).bvsdiv(&m_lit), width))
                }
                "ubv_to_int" | "sbv_to_int" => {
                    let BvVal::Bv(inner, inner_w) = lower_expr(ctx, items.get(1)?, env, width)?
                    else {
                        return None;
                    };
                    if inner_w > width {
                        return None;
                    }
                    if inner_w == width {
                        Some(BvVal::Bv(inner, width))
                    } else if *head == "ubv_to_int" {
                        Some(BvVal::Bv(inner.zero_ext(width - inner_w), width))
                    } else {
                        Some(BvVal::Bv(inner.sign_ext(width - inner_w), width))
                    }
                }
                "bvnot" => {
                    let BvVal::Bv(a, w) = lower_expr(ctx, items.get(1)?, env, width)? else {
                        return None;
                    };
                    Some(BvVal::Bv(a.bvnot(), w))
                }
                "bvand" | "bvor" | "bvxor" | "bvshl" | "bvlshr" | "bvashr" => {
                    let BvVal::Bv(a, wa) = lower_expr(ctx, items.get(1)?, env, width)? else {
                        return None;
                    };
                    let BvVal::Bv(b, wb) = lower_expr(ctx, items.get(2)?, env, width)? else {
                        return None;
                    };
                    if wa != wb {
                        return None;
                    }
                    let res = match *head {
                        "bvand" => a.bvand(&b),
                        "bvor" => a.bvor(&b),
                        "bvxor" => a.bvxor(&b),
                        "bvshl" => a.bvshl(&b),
                        "bvlshr" => a.bvlshr(&b),
                        _ => a.bvashr(&b),
                    };
                    Some(BvVal::Bv(res, wa))
                }
                _ => None,
            }
        }
    }
}

fn fold_bv_nary<'ctx>(
    ctx: &'ctx Context,
    args: &[SExpr<'_>],
    env: &HashMap<String, BvVal<'ctx>>,
    width: u32,
    f: impl Fn(&BV<'ctx>, &BV<'ctx>) -> BV<'ctx>,
) -> Option<BvVal<'ctx>> {
    let mut iter = args.iter();
    let BvVal::Bv(mut acc, w0) = lower_expr(ctx, iter.next()?, env, width)? else {
        return None;
    };
    if w0 != width {
        return None;
    }
    for item in iter {
        let BvVal::Bv(next, wn) = lower_expr(ctx, item, env, width)? else {
            return None;
        };
        if wn != width {
            return None;
        }
        acc = f(&acc, &next);
    }
    Some(BvVal::Bv(acc, width))
}

fn pow2_exp(s: &str, width: u32) -> Option<u32> {
    if s == "340282366920938463463374607431768211456" {
        return (128 < width).then_some(128);
    }
    let val: u128 = s.parse().ok()?;
    if val.is_power_of_two() {
        let exp = val.trailing_zeros();
        (exp < width).then_some(exp)
    } else {
        None
    }
}

fn parse_i128_atom(s: &str) -> Option<i128> {
    s.parse::<i128>().ok()
}

fn positive_bv_lit<'ctx>(ctx: &'ctx Context, s: &str, width: u32) -> Option<BV<'ctx>> {
    let u: u128 = s.parse().ok()?;
    if u == 0 {
        return None;
    }
    bv_lit_from_u128(ctx, u, width)
}

fn bv_lit_from_str<'ctx>(ctx: &'ctx Context, s: &str, width: u32) -> Option<BV<'ctx>> {
    if let Ok(v) = s.parse::<i128>() {
        if let Ok(small) = i64::try_from(v) {
            return Some(BV::from_i64(ctx, small, width));
        }
        if v >= 0 {
            return bv_lit_from_u128(ctx, v as u128, width);
        }
        let abs = bv_lit_from_u128(ctx, v.unsigned_abs(), width)?;
        return Some(abs.bvneg());
    }
    if let Ok(u) = s.parse::<u128>() {
        return bv_lit_from_u128(ctx, u, width);
    }
    None
}

fn bv_lit_from_u128<'ctx>(ctx: &'ctx Context, u: u128, width: u32) -> Option<BV<'ctx>> {
    if let Ok(small) = u64::try_from(u) {
        return Some(BV::from_u64(ctx, small, width));
    }
    if width <= 128 {
        return None;
    }
    let hi = (u >> 64) as u64;
    let lo = u as u64;
    let hi_bv = BV::from_u64(ctx, hi, width).bvshl(&BV::from_u64(ctx, 64, width));
    let lo_bv = BV::from_u64(ctx, lo, width);
    Some(hi_bv.bvor(&lo_bv).simplify())
}

fn parse_bv_model_value(s: &str, width: u32) -> Option<i128> {
    let trimmed = s.trim();
    if let Some(hex) = trimmed.strip_prefix("#x") {
        let u = u128::from_str_radix(hex, 16).ok()?;
        return Some(sign_extend_u128(u, width));
    }
    if let Some(bin) = trimmed.strip_prefix("#b") {
        // Only the low 128 bits matter for Rust integer witnesses; the sign bit
        // is the leading bit of `bin`.
        let is_neg = bin.len() as u32 == width && bin.starts_with('1');
        let low = if bin.len() > 128 {
            &bin[bin.len() - 128..]
        } else {
            bin
        };
        let u = u128::from_str_radix(low, 2).ok()?;
        return Some(if is_neg { u as i128 } else { u as i128 });
    }
    if let Some(inner) = trimmed.strip_prefix("(_ bv").and_then(|r| r.strip_suffix(')')) {
        let dec = inner.split_whitespace().next()?;
        let u: u128 = dec.parse().ok()?;
        return Some(sign_extend_u128(u, width));
    }
    trimmed.parse::<i128>().ok()
}

fn sign_extend_u128(u: u128, width: u32) -> i128 {
    if width >= 128 {
        u as i128
    } else {
        let shift = 128 - width;
        ((u << shift) as i128) >> shift
    }
}

fn parse_sexprs(input: &str) -> Option<Vec<SExpr<'_>>> {
    let bytes = input.as_bytes();
    let mut i = 0;
    let mut stack: Vec<Vec<SExpr<'_>>> = vec![Vec::new()];

    while i < bytes.len() {
        let b = bytes[i];
        if b.is_ascii_whitespace() {
            i += 1;
            continue;
        }
        if b == b';' {
            while i < bytes.len() && bytes[i] != b'\n' {
                i += 1;
            }
            continue;
        }
        if b == b'(' {
            stack.push(Vec::new());
            i += 1;
            continue;
        }
        if b == b')' {
            let list = stack.pop()?;
            stack.last_mut()?.push(SExpr::List(list));
            i += 1;
            continue;
        }
        if b == b'"' {
            let start = i;
            i += 1;
            while i < bytes.len() {
                if bytes[i] == b'\\' {
                    i += 2;
                } else if bytes[i] == b'"' {
                    i += 1;
                    break;
                } else {
                    i += 1;
                }
            }
            stack.last_mut()?.push(SExpr::Atom(&input[start..i]));
            continue;
        }
        let start = i;
        while i < bytes.len()
            && !bytes[i].is_ascii_whitespace()
            && bytes[i] != b'('
            && bytes[i] != b')'
        {
            i += 1;
        }
        stack.last_mut()?.push(SExpr::Atom(&input[start..i]));
    }
    if stack.len() != 1 {
        return None;
    }
    stack.pop()
}

#[cfg(test)]
mod tests {
    use super::*;
    use z3::Config;

    #[test]
    fn lowers_shiftor_bitwise_obligation_to_unsat() {
        let smt2 = r#"
(declare-fun x () Int)
(declare-fun mask () Int)
(assert (>= x 0))
(assert (<= x 255))
(assert (= mask (ubv_to_int (bvnot ((_ int_to_bv 16) 1)))))
(assert (= (ubv_to_int (bvand ((_ int_to_bv 16) x) ((_ int_to_bv 16) mask))) x))
(assert (> (mod x 2) 0))
(check-sat)
"#;
        let cfg = Config::new();
        let ctx = Context::new(&cfg);
        let attempt = build_qf_bv_solver(&ctx, smt2, Some(2000)).expect("must lower");
        assert_eq!(attempt.solver.check(), SatResult::Unsat);
    }

    #[test]
    fn lowers_euclidean_div_mod_and_extracts_sat_witness() {
        let smt2 = r#"
(declare-fun x () Int)
(assert (>= x -10))
(assert (<= x 10))
(assert (= (div x 3) -2))
(assert (= (mod x 3) 2))
(check-sat)
"#;
        let cfg = Config::new();
        let ctx = Context::new(&cfg);
        let attempt = build_qf_bv_solver(&ctx, smt2, Some(2000)).expect("must lower");
        assert_eq!(attempt.solver.check(), SatResult::Sat);
        let model = attempt.solver.get_model().expect("sat model");
        let w = extract_bv_witness(
            &attempt,
            &model,
            &[WitnessVar {
                symbol: "x".to_string(),
                input: "x".to_string(),
                is_bool: false,
            }],
        );
        assert_eq!(w.len(), 1);
        assert_eq!(w[0].value, "-4");
    }
}
