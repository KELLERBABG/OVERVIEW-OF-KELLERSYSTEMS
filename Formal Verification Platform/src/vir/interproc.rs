//! Interprocedural VIR Summaries and Bounded Call Inlining.
//!
//! Computes function-level return intervals, non-zero guarantees, and boolean
//! guard predicates over `VirFunction` CFGs, and supports bounded inlining of
//! pure helper functions across call boundaries without external dependencies.

use crate::vir::ast::{
    VirBasicBlock, VirBinaryOp, VirExpr, VirFunction, VirStatement, VirTerminator, VirUnaryOp,
};
use std::collections::{HashMap, HashSet};

const UNBOUNDED_MIN: i128 = -1_000_000_000;
const UNBOUNDED_MAX: i128 = 1_000_000_000;

/// Closed integer interval for VIR summary propagation.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct VirInterval {
    pub min: i128,
    pub max: i128,
}

impl VirInterval {
    pub fn point(val: i128) -> Self {
        Self { min: val, max: val }
    }

    pub fn new(min: i128, max: i128) -> Self {
        Self { min, max }
    }

    pub fn unknown() -> Self {
        Self {
            min: UNBOUNDED_MIN,
            max: UNBOUNDED_MAX,
        }
    }

    pub fn is_bounded(&self) -> bool {
        self.min > UNBOUNDED_MIN || self.max < UNBOUNDED_MAX
    }

    pub fn contains_zero(&self) -> bool {
        self.min <= 0 && self.max >= 0
    }

    pub fn union(&self, other: &Self) -> Self {
        Self {
            min: self.min.min(other.min),
            max: self.max.max(other.max),
        }
    }

    fn add(&self, other: &Self) -> Self {
        if !self.is_bounded() || !other.is_bounded() {
            return Self::unknown();
        }
        Self {
            min: self.min.saturating_add(other.min).max(UNBOUNDED_MIN),
            max: self.max.saturating_add(other.max).min(UNBOUNDED_MAX),
        }
    }

    fn sub(&self, other: &Self) -> Self {
        if !self.is_bounded() || !other.is_bounded() {
            return Self::unknown();
        }
        Self {
            min: self.min.saturating_sub(other.max).max(UNBOUNDED_MIN),
            max: self.max.saturating_sub(other.min).min(UNBOUNDED_MAX),
        }
    }
}

/// Extracted interprocedural summary for a single `VirFunction`.
#[derive(Debug, Clone)]
pub struct FunctionSummary {
    pub name: String,
    pub params: Vec<String>,
    pub return_interval: Option<VirInterval>,
    pub non_zero_return: bool,
    /// Facts guaranteed about parameter `param_idx` when `name(...)` evaluates truthy.
    pub guard_constraints: Vec<(usize, VirInterval, bool)>,
    /// Parameter indices freed by this function (ownership release).
    pub frees_params: Vec<usize>,
    /// `(param_idx, field_name)` pairs freed by this function (e.g. `free(b->data)`).
    pub frees_param_fields: Vec<(usize, String)>,
    /// `Some(Some(ext))` if returning a fresh heap allocation of fixed extent, `Some(None)` if dynamic.
    pub returns_alloc_extent: Option<Option<usize>>,
    /// Parameter index supplying the allocation size if returning `malloc(param)`.
    pub returns_alloc_param: Option<usize>,
    /// `(param_idx, field_name, written_interval)` for writes like `b->len = 4`.
    pub field_writes: Vec<(usize, String, Option<VirInterval>)>,
    /// `(param_idx, field_name, fixed_extent, param_extent_idx)` for `b->data = malloc(...)`.
    pub allocs_param_fields: Vec<(usize, String, Option<usize>, Option<usize>)>,
}

/// Collection of function summaries computed over a module or translation unit.
#[derive(Debug, Clone, Default)]
pub struct ProgramSummaries {
    pub summaries: HashMap<String, FunctionSummary>,
}

impl ProgramSummaries {
    pub fn get(&self, name: &str) -> Option<&FunctionSummary> {
        self.summaries.get(name)
    }

    /// Computes bottom-up summaries (2 fixed-point passes for intra-file callees).
    pub fn from_functions(funcs: &[VirFunction]) -> Self {
        let mut out = Self::default();
        for _pass in 0..2 {
            let prev = out.clone();
            for func in funcs {
                let summary = summarize_function(func, &prev);
                out.summaries.insert(func.name.clone(), summary);
            }
        }
        out
    }
}

#[derive(Debug, Clone, Default)]
struct AbsState {
    intervals: HashMap<String, VirInterval>,
    non_zero: HashSet<String>,
}

impl AbsState {
    fn get(&self, name: &str) -> VirInterval {
        self.intervals
            .get(name)
            .cloned()
            .unwrap_or_else(VirInterval::unknown)
    }

    fn set(&mut self, name: &str, iv: VirInterval) {
        if iv.contains_zero() {
            self.non_zero.remove(name);
        } else {
            self.non_zero.insert(name.to_string());
        }
        self.intervals.insert(name.to_string(), iv);
    }

    fn merge(&mut self, other: &Self) {
        let keys: Vec<String> = self
            .intervals
            .keys()
            .chain(other.intervals.keys())
            .cloned()
            .collect();
        for k in keys {
            let a = self.get(&k);
            let b = other.get(&k);
            self.intervals.insert(k, a.union(&b));
        }
        self.non_zero.retain(|k| other.non_zero.contains(k));
    }
}

fn summarize_function(func: &VirFunction, known: &ProgramSummaries) -> FunctionSummary {
    let block_map: HashMap<&str, &VirBasicBlock> = func
        .blocks
        .iter()
        .map(|b| (b.label.as_str(), b))
        .collect();

    let mut in_states: HashMap<String, AbsState> = HashMap::new();
    let mut ret_iv: Option<VirInterval> = None;
    let mut all_ret_nonzero = true;
    let mut saw_value_return = false;
    let mut guard_constraints: Vec<(usize, VirInterval, bool)> = Vec::new();

    if let Some(entry) = func.blocks.first() {
        in_states.insert(entry.label.clone(), AbsState::default());
    }

    let mut visited_order: Vec<String> = func.blocks.iter().map(|b| b.label.clone()).collect();
    if visited_order.is_empty() {
        visited_order.push("entry".to_string());
    }

    for label in &visited_order {
        let Some(block) = block_map.get(label.as_str()) else {
            continue;
        };
        let Some(mut state) = in_states.get(label).cloned() else {
            continue;
        };

        for stmt in &block.statements {
            if let VirStatement::Assign(var, expr) = stmt {
                let iv = eval_vir_interval(expr, &state, known);
                let nz = is_expr_nonzero(expr, &state, known);
                state.set(var, iv);
                if nz {
                    state.non_zero.insert(var.clone());
                }
            }
        }

        match &block.terminator {
            VirTerminator::Goto(target) => {
                in_states
                    .entry(target.clone())
                    .and_modify(|s| s.merge(&state))
                    .or_insert(state);
            }
            VirTerminator::Branch {
                guard,
                then_block,
                else_block,
            } => {
                let mut then_st = state.clone();
                refine_vir_guard(guard, &mut then_st, true, known);
                let mut else_st = state;
                refine_vir_guard(guard, &mut else_st, false, known);

                // Detect `if (guard_on_param) return 1;` pattern for boolean predicates
                if let Some(tb) = block_map.get(then_block.as_str()) {
                    if let VirTerminator::Return(Some(VirExpr::ConstInt(1, _))) = tb.terminator {
                        extract_param_guards(guard, &func.params, &mut guard_constraints);
                    }
                }

                in_states
                    .entry(then_block.clone())
                    .and_modify(|s| s.merge(&then_st))
                    .or_insert(then_st);
                in_states
                    .entry(else_block.clone())
                    .and_modify(|s| s.merge(&else_st))
                    .or_insert(else_st);
            }
            VirTerminator::Return(Some(expr)) => {
                saw_value_return = true;
                let iv = eval_vir_interval(expr, &state, known);
                let nz = is_expr_nonzero(expr, &state, known);
                if !nz {
                    all_ret_nonzero = false;
                }
                ret_iv = Some(match ret_iv {
                    Some(prev) => prev.union(&iv),
                    None => iv,
                });
                if matches!(
                    expr,
                    VirExpr::Binary(
                        VirBinaryOp::And
                            | VirBinaryOp::Lt
                            | VirBinaryOp::Le
                            | VirBinaryOp::Gt
                            | VirBinaryOp::Ge
                            | VirBinaryOp::Ne,
                        _,
                        _
                    )
                ) {
                    extract_param_guards(expr, &func.params, &mut guard_constraints);
                }
            }
            VirTerminator::Return(None) | VirTerminator::Unreachable => {}
        }
    }

    let return_interval = ret_iv.filter(|iv| iv.is_bounded());
    let non_zero_return = saw_value_return && all_ret_nonzero;

    FunctionSummary {
        name: func.name.clone(),
        params: func.params.iter().map(|p| p.name.clone()).collect(),
        return_interval,
        non_zero_return,
        guard_constraints,
        frees_params: Vec::new(),
        frees_param_fields: Vec::new(),
        returns_alloc_extent: None,
        returns_alloc_param: None,
        field_writes: Vec::new(),
        allocs_param_fields: Vec::new(),
    }
}

fn eval_vir_interval(
    expr: &VirExpr,
    state: &AbsState,
    known: &ProgramSummaries,
) -> VirInterval {
    match expr {
        VirExpr::ConstInt(v, _) => VirInterval::point(*v),
        VirExpr::ConstBool(b) => VirInterval::point(if *b { 1 } else { 0 }),
        VirExpr::Var(name) => state.get(name),
        VirExpr::Unary(VirUnaryOp::Neg, inner) => {
            let iv = eval_vir_interval(inner, state, known);
            if !iv.is_bounded() {
                VirInterval::unknown()
            } else {
                VirInterval::new((-iv.max).max(UNBOUNDED_MIN), (-iv.min).min(UNBOUNDED_MAX))
            }
        }
        VirExpr::Binary(op, l, r) => {
            let li = eval_vir_interval(l, state, known);
            let ri = eval_vir_interval(r, state, known);
            match op {
                VirBinaryOp::Add => li.add(&ri),
                VirBinaryOp::Sub => li.sub(&ri),
                VirBinaryOp::BitAnd => {
                    if ri.min >= 0 && ri.max <= 65536 {
                        VirInterval::new(0, ri.max)
                    } else {
                        VirInterval::unknown()
                    }
                }
                _ => VirInterval::unknown(),
            }
        }
        VirExpr::Ite(_, t, e) => {
            eval_vir_interval(t, state, known).union(&eval_vir_interval(e, state, known))
        }
        VirExpr::Call { target, .. } => known
            .get(target)
            .and_then(|s| s.return_interval)
            .unwrap_or_else(VirInterval::unknown),
        _ => VirInterval::unknown(),
    }
}

fn is_expr_nonzero(expr: &VirExpr, state: &AbsState, known: &ProgramSummaries) -> bool {
    match expr {
        VirExpr::ConstInt(v, _) => *v != 0,
        VirExpr::Var(name) => state.non_zero.contains(name) || !state.get(name).contains_zero(),
        VirExpr::Call { target, .. } => {
            known.get(target).is_some_and(|s| s.non_zero_return)
        }
        _ => !eval_vir_interval(expr, state, known).contains_zero(),
    }
}

fn refine_vir_guard(expr: &VirExpr, state: &mut AbsState, is_true: bool, known: &ProgramSummaries) {
    match expr {
        VirExpr::Binary(VirBinaryOp::And, l, r) if is_true => {
            refine_vir_guard(l, state, true, known);
            refine_vir_guard(r, state, true, known);
        }
        VirExpr::Binary(VirBinaryOp::Or, l, r) if !is_true => {
            refine_vir_guard(l, state, false, known);
            refine_vir_guard(r, state, false, known);
        }
        VirExpr::Unary(VirUnaryOp::Not, inner) => refine_vir_guard(inner, state, !is_true, known),
        VirExpr::Binary(op, l, r) => {
            let (name, val, eff_op) = match (l.as_ref(), r.as_ref()) {
                (VirExpr::Var(n), _) => {
                    let ri = eval_vir_interval(r, state, known);
                    (n.as_str(), ri, op.clone())
                }
                (_, VirExpr::Var(n)) => {
                    let li = eval_vir_interval(l, state, known);
                    let flipped = match op {
                        VirBinaryOp::Lt => VirBinaryOp::Gt,
                        VirBinaryOp::Le => VirBinaryOp::Ge,
                        VirBinaryOp::Gt => VirBinaryOp::Lt,
                        VirBinaryOp::Ge => VirBinaryOp::Le,
                        other => other.clone(),
                    };
                    (n.as_str(), li, flipped)
                }
                _ => return,
            };

            let mut cur = state.get(name);
            let actual_op = if is_true {
                eff_op
            } else {
                match eff_op {
                    VirBinaryOp::Lt => VirBinaryOp::Ge,
                    VirBinaryOp::Le => VirBinaryOp::Gt,
                    VirBinaryOp::Gt => VirBinaryOp::Le,
                    VirBinaryOp::Ge => VirBinaryOp::Lt,
                    VirBinaryOp::Eq => VirBinaryOp::Ne,
                    VirBinaryOp::Ne => VirBinaryOp::Eq,
                    other => other,
                }
            };
            match actual_op {
                VirBinaryOp::Lt => cur.max = cur.max.min(val.max - 1),
                VirBinaryOp::Le => cur.max = cur.max.min(val.max),
                VirBinaryOp::Gt => cur.min = cur.min.max(val.min + 1),
                VirBinaryOp::Ge => cur.min = cur.min.max(val.min),
                VirBinaryOp::Eq => cur = val,
                VirBinaryOp::Ne if val.min == 0 && val.max == 0 => {
                    state.non_zero.insert(name.to_string());
                }
                _ => {}
            }
            if actual_op != VirBinaryOp::Ne {
                state.set(name, cur);
            }
        }
        _ => {}
    }
}

fn extract_param_guards(
    expr: &VirExpr,
    params: &[crate::vir::ast::VirParam],
    out: &mut Vec<(usize, VirInterval, bool)>,
) {
    let mut temp_state = AbsState::default();
    refine_vir_guard(expr, &mut temp_state, true, &ProgramSummaries::default());
    for (idx, p) in params.iter().enumerate() {
        let iv = temp_state.get(&p.name);
        let nz = temp_state.non_zero.contains(&p.name);
        if iv.is_bounded() || nz {
            out.push((idx, iv, nz));
        }
    }
}

/// Inlines pure single-block helper calls (`Return(Some(expr))`) into `func`
/// up to `max_depth` levels and runs `crate::vir::opt::optimize_function`.
pub fn inline_calls(
    func: &VirFunction,
    callees: &HashMap<String, VirFunction>,
    max_depth: usize,
) -> VirFunction {
    if max_depth == 0 {
        return func.clone();
    }
    let mut cur = func.clone();
    for _ in 0..max_depth {
        let mut changed = false;
        for block in &mut cur.blocks {
            for stmt in &mut block.statements {
                match stmt {
                    VirStatement::Assign(_, expr) | VirStatement::Assert(expr, _) => {
                        let (new_expr, c) = inline_expr(expr, callees);
                        if c {
                            *expr = new_expr;
                            changed = true;
                        }
                    }
                    VirStatement::Store { address, value, .. } => {
                        let (na, ca) = inline_expr(address, callees);
                        let (nv, cv) = inline_expr(value, callees);
                        if ca {
                            *address = na;
                            changed = true;
                        }
                        if cv {
                            *value = nv;
                            changed = true;
                        }
                    }
                    VirStatement::Acquire(_) | VirStatement::Release(_) => {}
                }
            }
            match &mut block.terminator {
                VirTerminator::Branch { guard, .. } => {
                    let (ng, c) = inline_expr(guard, callees);
                    if c {
                        *guard = ng;
                        changed = true;
                    }
                }
                VirTerminator::Return(Some(expr)) => {
                    let (ne, c) = inline_expr(expr, callees);
                    if c {
                        *expr = ne;
                        changed = true;
                    }
                }
                _ => {}
            }
        }
        if !changed {
            break;
        }
    }
    crate::vir::opt::optimize_function(cur)
}

fn inline_expr(expr: &VirExpr, callees: &HashMap<String, VirFunction>) -> (VirExpr, bool) {
    match expr {
        VirExpr::Call { target, args } => {
            if let Some(callee) = callees.get(target) {
                if callee.blocks.len() == 1
                    && callee.blocks[0].statements.is_empty()
                    && callee.params.len() == args.len()
                {
                    if let VirTerminator::Return(Some(ret_expr)) = &callee.blocks[0].terminator {
                        let subst: HashMap<&str, VirExpr> = callee
                            .params
                            .iter()
                            .zip(args.iter())
                            .map(|(p, a)| (p.name.as_str(), a.clone()))
                            .collect();
                        return (subst_expr(ret_expr, &subst), true);
                    }
                }
            }
            let mut changed = false;
            let new_args = args
                .iter()
                .map(|a| {
                    let (na, c) = inline_expr(a, callees);
                    changed |= c;
                    na
                })
                .collect();
            (
                VirExpr::Call {
                    target: target.clone(),
                    args: new_args,
                },
                changed,
            )
        }
        VirExpr::Binary(op, l, r) => {
            let (nl, cl) = inline_expr(l, callees);
            let (nr, cr) = inline_expr(r, callees);
            (VirExpr::Binary(op.clone(), Box::new(nl), Box::new(nr)), cl || cr)
        }
        VirExpr::Unary(op, inner) => {
            let (ni, c) = inline_expr(inner, callees);
            (VirExpr::Unary(op.clone(), Box::new(ni)), c)
        }
        VirExpr::Ite(c, t, e) => {
            let (nc, cc) = inline_expr(c, callees);
            let (nt, ct) = inline_expr(t, callees);
            let (ne, ce) = inline_expr(e, callees);
            (
                VirExpr::Ite(Box::new(nc), Box::new(nt), Box::new(ne)),
                cc || ct || ce,
            )
        }
        _ => (expr.clone(), false),
    }
}

fn subst_expr(expr: &VirExpr, subst: &HashMap<&str, VirExpr>) -> VirExpr {
    match expr {
        VirExpr::Var(name) => subst
            .get(name.as_str())
            .cloned()
            .unwrap_or_else(|| expr.clone()),
        VirExpr::Binary(op, l, r) => VirExpr::Binary(
            op.clone(),
            Box::new(subst_expr(l, subst)),
            Box::new(subst_expr(r, subst)),
        ),
        VirExpr::Unary(op, inner) => VirExpr::Unary(op.clone(), Box::new(subst_expr(inner, subst))),
        VirExpr::Ite(c, t, e) => VirExpr::Ite(
            Box::new(subst_expr(c, subst)),
            Box::new(subst_expr(t, subst)),
            Box::new(subst_expr(e, subst)),
        ),
        VirExpr::Call { target, args } => VirExpr::Call {
            target: target.clone(),
            args: args.iter().map(|a| subst_expr(a, subst)).collect(),
        },
        _ => expr.clone(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::vir::ast::{VirParam, VirType};
    use crate::vir::effect::EffectSet;

    fn make_clamp_fn() -> VirFunction {
        VirFunction {
            name: "clamp_0_4".into(),
            params: vec![VirParam {
                name: "x".into(),
                ty: VirType::Int(32),
            }],
            return_type: VirType::Int(32),
            effects: EffectSet::default(),
            blocks: vec![
                VirBasicBlock {
                    label: "entry".into(),
                    statements: vec![],
                    terminator: VirTerminator::Branch {
                        guard: VirExpr::Binary(
                            VirBinaryOp::Lt,
                            Box::new(VirExpr::Var("x".into())),
                            Box::new(VirExpr::ConstInt(0, 64)),
                        ),
                        then_block: "neg".into(),
                        else_block: "check_hi".into(),
                    },
                },
                VirBasicBlock {
                    label: "neg".into(),
                    statements: vec![],
                    terminator: VirTerminator::Return(Some(VirExpr::ConstInt(0, 64))),
                },
                VirBasicBlock {
                    label: "check_hi".into(),
                    statements: vec![],
                    terminator: VirTerminator::Branch {
                        guard: VirExpr::Binary(
                            VirBinaryOp::Gt,
                            Box::new(VirExpr::Var("x".into())),
                            Box::new(VirExpr::ConstInt(4, 64)),
                        ),
                        then_block: "hi".into(),
                        else_block: "ok".into(),
                    },
                },
                VirBasicBlock {
                    label: "hi".into(),
                    statements: vec![],
                    terminator: VirTerminator::Return(Some(VirExpr::ConstInt(4, 64))),
                },
                VirBasicBlock {
                    label: "ok".into(),
                    statements: vec![],
                    terminator: VirTerminator::Return(Some(VirExpr::Var("x".into()))),
                },
            ],
        }
    }

    #[test]
    fn test_interproc_return_interval_summary() {
        let summaries = ProgramSummaries::from_functions(&[make_clamp_fn()]);
        let clamp = summaries.get("clamp_0_4").expect("summary present");
        assert_eq!(clamp.return_interval, Some(VirInterval::new(0, 4)));
    }

    #[test]
    fn test_interproc_guard_predicate_summary() {
        let guard_fn = VirFunction {
            name: "is_valid_idx".into(),
            params: vec![VirParam {
                name: "i".into(),
                ty: VirType::Int(32),
            }],
            return_type: VirType::Bool,
            effects: EffectSet::default(),
            blocks: vec![VirBasicBlock {
                label: "entry".into(),
                statements: vec![],
                terminator: VirTerminator::Return(Some(VirExpr::Binary(
                    VirBinaryOp::And,
                    Box::new(VirExpr::Binary(
                        VirBinaryOp::Ge,
                        Box::new(VirExpr::Var("i".into())),
                        Box::new(VirExpr::ConstInt(0, 64)),
                    )),
                    Box::new(VirExpr::Binary(
                        VirBinaryOp::Lt,
                        Box::new(VirExpr::Var("i".into())),
                        Box::new(VirExpr::ConstInt(5, 64)),
                    )),
                ))),
            }],
        };
        let summaries = ProgramSummaries::from_functions(&[guard_fn]);
        let s = summaries.get("is_valid_idx").expect("summary present");
        assert_eq!(s.guard_constraints, vec![(0, VirInterval::new(0, 4), false)]);
    }

    #[test]
    fn test_interproc_bounded_inline() {
        let helper = VirFunction {
            name: "mask7".into(),
            params: vec![VirParam {
                name: "x".into(),
                ty: VirType::Int(32),
            }],
            return_type: VirType::Int(32),
            effects: EffectSet::default(),
            blocks: vec![VirBasicBlock {
                label: "entry".into(),
                statements: vec![],
                terminator: VirTerminator::Return(Some(VirExpr::Binary(
                    VirBinaryOp::BitAnd,
                    Box::new(VirExpr::Var("x".into())),
                    Box::new(VirExpr::ConstInt(7, 64)),
                ))),
            }],
        };
        let caller = VirFunction {
            name: "caller".into(),
            params: vec![VirParam {
                name: "a".into(),
                ty: VirType::Int(32),
            }],
            return_type: VirType::Int(32),
            effects: EffectSet::default(),
            blocks: vec![VirBasicBlock {
                label: "entry".into(),
                statements: vec![VirStatement::Assign(
                    "y".into(),
                    VirExpr::Call {
                        target: "mask7".into(),
                        args: vec![VirExpr::Var("a".into())],
                    },
                )],
                terminator: VirTerminator::Return(Some(VirExpr::Var("y".into()))),
            }],
        };
        let mut map = HashMap::new();
        map.insert("mask7".into(), helper);
        let inlined = inline_calls(&caller, &map, 2);
        assert_eq!(
            inlined.blocks[0].statements[0],
            VirStatement::Assign(
                "y".into(),
                VirExpr::Binary(
                    VirBinaryOp::BitAnd,
                    Box::new(VirExpr::Var("a".into())),
                    Box::new(VirExpr::ConstInt(7, 64)),
                )
            )
        );
    }
}
