#![allow(dead_code, unused_variables, unused_imports, private_interfaces)]

use crate::go::ast::*;
use crate::go::{Diagnostic, DiagCategory, Severity};
use crate::python::solver::{sanitize_ident, SolverVerdict};
use crate::vir::ast::{
    DiagnosticKind, VirBasicBlock, VirBinaryOp, VirExpr, VirFunction, VirParam, VirStatement,
    VirTerminator, VirType, VirUnaryOp,
};
use crate::vir::effect::{Effect, EffectSet};
use std::collections::{HashMap, HashSet};

const INTERVAL_MIN: i64 = -1_000_000_000;
const INTERVAL_MAX: i64 = 1_000_000_000;

/// Result of lowering a Go AST into verification conditions.
#[derive(Debug, Clone)]
pub struct LowerResult {
    pub diagnostics: Vec<Diagnostic>,
    pub goroutine_count: usize,
    pub channel_count: usize,
    pub functions_lowered: usize,
    pub obligations_total: usize,
    pub obligations_proved_safe: usize,
}

/// Lower a Go AST and produce concurrency/memory-safety diagnostics.
pub fn lower(pkg: &Package) -> LowerResult {
    let mut vir_funcs = Vec::with_capacity(pkg.functions.len());
    let mut func_has_receiver = HashMap::new();
    let mut name_counts: HashMap<String, usize> = HashMap::new();
    for func in &pkg.functions {
        *name_counts.entry(func.name.clone()).or_insert(0) += 1;
        func_has_receiver.insert(func.name.clone(), func.receiver.is_some());
        vir_funcs.push(lower_to_vir_function(func));
    }
    let mut summaries = crate::vir::interproc::ProgramSummaries::from_functions(&vir_funcs);
    let mut nonzero_guard_params: HashMap<String, Vec<usize>> = HashMap::new();
    enrich_go_summaries(&vir_funcs, &mut summaries, &mut nonzero_guard_params);
    for (name, count) in &name_counts {
        if *count > 1 {
            summaries.summaries.remove(name);
            nonzero_guard_params.remove(name);
        }
    }

    let mut analyzer = Analyzer::with_summaries(summaries, func_has_receiver, nonzero_guard_params);
    for (name, len) in &pkg.globals {
        analyzer.globals.insert(name.clone(), *len);
    }
    for func in &pkg.functions {
        analyzer.analyze_function(func);
    }
    LowerResult {
        diagnostics: analyzer.diagnostics,
        goroutine_count: analyzer.goroutine_count,
        channel_count: analyzer.channel_count,
        functions_lowered: pkg.functions.len(),
        obligations_total: analyzer.obligations_total,
        obligations_proved_safe: analyzer.obligations_proved_safe,
    }
}

fn enrich_go_summaries(
    funcs: &[VirFunction],
    summaries: &mut crate::vir::interproc::ProgramSummaries,
    nonzero_guard_params: &mut HashMap<String, Vec<usize>>,
) {
    for func in funcs {
        let has_true_return = func.blocks.iter().any(|b| {
            matches!(
                b.terminator,
                VirTerminator::Return(Some(VirExpr::ConstInt(1, _)))
                    | VirTerminator::Return(Some(VirExpr::ConstBool(true)))
            )
        });
        for b in &func.blocks {
            match &b.terminator {
                VirTerminator::Return(Some(expr)) => {
                    collect_vir_nonzero_param_guards(expr, &func.params, nonzero_guard_params.entry(func.name.clone()).or_default());
                }
                VirTerminator::Branch {
                    guard: cond,
                    then_block: then_label,
                    else_block: _,
                } => {
                    let then_block = func.blocks.iter().find(|blk| &blk.label == then_label);
                    let then_returns_true = then_block.map_or(false, |blk| {
                        blk.statements.is_empty()
                            && matches!(
                                blk.terminator,
                                VirTerminator::Return(Some(VirExpr::ConstInt(1, _)))
                                    | VirTerminator::Return(Some(VirExpr::ConstBool(true)))
                            )
                    });
                    let then_returns_false = then_block.map_or(false, |blk| {
                        blk.statements.is_empty()
                            && matches!(
                                blk.terminator,
                                VirTerminator::Return(Some(VirExpr::ConstInt(0, _)))
                                    | VirTerminator::Return(Some(VirExpr::ConstBool(false)))
                            )
                    });
                    if then_returns_true {
                        collect_vir_nonzero_param_guards(
                            cond,
                            &func.params,
                            nonzero_guard_params.entry(func.name.clone()).or_default(),
                        );
                    } else if then_returns_false && has_true_return {
                        if let Some(neg) = negate_vir_cond(cond) {
                            if let Some(summary) = summaries.summaries.get_mut(&func.name) {
                                extract_extra_vir_param_guards(&neg, &func.params, &mut summary.guard_constraints);
                            }
                            collect_vir_nonzero_param_guards(
                                &neg,
                                &func.params,
                                nonzero_guard_params.entry(func.name.clone()).or_default(),
                            );
                        }
                    }
                }
                _ => {}
            }
        }
    }
}

fn negate_vir_cond(expr: &VirExpr) -> Option<VirExpr> {
    match expr {
        VirExpr::Unary(VirUnaryOp::Not, inner) => Some((**inner).clone()),
        VirExpr::Binary(op, lhs, rhs) => match op {
            VirBinaryOp::Lt => Some(VirExpr::Binary(VirBinaryOp::Ge, lhs.clone(), rhs.clone())),
            VirBinaryOp::Le => Some(VirExpr::Binary(VirBinaryOp::Gt, lhs.clone(), rhs.clone())),
            VirBinaryOp::Gt => Some(VirExpr::Binary(VirBinaryOp::Le, lhs.clone(), rhs.clone())),
            VirBinaryOp::Ge => Some(VirExpr::Binary(VirBinaryOp::Lt, lhs.clone(), rhs.clone())),
            VirBinaryOp::Eq => Some(VirExpr::Binary(VirBinaryOp::Ne, lhs.clone(), rhs.clone())),
            VirBinaryOp::Ne => Some(VirExpr::Binary(VirBinaryOp::Eq, lhs.clone(), rhs.clone())),
            VirBinaryOp::Or => {
                let nl = negate_vir_cond(lhs)?;
                let nr = negate_vir_cond(rhs)?;
                Some(VirExpr::Binary(VirBinaryOp::And, Box::new(nl), Box::new(nr)))
            }
            VirBinaryOp::And => {
                let nl = negate_vir_cond(lhs)?;
                let nr = negate_vir_cond(rhs)?;
                Some(VirExpr::Binary(VirBinaryOp::Or, Box::new(nl), Box::new(nr)))
            }
            _ => None,
        },
        _ => None,
    }
}

fn extract_extra_vir_param_guards(
    expr: &VirExpr,
    params: &[VirParam],
    out: &mut Vec<(usize, crate::vir::interproc::VirInterval, bool)>,
) {
    use crate::vir::interproc::VirInterval;
    if let VirExpr::Binary(op, lhs, rhs) = expr {
        if *op == VirBinaryOp::And {
            extract_extra_vir_param_guards(lhs, params, out);
            extract_extra_vir_param_guards(rhs, params, out);
            return;
        }
        if let (VirExpr::Var(name), VirExpr::ConstInt(c, _)) = (lhs.as_ref(), rhs.as_ref()) {
            if let Some(idx) = params.iter().position(|p| &p.name == name) {
                match op {
                    VirBinaryOp::Lt => out.push((idx, VirInterval::new(i64::MIN as i128, *c - 1), *c <= 0)),
                    VirBinaryOp::Le => out.push((idx, VirInterval::new(i64::MIN as i128, *c), *c < 0)),
                    VirBinaryOp::Gt => out.push((idx, VirInterval::new(*c + 1, i64::MAX as i128), *c >= 0)),
                    VirBinaryOp::Ge => out.push((idx, VirInterval::new(*c, i64::MAX as i128), *c > 0)),
                    _ => {}
                }
            }
        }
        if let (VirExpr::ConstInt(c, _), VirExpr::Var(name)) = (lhs.as_ref(), rhs.as_ref()) {
            if let Some(idx) = params.iter().position(|p| &p.name == name) {
                match op {
                    VirBinaryOp::Lt => out.push((idx, VirInterval::new(*c + 1, i64::MAX as i128), *c >= 0)),
                    VirBinaryOp::Le => out.push((idx, VirInterval::new(*c, i64::MAX as i128), *c > 0)),
                    VirBinaryOp::Gt => out.push((idx, VirInterval::new(i64::MIN as i128, *c - 1), *c <= 0)),
                    VirBinaryOp::Ge => out.push((idx, VirInterval::new(i64::MIN as i128, *c), *c < 0)),
                    _ => {}
                }
            }
        }
    }
}

fn collect_vir_nonzero_param_guards(expr: &VirExpr, params: &[VirParam], out: &mut Vec<usize>) {
    if let VirExpr::Binary(op, lhs, rhs) = expr {
        if *op == VirBinaryOp::And {
            collect_vir_nonzero_param_guards(lhs, params, out);
            collect_vir_nonzero_param_guards(rhs, params, out);
            return;
        }
        if *op == VirBinaryOp::Ne {
            if let (VirExpr::Var(name), VirExpr::ConstInt(0, _))
            | (VirExpr::ConstInt(0, _), VirExpr::Var(name)) = (lhs.as_ref(), rhs.as_ref())
            {
                if let Some(idx) = params.iter().position(|p| &p.name == name) {
                    if !out.contains(&idx) {
                        out.push(idx);
                    }
                }
            }
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
struct Interval {
    min: i64,
    max: i64,
}

impl Interval {
    fn point(val: i64) -> Self {
        Self { min: val, max: val }
    }

    fn new(min: i64, max: i64) -> Self {
        Self { min, max }
    }

    fn unknown() -> Self {
        Self {
            min: INTERVAL_MIN,
            max: INTERVAL_MAX,
        }
    }

    fn is_constant(&self) -> bool {
        self.min == self.max && self.min > INTERVAL_MIN && self.max < INTERVAL_MAX
    }

    fn has_non_trivial_bounds(&self) -> bool {
        self.min > INTERVAL_MIN || self.max < INTERVAL_MAX
    }

    fn is_non_zero(&self) -> bool {
        self.min > 0 || self.max < 0
    }

    fn add(&self, other: &Self) -> Self {
        let min = if self.min <= INTERVAL_MIN || other.min <= INTERVAL_MIN {
            INTERVAL_MIN
        } else {
            self.min.saturating_add(other.min).max(INTERVAL_MIN)
        };
        let max = if self.max >= INTERVAL_MAX || other.max >= INTERVAL_MAX {
            INTERVAL_MAX
        } else {
            self.max.saturating_add(other.max).min(INTERVAL_MAX)
        };
        Self { min, max }
    }

    fn sub(&self, other: &Self) -> Self {
        let min = if self.min <= INTERVAL_MIN || other.max >= INTERVAL_MAX {
            INTERVAL_MIN
        } else {
            self.min.saturating_sub(other.max).max(INTERVAL_MIN)
        };
        let max = if self.max >= INTERVAL_MAX || other.min <= INTERVAL_MIN {
            INTERVAL_MAX
        } else {
            self.max.saturating_sub(other.min).min(INTERVAL_MAX)
        };
        Self { min, max }
    }

    fn mul(&self, other: &Self) -> Self {
        if (self.min == 0 && self.max == 0) || (other.min == 0 && other.max == 0) {
            return Self::point(0);
        }
        if !self.has_non_trivial_bounds() || !other.has_non_trivial_bounds() {
            if self.min >= 0 && other.min >= 0 && (self.min > INTERVAL_MIN || other.min > INTERVAL_MIN) {
                let lo = if self.min <= INTERVAL_MIN || other.min <= INTERVAL_MIN {
                    0
                } else {
                    self.min.saturating_mul(other.min).max(0)
                };
                return Self {
                    min: lo,
                    max: INTERVAL_MAX,
                };
            }
            return Self::unknown();
        }
        let corners = [
            (self.min, other.min),
            (self.min, other.max),
            (self.max, other.min),
            (self.max, other.max),
        ];
        let mut min = INTERVAL_MAX;
        let mut max = INTERVAL_MIN;
        for (a, b) in corners {
            if a == 0 || b == 0 {
                min = min.min(0);
                max = max.max(0);
            } else if a <= INTERVAL_MIN || a >= INTERVAL_MAX || b <= INTERVAL_MIN || b >= INTERVAL_MAX {
                let pos = (a > 0 && b > 0) || (a < 0 && b < 0);
                if pos {
                    max = INTERVAL_MAX;
                } else {
                    min = INTERVAL_MIN;
                }
            } else {
                let p = a.saturating_mul(b).clamp(INTERVAL_MIN, INTERVAL_MAX);
                min = min.min(p);
                max = max.max(p);
            }
        }
        Self { min, max }
    }

    fn union(&self, other: &Self) -> Self {
        Self {
            min: self.min.min(other.min),
            max: self.max.max(other.max),
        }
    }
}

#[derive(Debug, Clone)]
struct VarInfo {
    ty: Option<Type>,
    is_non_nil: bool,
    is_nil: bool,
    is_pointer_or_interface: bool,
    is_slice: bool,
    slice_len: Option<usize>,
    is_chan: bool,
    chan_cap: Option<usize>,
    is_closed: bool,
    is_float: bool,
}

#[derive(Debug, Clone, Default)]
struct GoEnv {
    vars: HashMap<String, VarInfo>,
    intervals: HashMap<String, Interval>,
    non_eq_consts: HashMap<String, Vec<i64>>,
    len_intervals: HashMap<String, Interval>,
    len_aliases: HashMap<String, String>,
    /// `matrix -> (var, offset)` recording that **every** row of the matrix has length
    /// `var + offset` (empty `var` means the constants offset is the length).  Only set by
    /// loops that provably cover the matrix's whole index range.
    row_len: HashMap<String, (String, i64)>,
    /// `slice -> (var, offset)` recording `len(slice) == var + offset`.  Established by
    /// `dp := make([]T, m+1)` (m, +1) and, inversely, by `n := len(a) - 2` which states
    /// `len(a) == n + 2`.  Retired whenever either side is reassigned.
    len_offsets: HashMap<String, (String, i64)>,
}

impl GoEnv {
    fn new() -> Self {
        Self::default()
    }

    fn get_interval(&self, name: &str) -> Interval {
        self.intervals
            .get(name)
            .cloned()
            .unwrap_or_else(Interval::unknown)
    }

    fn set_interval(&mut self, name: &str, iv: Interval) {
        if iv == Interval::unknown() {
            self.intervals.remove(name);
        } else {
            self.intervals.insert(name.to_string(), iv);
        }
    }

    fn set_row_len(&mut self, matrix: &str, bound: String, offset: i64) {
        self.row_len.insert(matrix.to_string(), (bound, offset));
    }

    fn clear_row_len_for(&mut self, name: &str) {
        self.row_len.remove(name);
        self.row_len.retain(|_, (bound, _)| bound != name);
        self.len_offsets.retain(|k, _| k != &format!("{name}[*]"));
    }

    fn set_len_offset(&mut self, slice: &str, bound: String, offset: i64) {
        self.len_offsets.insert(slice.to_string(), (bound, offset));
    }

    /// Retire every symbolic length relation that mentions `name`: after `name` changes
    /// value (assignment, reslice, append result) the relation it took part in is stale.
    fn clear_len_offsets_for(&mut self, name: &str) {
        let tail = name.rsplit('.').next().unwrap_or(name).to_string();
        self.len_offsets.retain(|slice, (bound, _)| {
            let slice_tail = slice.rsplit('.').next().unwrap_or(slice).to_string();
            !(slice == name
                || slice_tail == tail
                || bound == name
                || *bound == tail
                || bound == &tail)
        });
    }

    fn add_non_eq(&mut self, name: &str, val: i64) {
        let entry = self.non_eq_consts.entry(name.to_string()).or_default();
        if !entry.contains(&val) {
            entry.push(val);
        }
    }

    fn is_non_zero(&self, name: &str) -> bool {
        if self.get_interval(name).is_non_zero() {
            return true;
        }
        self.non_eq_consts
            .get(name)
            .map_or(false, |v| v.contains(&0))
    }

    fn mark_non_nil(&mut self, name: &str) {
        if let Some(info) = self.vars.get_mut(name) {
            info.is_non_nil = true;
            info.is_nil = false;
        } else {
            self.vars.insert(
                name.to_string(),
                VarInfo {
                    ty: None,
                    is_non_nil: true,
                    is_nil: false,
                    is_pointer_or_interface: true,
                    is_slice: false,
                    slice_len: None,
                    is_chan: false,
                    chan_cap: None,
                    is_closed: false,
                    is_float: false,
                },
            );
        }
    }

    fn invalidate_prefix(&mut self, base: &str) {
        let prefix = format!("{base}.");
        self.vars.retain(|k, _| !k.starts_with(&prefix));
        self.intervals.retain(|k, _| !k.starts_with(&prefix));
        self.non_eq_consts.retain(|k, _| !k.starts_with(&prefix));
        self.len_intervals.retain(|k, _| !k.starts_with(&prefix));
        self.len_aliases
            .retain(|k, v| k != base && v != base && !k.starts_with(&prefix) && !v.starts_with(&prefix));
    }

    fn copy_prefix(&mut self, dst: &str, src: &str) {
        let src_prefix = format!("{src}.");
        let vars_to_copy: Vec<(String, VarInfo)> = self
            .vars
            .iter()
            .filter_map(|(k, v)| {
                k.strip_prefix(&src_prefix)
                    .map(|rest| (format!("{dst}.{rest}"), v.clone()))
            })
            .collect();
        for (k, v) in vars_to_copy {
            self.vars.insert(k, v);
        }
        let ivs_to_copy: Vec<(String, Interval)> = self
            .intervals
            .iter()
            .filter_map(|(k, v)| {
                k.strip_prefix(&src_prefix)
                    .map(|rest| (format!("{dst}.{rest}"), v.clone()))
            })
            .collect();
        for (k, v) in ivs_to_copy {
            self.intervals.insert(k, v);
        }
        let neq_to_copy: Vec<(String, Vec<i64>)> = self
            .non_eq_consts
            .iter()
            .filter_map(|(k, v)| {
                k.strip_prefix(&src_prefix)
                    .map(|rest| (format!("{dst}.{rest}"), v.clone()))
            })
            .collect();
        for (k, v) in neq_to_copy {
            self.non_eq_consts.insert(k, v);
        }
    }

    fn merge(&mut self, other: &GoEnv) {
        let all_iv_keys: HashSet<String> = self
            .intervals
            .keys()
            .chain(other.intervals.keys())
            .cloned()
            .collect();
        for k in all_iv_keys {
            let merged = self.get_interval(&k).union(&other.get_interval(&k));
            self.set_interval(&k, merged);
        }

        let mut merged_neq: HashMap<String, Vec<i64>> = HashMap::new();
        for (k, v) in &self.non_eq_consts {
            if let Some(other_v) = other.non_eq_consts.get(k) {
                let common: Vec<i64> = v.iter().copied().filter(|x| other_v.contains(x)).collect();
                if !common.is_empty() {
                    merged_neq.insert(k.clone(), common);
                }
            }
        }
        self.non_eq_consts = merged_neq;

        let mut merged_len_iv: HashMap<String, Interval> = HashMap::new();
        for (k, v) in &self.len_intervals {
            if let Some(other_v) = other.len_intervals.get(k) {
                let u = v.union(other_v);
                if u.has_non_trivial_bounds() {
                    merged_len_iv.insert(k.clone(), u);
                }
            }
        }
        self.len_intervals = merged_len_iv;

        self.len_aliases
            .retain(|k, v| other.len_aliases.get(k) == Some(v));

        let my_keys: Vec<String> = self.vars.keys().cloned().collect();
        for k in my_keys {
            if !other.vars.contains_key(&k) {
                if let Some(my_info) = self.vars.get_mut(&k) {
                    my_info.is_non_nil = false;
                    my_info.slice_len = None;
                }
            }
        }

        for (k, other_info) in &other.vars {
            if let Some(my_info) = self.vars.get_mut(k) {
                my_info.is_non_nil = my_info.is_non_nil && other_info.is_non_nil;
                my_info.is_nil = my_info.is_nil || other_info.is_nil;
                my_info.is_closed = my_info.is_closed || other_info.is_closed;
                my_info.is_float = my_info.is_float || other_info.is_float;
                if my_info.slice_len != other_info.slice_len {
                    my_info.slice_len = None;
                }
            } else {
                let mut info = other_info.clone();
                info.is_non_nil = false;
                info.slice_len = None;
                self.vars.insert(k.clone(), info);
            }
        }
    }
}

struct Analyzer {
    pub diagnostics: Vec<Diagnostic>,
    pub goroutine_count: usize,
    pub channel_count: usize,
    pub obligations_total: usize,
    pub obligations_proved_safe: usize,
    summaries: crate::vir::interproc::ProgramSummaries,
    func_has_receiver: HashMap<String, bool>,
    nonzero_guard_params: HashMap<String, Vec<usize>>,
    /// Package-level variables with a constant slice length.
    globals: HashMap<String, usize>,
}

impl Analyzer {
    pub fn new() -> Self {
        Self {
            diagnostics: Vec::new(),
            goroutine_count: 0,
            channel_count: 0,
            obligations_total: 0,
            obligations_proved_safe: 0,
            summaries: crate::vir::interproc::ProgramSummaries::default(),
            func_has_receiver: HashMap::new(),
            nonzero_guard_params: HashMap::new(),
            globals: HashMap::new(),
        }
    }

    pub fn with_summaries(
        summaries: crate::vir::interproc::ProgramSummaries,
        func_has_receiver: HashMap<String, bool>,
        nonzero_guard_params: HashMap<String, Vec<usize>>,
    ) -> Self {
        Self {
            diagnostics: Vec::new(),
            goroutine_count: 0,
            channel_count: 0,
            obligations_total: 0,
            obligations_proved_safe: 0,
            summaries,
            func_has_receiver,
            nonzero_guard_params,
            globals: HashMap::new(),
        }
    }

    fn resolve_summary<'a>(
        &'a self,
        func_expr: &Expr,
    ) -> Option<(&'a crate::vir::interproc::FunctionSummary, bool, &'a str)> {
        match unwrap_paren(func_expr) {
            Expr::Ident(id) => {
                if let Some(s) = self.summaries.get(&id.name) {
                    let has_recv = self.func_has_receiver.get(&id.name).copied().unwrap_or(false);
                    return Some((s, has_recv, s.name.as_str()));
                }
                if let Some((_, method)) = id.name.rsplit_once('.') {
                    if let Some(s) = self.summaries.get(method) {
                        let has_recv = self.func_has_receiver.get(method).copied().unwrap_or(false);
                        return Some((s, has_recv, s.name.as_str()));
                    }
                }
                None
            }
            Expr::Field(f) => {
                if let Some(s) = self.summaries.get(&f.name) {
                    let has_recv = self.func_has_receiver.get(&f.name).copied().unwrap_or(false);
                    return Some((s, has_recv, s.name.as_str()));
                }
                None
            }
            _ => None,
        }
    }

    fn diag(&mut self, cat: DiagCategory, sev: Severity, msg: &str, line: usize) {
        self.diagnostics.push(Diagnostic {
            severity: sev,
            category: cat,
            message: msg.to_string(),
            line,
            col: 0,
        });
    }

    pub fn analyze_function(&mut self, func: &Function) {
        let mut env = GoEnv::new();

        // Register receiver
        if let Some(ref r) = func.receiver {
            if let Some(ref name) = r.name {
                let is_ptr = matches!(r.ty, Type::Pointer(_) | Type::Interface(_));
                let slice_len = match &r.ty {
                    Type::Array(Some(n), _) => Some(*n),
                    _ => None,
                };
                env.vars.insert(name.clone(), VarInfo {
                    ty: Some(r.ty.clone()),
                    is_non_nil: false, // receiver might be nil in Go!
                    is_nil: false,
                    is_pointer_or_interface: is_ptr,
                    is_slice: matches!(r.ty, Type::Slice(_) | Type::Array(_, _)),
                    slice_len,
                    is_chan: matches!(r.ty, Type::Chan(_, _)),
                    chan_cap: None,
                    is_closed: false,
                    is_float: is_float_type(&r.ty),
                });
            }
        }

        // Register parameters
        for p in &func.params {
            if let Some(ref name) = p.name {
                let is_ptr = matches!(p.ty, Type::Pointer(_) | Type::Interface(_));
                let slice_len = match &p.ty {
                    Type::Array(Some(n), _) => Some(*n),
                    _ => None,
                };
                env.vars.insert(name.clone(), VarInfo {
                    ty: Some(p.ty.clone()),
                    is_non_nil: false,
                    is_nil: false,
                    is_pointer_or_interface: is_ptr,
                    is_slice: matches!(p.ty, Type::Slice(_) | Type::Array(_, _)),
                    slice_len,
                    is_chan: matches!(p.ty, Type::Chan(_, _)),
                    chan_cap: None,
                    is_closed: false,
                    is_float: is_float_type(&p.ty),
                });
            }
        }

        // Package-level tables (`var r0 = []string{…}`) have a constant length.
        for (name, len) in &self.globals {
            env.vars.entry(name.clone()).or_insert(VarInfo {
                ty: Some(Type::Slice(Box::new(Type::Named("interface{}".into())))),
                is_non_nil: true,
                is_nil: false,
                is_pointer_or_interface: false,
                is_slice: true,
                slice_len: Some(*len),
                is_chan: false,
                chan_cap: None,
                is_closed: false,
                is_float: false,
            });
        }

        let mut active_guards = ActiveGuards::new();
        let mut func_goroutines = 0;
        let mut sends: Vec<(String, usize)> = Vec::new();
        let mut recvs: Vec<(String, usize)> = Vec::new();
        let mut closed_chans: HashSet<String> = HashSet::new();

        self.analyze_block(
            &func.body,
            &mut env,
            &mut active_guards,
            &mut func_goroutines,
            &mut sends,
            &mut recvs,
            &mut closed_chans,
            None,
        );

        // Check channel deadlock: unbuffered channel in single goroutine
        if func_goroutines == 0 {
            for (ch, line) in &sends {
                let is_unbuf = env.vars.get(ch).map_or(true, |v| v.chan_cap.unwrap_or(0) == 0);
                if is_unbuf {
                    self.diag(
                        DiagCategory::ChannelDeadlock,
                        Severity::Error,
                        &format!("channel send on unbuffered channel `{ch}` with no concurrent receiver will deadlock"),
                        *line,
                    );
                }
            }
            for (ch, line) in &recvs {
                let is_unbuf = env.vars.get(ch).map_or(true, |v| v.chan_cap.unwrap_or(0) == 0);
                if is_unbuf && !closed_chans.contains(ch) {
                    self.diag(
                        DiagCategory::ChannelDeadlock,
                        Severity::Error,
                        &format!("channel receive on unbuffered channel `{ch}` with no concurrent sender will deadlock"),
                        *line,
                    );
                }
            }
        } else {
            // Concurrent context: check for sends without any recv or recv without any send
            let send_names: HashSet<&str> = sends.iter().map(|(s, _)| s.as_str()).collect();
            let recv_names: HashSet<&str> = recvs.iter().map(|(r, _)| r.as_str()).collect();

            for (ch, line) in &sends {
                if !recv_names.contains(ch.as_str()) && env.vars.get(ch).map_or(true, |v| v.is_chan && v.chan_cap.unwrap_or(0) == 0) {
                    self.diag(
                        DiagCategory::ChannelDeadlock,
                        Severity::Warning,
                        &format!("channel `{ch}` has send without matching receive in scope, potential deadlock"),
                        *line,
                    );
                    break;
                }
            }
            for (ch, line) in &recvs {
                if !send_names.contains(ch.as_str()) && !closed_chans.contains(ch) && env.vars.get(ch).map_or(true, |v| v.is_chan && v.chan_cap.unwrap_or(0) == 0) {
                    self.diag(
                        DiagCategory::ChannelDeadlock,
                        Severity::Warning,
                        &format!("channel `{ch}` has receive without matching send in scope, potential deadlock"),
                        *line,
                    );
                    break;
                }
            }
        }
    }

    fn analyze_block(
        &mut self,
        block: &Block,
        env: &mut GoEnv,
        guards: &mut ActiveGuards,
        goroutines: &mut usize,
        sends: &mut Vec<(String, usize)>,
        recvs: &mut Vec<(String, usize)>,
        closed_chans: &mut HashSet<String>,
        loop_context: Option<&LoopContext>,
    ) {
        for stmt in &block.stmts {
            self.analyze_stmt(stmt, env, guards, goroutines, sends, recvs, closed_chans, loop_context);
        }
    }

    fn analyze_stmt(
        &mut self,
        stmt: &Stmt,
        env: &mut GoEnv,
        guards: &mut ActiveGuards,
        goroutines: &mut usize,
        sends: &mut Vec<(String, usize)>,
        recvs: &mut Vec<(String, usize)>,
        closed_chans: &mut HashSet<String>,
        loop_context: Option<&LoopContext>,
    ) {
        match stmt {
            Stmt::Decl(d) => {
                if let Some(ref init) = d.init {
                    self.check_expr(init, env, guards, loop_context);
                }
                for name in &d.names {
                    env.invalidate_prefix(name);
                    guards.invalidate_var(name);
                    let is_ptr = d.ty.as_ref().map_or(false, |t| matches!(t, Type::Pointer(_) | Type::Interface(_)));
                    let is_slice = d.ty.as_ref().map_or(false, |t| matches!(t, Type::Slice(_) | Type::Array(_, _)))
                        || d.init.as_ref().map_or(false, is_slice_init);
                    let is_chan = d.ty.as_ref().map_or(false, |t| matches!(t, Type::Chan(_, _)))
                        || d.init.as_ref().map_or(false, |e| matches!(e, Expr::ChanMake(cm) if matches!(cm.ty, Type::Chan(_, _))));
                    if is_chan { self.channel_count += 1; }

                    let is_float = d.ty.as_ref().map_or(false, is_float_type)
                        || d.init.as_ref().map_or(false, is_float_expr);

                    let slice_len = if let Some(Type::Array(Some(n), _)) = &d.ty {
                        Some(*n)
                    } else {
                        d.init.as_ref().and_then(|init| extract_slice_len(init, env))
                    };


                    let chan_cap = d.init.as_ref().and_then(|e| match e {
                        Expr::ChanMake(cm) if matches!(cm.ty, Type::Chan(_, _)) => {
                            cm.cap.as_ref().and_then(|c| eval_const_int(c)).map(|v| v as usize)
                        }
                        _ => None,
                    });

                    let (is_non_nil, is_nil) = if let Some(ref init) = d.init {
                        if !is_float {
                            let iv = self.eval_expr_interval(init, env);
                            env.set_interval(name, iv);
                        } else {
                            env.set_interval(name, Interval::unknown());
                        }
                        if self.is_expr_known_non_zero(init, env, guards) {
                            env.add_non_eq(name, 0);
                            guards.add(Guard::NonZero(name.clone()));
                        }
                        if let Some(aliased_slice) = extract_len_alias_from_init(init, env) {
                            env.len_aliases.insert(name.clone(), aliased_slice);
                        }
                        let (nn, nl) = self.eval_nil_state(init, env, guards);
                        (nn, nl)
                    } else {
                        // Uninitialized pointer in Go is nil!
                        if !is_float && d.ty.as_ref().map_or(false, is_int_type) {
                            env.set_interval(name, Interval::point(0));
                        }
                        (false, is_ptr)
                    };

                    env.vars.insert(name.clone(), VarInfo {
                        // `var t = []byte("…")` carries no written type; keep the element
                        // type so range loops over `t` know their value's range.
                        ty: d.ty.clone().or_else(|| {
                            d.init.as_ref().and_then(|e| slice_elem_type(e, env)).map(|t| Type::Slice(Box::new(t)))
                        }),
                        is_non_nil,
                        is_nil,
                        is_pointer_or_interface: is_ptr || is_non_nil || is_nil,
                        is_slice,
                        slice_len,
                        is_chan,
                        chan_cap,
                        is_closed: false,
                        is_float,
                    });

                    if let Some(ref init) = d.init {
                        self.apply_struct_init_fields(name, init, env, guards);
                    }
                }
            }
            Stmt::Assign(a) => {
                // Analyze RHS expressions
                for rhs in &a.rhs {
                    self.check_expr(rhs, env, guards, loop_context);
                }

                // Update variable / struct field tracking
                for (i, lhs) in a.lhs.iter().enumerate() {
                    let rhs = a.rhs.get(i).or_else(|| a.rhs.first());
                    // Writing a single row (`m[j] = …`, `m[j] += …`) destroys the statement
                    // that every row of `m` has the same length — unless the written row is
                    // given exactly that same length.
                    // A write to a row *element* (`m[a][b] = v`) changes no length at all.
                    if let Expr::Index(idx) = unwrap_paren(lhs) {
                        if !matches!(unwrap_paren(&idx.base), Expr::Index(_)) {
                        if let Some(root) = index_container_key(&idx.base) {
                            let keeps = match (env.row_len.get(&root).cloned(), rhs) {
                                (Some((rb, ro)), Some(r)) => {
                                    if rb.is_empty() {
                                        ro >= 0 && extract_slice_len(r, env) == Some(ro as usize)
                                    } else {
                                        extract_symbolic_slice_len(r) == Some((rb, ro))
                                    }
                                }
                                _ => false,
                            };
                            if !keeps {
                                env.clear_row_len_for(&root);
                            }
                        }
                        }
                    }
                    if let Some(lhs_key) = expr_field_or_ident_key(lhs) {
                        if let Some((base, _)) = lhs_key.rsplit_once('.') {
                            // Mutating a field on `base` implies `base` is non-nil at this point
                            if let Some(base_info) = env.vars.get_mut(base) {
                                base_info.is_non_nil = true;
                                base_info.is_nil = false;
                            }
                        }

                        if let Some(op) = a.op {
                            let is_float = rhs.map_or(false, is_float_expr)
                                || env.vars.get(&lhs_key).map_or(false, |v| v.is_float);
                            if !is_float {
                                if let Some(r) = rhs {
                                    let synth = Expr::Binary(BinaryExpr {
                                        op,
                                        lhs: Box::new(Expr::Ident(Ident {
                                            name: lhs_key.clone(),
                                            line: a.line,
                                        })),
                                        rhs: Box::new(r.clone()),
                                        line: a.line,
                                    });
                                    let iv = self.eval_expr_interval(&synth, env);
                                    env.set_interval(&lhs_key, iv);
                                } else {
                                    env.set_interval(&lhs_key, Interval::unknown());
                                }
                            } else {
                                env.set_interval(&lhs_key, Interval::unknown());
                            }
                            env.non_eq_consts.remove(&lhs_key);
                            env.len_aliases.remove(&lhs_key);
                            guards.invalidate_var(&lhs_key);
                            if env.get_interval(&lhs_key).is_non_zero() {
                                env.add_non_eq(&lhs_key, 0);
                                guards.add(Guard::NonZero(lhs_key.clone()));
                            }
                            continue;
                        }

                        env.invalidate_prefix(&lhs_key);
                        guards.invalidate_var(&lhs_key);
                        env.non_eq_consts.remove(&lhs_key);
                        env.len_aliases.remove(&lhs_key);

                        let (is_non_nil, is_nil) = rhs
                            .map(|r| self.eval_nil_state(r, env, guards))
                            .unwrap_or((false, false));
                        let is_slice = rhs.map_or(false, is_slice_init);
                        let is_float = rhs.map_or(false, is_float_expr)
                            || env.vars.get(&lhs_key).map_or(false, |v| v.is_float);

                        let (is_chan, cap) = if let Some(Expr::ChanMake(cm)) = rhs {
                            if matches!(cm.ty, Type::Slice(_) | Type::Map(_, _)) {
                                (false, None)
                            } else {
                                self.channel_count += 1;
                                let c = cm.cap.as_ref().and_then(|e| eval_const_int(e)).map(|v| v as usize);
                                (true, c)
                            }
                        } else {
                            (false, None)
                        };

                        let slice_len = rhs.and_then(|r| extract_slice_len(r, env));

                        // Symbolic lengths: `dp := make([]T, m+1)` states len(dp) == m+1 and
                        // `n := len(a) - 1` states len(a) == n+1.  Both relations die when
                        // either side is reassigned.
                        env.clear_len_offsets_for(&lhs_key);
                        env.clear_row_len_for(&lhs_key);
                        let mut pinned_interval: Option<Interval> = None;
                        if let Some(r) = rhs {
                            if let Some((bound, off)) = extract_symbolic_slice_len(r) {
                                env.set_len_offset(&lhs_key, bound, off);
                            } else if let Some((slice, off)) =
                                extract_len_relation_from_value(r).or_else(|| {
                                    extract_len_relation_from_value(strip_lossless_conversion(r, env))
                                })
                            {
                                env.set_len_offset(&slice, lhs_key.clone(), off);
                                // With `len(slice)` a known constant, `len(slice) == x + off`
                                // pins `x` exactly; a divisor drawn from a non-empty table
                                // is therefore non-zero.
                                if let Some(n) = env.vars.get(&slice).and_then(|v| v.slice_len) {
                                    pinned_interval = Some(Interval::point(n as i64 - off));
                                }
                            }
                        }

                        if !is_float {
                            if let Some(r) = rhs {
                                let iv = self.eval_expr_interval(r, env);
                                env.set_interval(&lhs_key, iv);
                            } else {
                                env.set_interval(&lhs_key, Interval::unknown());
                            }
                        } else {
                            env.set_interval(&lhs_key, Interval::unknown());
                        }
                        // `x := byte(len(s))` with `len(s)` a known constant pins `x`.
                        if let Some(iv) = pinned_interval {
                            env.set_interval(&lhs_key, iv);
                        }

                        if let Some(r) = rhs {
                            if self.is_expr_known_non_zero(r, env, guards) {
                                env.add_non_eq(&lhs_key, 0);
                                guards.add(Guard::NonZero(lhs_key.clone()));
                            }
                            if let Some(aliased_slice) = extract_len_alias_from_init(r, env) {
                                env.len_aliases.insert(lhs_key.clone(), aliased_slice);
                            }
                        }

                        let inferred_ty = match rhs {
                            Some(Expr::ChanMake(cm)) if matches!(cm.ty, Type::Map(_, _)) => Some(cm.ty.clone()),
                            Some(Expr::CompositeLit(cl)) if matches!(cl.ty, Some(Type::Map(_, _))) => cl.ty.clone(),
                            // `x := make([]byte, n)` / `x := []byte("…")` / `x := []T{…}`:
                            // remember the element type so `for _, v := range x` knows v's range.
                            _ => rhs
                                .and_then(|r| slice_elem_type(r, env))
                                .map(|t| Type::Slice(Box::new(t))),
                        };

                        if let Some(existing) = env.vars.get_mut(&lhs_key) {
                            if inferred_ty.is_some() { existing.ty = inferred_ty; }
                            existing.is_non_nil = is_non_nil;
                            existing.is_nil = is_nil;
                            if is_non_nil || is_nil {
                                existing.is_pointer_or_interface = true;
                            }
                            existing.is_float = is_float;
                            if is_slice { existing.is_slice = true; }
                            if is_chan { existing.is_chan = true; existing.chan_cap = cap; }
                            existing.slice_len = slice_len;
                        } else {
                            env.vars.insert(lhs_key.clone(), VarInfo {
                                ty: inferred_ty,
                                is_non_nil,
                                is_nil,
                                is_pointer_or_interface: is_non_nil || is_nil,
                                is_slice,
                                slice_len,
                                is_chan,
                                chan_cap: cap,
                                is_closed: false,
                                is_float,
                            });
                        }

                        if let Some(r) = rhs {
                            self.apply_struct_init_fields(&lhs_key, r, env, guards);
                        }
                    } else {
                        self.check_expr(lhs, env, guards, loop_context);
                    }
                }
            }
            Stmt::IncDec(e, is_inc, _) => {
                self.check_expr(e, env, guards, loop_context);
                if let Some(key) = expr_field_or_ident_key(e) {
                    let cur = env.get_interval(&key);
                    env.non_eq_consts.remove(&key);
                    env.len_aliases.remove(&key);
                    guards.invalidate_var(&key);
                    if cur.has_non_trivial_bounds() {
                        let next = if *is_inc {
                            Interval::new(
                                if cur.min > INTERVAL_MIN { cur.min.saturating_add(1) } else { INTERVAL_MIN },
                                if cur.max < INTERVAL_MAX { cur.max.saturating_add(1) } else { INTERVAL_MAX },
                            )
                        } else {
                            Interval::new(
                                if cur.min > INTERVAL_MIN { cur.min.saturating_sub(1) } else { INTERVAL_MIN },
                                if cur.max < INTERVAL_MAX { cur.max.saturating_sub(1) } else { INTERVAL_MAX },
                            )
                        };
                        let is_nz = next.is_non_zero();
                        env.set_interval(&key, next);
                        if is_nz {
                            env.add_non_eq(&key, 0);
                            guards.add(Guard::NonZero(key));
                        }
                    }
                }
            }
            Stmt::If(i) => {
                if let Some(ref init) = i.init {
                    self.analyze_stmt(init, env, guards, goroutines, sends, recvs, closed_chans, loop_context);
                }
                self.check_expr(&i.cond, env, guards, loop_context);

                // Extract guards and interval refinements from condition
                let branch_guards = self.extract_condition_guards_with_summaries(&i.cond, env);
                let mut then_env = env.clone();
                let mut else_env = env.clone();
                self.refine_cond(&i.cond, &mut then_env, true);
                self.refine_cond(&i.cond, &mut else_env, false);

                // Then branch with guards active
                let mut then_guards = guards.clone();
                for g in &branch_guards.positive {
                    then_guards.add(g.clone());
                }
                self.analyze_block(&i.then, &mut then_env, &mut then_guards, goroutines, sends, recvs, closed_chans, loop_context);

                let then_exits = block_always_terminates(&i.then);
                let mut else_guards = guards.clone();
                for g in &branch_guards.negative {
                    else_guards.add(g.clone());
                }
                let else_exits = if let Some(ref els) = i.els {
                    self.analyze_block(els, &mut else_env, &mut else_guards, goroutines, sends, recvs, closed_chans, loop_context);
                    block_always_terminates(els)
                } else {
                    false
                };

                if then_exits && !else_exits {
                    *env = else_env;
                    *guards = else_guards;
                } else if !then_exits && else_exits {
                    *env = then_env;
                    *guards = then_guards;
                } else if !then_exits && !else_exits {
                    then_env.merge(&else_env);
                    *env = then_env;
                    guards.intersect(&then_guards, &else_guards);
                }
                // Independently of how the merge resolved, a then-branch that always leaves
                // the function (`return …`, `panic(…)`) makes the negated condition hold on
                // every path that reaches the code after the `if`.
                if block_always_terminates(&i.then) {
                    for g in &branch_guards.negative {
                        guards.add(g.clone());
                    }
                    // The negated condition also refines the integer ranges
                    // (`if n < 1 || n > 3999 { return }` leaves 1 <= n <= 3999).
                    self.refine_cond(&i.cond, env, false);
                }
            }
            Stmt::For(f) => {
                if let Some(ref init) = f.init {
                    self.analyze_stmt(init, env, guards, goroutines, sends, recvs, closed_chans, loop_context);
                }
                if let Some(ref cond) = f.cond {
                    self.check_expr(cond, env, guards, loop_context);
                }

                // Detect for i := 0; i < len(s); i++ (and field/alias variants)
                let mut loop_ctx = LoopContext::default();
                if let Some(ref cond) = f.cond {
                    collect_for_bounded_indices(cond, env, &mut loop_ctx);
                }
                // Descending loop over a slice: `for i := len(s) - k; i > 0; i--` starts at
                // most len(s)-k and only decreases, so `i` stays below len(s) throughout.
                if let (Some(ref init), Some(ref cond), Some(ref post)) =
                    (&f.init, &f.cond, &f.post)
                {
                    if let Some((var, slice)) = descending_bound_slice(init, cond, post, env) {
                        loop_ctx.bounded_indices.insert(var, slice);
                    }
                }
                // `for j := 1; j <= i; j++` where `i` is already known bounded by a slice
                // keeps `j` inside that same slice.
                if let Some(ref cond) = f.cond {
                    for (idx, slice) in inherited_loop_bounds(cond, guards) {
                        loop_ctx.bounded_indices.insert(idx, slice);
                    }
                }
                // `for i := 0; i < len(m); i++ { m[i] = make([]T, n) }` initialises every row
                // of `m`, so each row's length is `n`.  Recorded after the body is walked,
                // because the body's own row write retires any earlier row fact.
                let row_init = match (&f.init, &f.cond, &f.post) {
                    (Some(init), Some(cond), Some(post)) => {
                        full_coverage_loop(init, cond, post, env)
                    }
                    _ => None,
                };

                let mut loop_env = env.clone();
                // The body only runs while the condition holds, so take its facts there
                // (`for n > 0 { s[n%10] }` makes `n` non-negative inside the body).  Only
                // scalar-versus-constant conditions are used, so loop bookkeeping about
                // other variables is untouched.
                if let Some(ref cond) = f.cond {
                    if is_scalar_const_comparison(cond) {
                        self.refine_cond(cond, &mut loop_env, true);
                    }
                }
                // The initialising loop's own body may index the rows it just wrote
                // (`dp[i] = make([]int, N); dp[i][i] = 1`), so the fact is visible inside it
                // as well as after it.
                if let Some((ref var, ref matrix)) = row_init {
                    learn_row_lengths(&f.body, matrix, var, &mut loop_env);
                }
                let induct_fact = match (f.cond.as_ref(), f.post.as_ref()) {
                    (Some(cond), Some(post)) => extract_go_loop_descriptor(cond, post, env)
                        .and_then(|(desc, gop)| {
                            crate::vir::induct::verify_monotonic_loop_invariant(&desc, gop)
                        }),
                    _ => None,
                };
                widen_loop_mutations(&f.body, f.post.as_deref(), &mut loop_env);
                if let Some(ref fact) = induct_fact {
                    let cur = loop_env.get_interval(&fact.counter_var);
                    let lb = fact.lower_bound as i64;
                    if cur.min < lb {
                        loop_env.set_interval(&fact.counter_var, Interval::new(lb, cur.max.max(lb)));
                    }
                }
                if let Some(ref cond) = f.cond {
                    self.refine_cond(cond, &mut loop_env, true);
                }

                let mut loop_guards = guards.clone();
                // Non-zero / non-nil facts from the loop condition hold in the body
                // (`for len(stack) > 0 { stack[len(stack)-1] }`).  Index bounds are left to
                // loop_ctx so the slice-bound machinery keeps a single source.
                if let Some(ref cond) = f.cond {
                    let cg = self.extract_condition_guards_with_summaries(cond, &loop_env);
                    for g in cg.positive {
                        if !matches!(g, Guard::IndexBounded { .. }) {
                            loop_guards.add(g);
                        }
                    }
                }
                for (idx, slice) in &loop_ctx.bounded_indices {
                    loop_guards.add(Guard::IndexBounded { index: idx.clone(), slice: slice.clone() });
                }

                self.analyze_block(&f.body, &mut loop_env, &mut loop_guards, goroutines, sends, recvs, closed_chans, Some(&loop_ctx));

                if let Some(ref post) = f.post {
                    self.analyze_stmt(post, &mut loop_env, guards, goroutines, sends, recvs, closed_chans, loop_context);
                }

                env.merge(&loop_env);
                if let Some((var, matrix)) = row_init {
                    learn_row_lengths(&f.body, &matrix, &var, env);
                }
                if let Some(fact) = induct_fact {
                    let cur = env.get_interval(&fact.counter_var);
                    let lb = fact.lower_bound as i64;
                    if cur.min < lb {
                        env.set_interval(&fact.counter_var, Interval::new(lb, cur.max.max(lb)));
                    }
                }
            }
            Stmt::Range(r) => {
                self.check_expr(&r.iter, env, guards, loop_context);
                let mut loop_ctx = LoopContext::default();
                let iter_name = index_container_key(&r.iter);
                if let Some(ref s) = iter_name {
                    loop_ctx.range_slices.insert(s.clone());
                }

                let mut loop_env = env.clone();
                if let Some(ref k) = r.key {
                    loop_ctx.loop_vars.insert(k.clone());
                    if let Some(ref s) = iter_name {
                        loop_ctx.bounded_indices.insert(k.clone(), s.clone());
                        if let Some(known_len) = env.vars.get(s).and_then(|v| v.slice_len) {
                            if known_len > 0 {
                                loop_env.set_interval(k, Interval::new(0, (known_len - 1) as i64));
                            }
                        }
                    }
                }
                if let Some(ref v) = r.val {
                    loop_ctx.loop_vars.insert(v.clone());
                    let val_iv = match iter_name
                        .as_ref()
                        .and_then(|m| env.vars.get(m))
                        .and_then(|vi| vi.ty.as_ref())
                    {
                        Some(t) => range_value_interval(Some(t)),
                        None => Interval::unknown(),
                    };
                    loop_env.set_interval(v, val_iv);
                    if let Some(elem) = iter_name
                        .as_ref()
                        .and_then(|m| env.vars.get(m))
                        .and_then(|vi| vi.ty.as_ref())
                        .and_then(|t| match t {
                            Type::Slice(i) | Type::Array(_, i) => Some((**i).clone()),
                            _ => None,
                        })
                    {
                        if let Some(vi) = loop_env.vars.get_mut(v) {
                            vi.ty = Some(elem);
                        }
                    }
                    // `for _, row := range m { … }`: a row of a fully initialised matrix
                    // has the matrix's row length.
                    if let Some(ref m_name) = iter_name {
                        let root = m_name.split('[').next().unwrap_or(m_name.as_str());
                        if let Some((b, o)) = env.row_len.get(root).cloned() {
                            loop_env.set_len_offset(v, b, o);
                        }
                    }
                }

                let mut loop_guards = guards.clone();
                for (idx, slice) in &loop_ctx.bounded_indices {
                    loop_guards.add(Guard::IndexBounded { index: idx.clone(), slice: slice.clone() });
                }

                self.analyze_block(&r.body, &mut loop_env, &mut loop_guards, goroutines, sends, recvs, closed_chans, Some(&loop_ctx));
                env.merge(&loop_env);
                // `for i := range m { m[i] = make([]T, n) }` initialises every row of `m`.
                if let (Some(ref key), Some(ref m_name)) = (&r.key, &iter_name) {
                    learn_row_lengths(&r.body, m_name, key, env);
                }
            }
            Stmt::Switch(s) => {
                if let Some(ref init) = s.init {
                    self.analyze_stmt(init, env, guards, goroutines, sends, recvs, closed_chans, loop_context);
                }
                if let Some(ref tag) = s.tag {
                    self.check_expr(tag, env, guards, loop_context);
                }
                // Go evaluates cases in order and runs the first that matches, so reaching
                // case *i* means every earlier condition was false.  `fallthrough` breaks
                // that, so refinement is dropped when any case body contains one.
                let has_fallthrough = s.cases.iter().any(|c| block_has_fallthrough(&c.body));
                let mut neg_env = env.clone();
                let mut neg_guards = guards.clone();
                for case in &s.cases {
                    for expr in &case.exprs {
                        self.check_expr(expr, env, guards, loop_context);
                    }
                    let mut case_env = neg_env.clone();
                    let mut case_guards = neg_guards.clone();
                    if !has_fallthrough {
                        for expr in &case.exprs {
                            self.refine_cond(expr, &mut case_env, true);
                            let bg = self.extract_condition_guards_with_summaries(expr, &case_env);
                            for g in &bg.positive {
                                case_guards.add(g.clone());
                            }
                        }
                    }
                    self.analyze_block(&case.body, &mut case_env, &mut case_guards, goroutines, sends, recvs, closed_chans, loop_context);
                    if !has_fallthrough {
                        for expr in &case.exprs {
                            let bg = self.extract_condition_guards_with_summaries(expr, &neg_env);
                            for g in &bg.negative {
                                neg_guards.add(g.clone());
                            }
                            self.refine_cond(expr, &mut neg_env, false);
                        }
                    }
                }
            }
            Stmt::Select(s) => {
                self.obligations_total += 1;
                let has_default = s.default.is_some();
                if has_default {
                    // Select with default never blocks
                    self.obligations_proved_safe += 1;
                }

                let mut case_sends = Vec::new();
                let mut case_recvs = Vec::new();
                for case in &s.cases {
                    if let Some(ref comm) = case.comm {
                        self.analyze_stmt(comm, env, guards, goroutines, &mut case_sends, &mut case_recvs, closed_chans, loop_context);
                    }
                    let mut case_env = env.clone();
                    let mut case_guards = guards.clone();
                    self.analyze_block(&case.body, &mut case_env, &mut case_guards, goroutines, sends, recvs, closed_chans, loop_context);
                }
                if !has_default {
                    sends.extend(case_sends);
                    recvs.extend(case_recvs);
                }
                if let Some(ref def) = s.default {
                    let mut def_env = env.clone();
                    let mut def_guards = guards.clone();
                    self.analyze_block(def, &mut def_env, &mut def_guards, goroutines, sends, recvs, closed_chans, loop_context);
                }
            }
            Stmt::Return(r) => {
                for v in &r.values {
                    self.check_expr(v, env, guards, loop_context);
                }
            }
            Stmt::Go(g) => {
                self.goroutine_count += 1;
                *goroutines += 1;
                self.obligations_total += 1;

                // Check for data race on captured variables
                let mut captured_vars = HashSet::new();
                let mut target = &g.call;
                while let Expr::Paren(inner) = target {
                    target = inner;
                }
                if let Expr::Call(c) = target {
                    let mut callee = &*c.func;
                    while let Expr::Paren(inner) = callee {
                        callee = inner;
                    }
                    if let Expr::FuncLit(fl) = callee {
                        for s in &fl.body.stmts {
                            collect_idents_in_stmt(s, &mut captured_vars);
                        }
                        for p in &fl.params {
                            if let Some(ref pname) = p.name {
                                captured_vars.remove(pname);
                            }
                        }
                    } else {
                        collect_idents_in_expr(callee, &mut captured_vars);
                    }
                } else {
                    collect_idents_in_expr(&g.call, &mut captured_vars);
                }

                // If inside a loop, check if loop variable is captured directly
                if let Some(ctx) = loop_context {
                    for lv in &ctx.loop_vars {
                        if captured_vars.contains(lv) {
                            self.diag(
                                DiagCategory::DataRace,
                                Severity::Error,
                                &format!("goroutine captures loop variable `{lv}` by reference, causing a data race"),
                                g.line,
                            );
                            break;
                        }
                    }
                }

                // Check for unsynchronized shared variable access
                let mut has_race = false;
                for vname in &captured_vars {
                    if let Some(vinfo) = env.vars.get(vname) {
                        if !vinfo.is_chan && !vinfo.is_non_nil && vinfo.ty.is_none() {
                            self.diag(
                                DiagCategory::DataRace,
                                Severity::Warning,
                                &format!("variable `{vname}` accessed concurrently by goroutine without synchronization"),
                                g.line,
                            );
                            has_race = true;
                            break;
                        }
                    }
                }
                if !has_race {
                    self.obligations_proved_safe += 1;
                }

                self.check_expr(&g.call, env, guards, loop_context);
            }
            Stmt::Defer(d) => {
                self.check_expr(&d.call, env, guards, loop_context);
            }
            Stmt::Send(s) => {
                self.obligations_total += 1;
                self.check_expr(&s.ch, env, guards, loop_context);
                self.check_expr(&s.val, env, guards, loop_context);

                if let Expr::Ident(id) = &*s.ch {
                    sends.push((id.name.clone(), s.line));
                    if closed_chans.contains(&id.name) {
                        self.diag(
                            DiagCategory::ChannelDeadlock,
                            Severity::Error,
                            &format!("send on closed channel `{}`", id.name),
                            s.line,
                        );
                    } else if env.vars.get(&id.name).map_or(false, |v| v.chan_cap.unwrap_or(0) > 0) {
                        // Buffered channel send
                        self.obligations_proved_safe += 1;
                    }
                }
            }
            Stmt::Recv(r) => {
                self.obligations_total += 1;
                self.check_expr(&r.ch, env, guards, loop_context);
                if let Expr::Ident(id) = &*r.ch {
                    recvs.push((id.name.clone(), r.line));
                    if env.vars.get(&id.name).map_or(false, |v| v.chan_cap.unwrap_or(0) > 0) {
                        self.obligations_proved_safe += 1;
                    }
                }
            }
            Stmt::Close(c) => {
                self.check_expr(&c.ch, env, guards, loop_context);
                if let Expr::Ident(id) = &*c.ch {
                    closed_chans.insert(id.name.clone());
                    if let Some(v) = env.vars.get_mut(&id.name) {
                        v.is_closed = true;
                    }
                }
            }
            Stmt::Block(b) => {
                self.analyze_block(b, env, guards, goroutines, sends, recvs, closed_chans, loop_context);
            }
            Stmt::Expr(e) => {
                self.check_expr(&e.expr, env, guards, loop_context);
            }
            _ => {}
        }
    }

    fn eval_nil_state(&self, expr: &Expr, env: &GoEnv, guards: &ActiveGuards) -> (bool, bool) {
        let e = unwrap_paren(expr);
        if is_known_non_nil(e) {
            return (true, false);
        }
        if is_known_nil(e) {
            return (false, true);
        }
        if let Some(key) = expr_field_or_ident_key(e) {
            let nn = guards.is_non_nil(&key) || env.vars.get(&key).map_or(false, |v| v.is_non_nil);
            let nl = !nn && env.vars.get(&key).map_or(false, |v| v.is_nil);
            return (nn, nl);
        }
        (false, false)
    }

    fn is_expr_known_non_zero(&self, expr: &Expr, env: &GoEnv, guards: &ActiveGuards) -> bool {
        let e = unwrap_paren(expr);
        if is_constant_non_zero(e) {
            return true;
        }
        if self.eval_expr_interval(e, env).is_non_zero() {
            return true;
        }
        if let Some(key) = expr_field_or_ident_key(e) {
            if guards.is_non_zero(&key) || env.is_non_zero(&key) {
                return true;
            }
        }
        if let Expr::Call(c) = e {
            if let Some((summary, _, _)) = self.resolve_summary(&c.func) {
                if summary.non_zero_return {
                    return true;
                }
                if summary
                    .return_interval
                    .as_ref()
                    .map_or(false, |iv| iv.min > 0 || iv.max < 0)
                {
                    return true;
                }
            }
        }
        false
    }

    fn apply_struct_init_fields(
        &mut self,
        base_key: &str,
        init_expr: &Expr,
        env: &mut GoEnv,
        guards: &mut ActiveGuards,
    ) {
        let mut inner = unwrap_paren(init_expr);
        while let Expr::Unary(u) = inner {
            if matches!(u.op, UnOp::Addr | UnOp::Deref) {
                inner = unwrap_paren(&u.operand);
            } else {
                break;
            }
        }
        if let Some(src_key) = expr_field_or_ident_key(inner) {
            if src_key != base_key {
                env.copy_prefix(base_key, &src_key);
            }
            return;
        }
        if let Expr::CompositeLit(cl) = inner {
            for elem in &cl.elems {
                if let Expr::KeyValue(k, v, _) = elem {
                    if let Some(field_name) = expr_field_or_ident_key(k) {
                        let full_key = format!("{base_key}.{field_name}");
                        let (is_non_nil, is_nil) = self.eval_nil_state(v, env, guards);
                        let is_slice = is_slice_init(v);
                        let is_float = is_float_expr(v);
                        let slice_len = extract_slice_len(v, env);
                        if !is_float {
                            let iv = self.eval_expr_interval(v, env);
                            env.set_interval(&full_key, iv);
                        }
                        if self.is_expr_known_non_zero(v, env, guards) {
                            env.add_non_eq(&full_key, 0);
                            guards.add(Guard::NonZero(full_key.clone()));
                        }
                        if let Some(aliased) = extract_len_alias_from_init(v, env) {
                            env.len_aliases.insert(full_key.clone(), aliased);
                        }
                        env.vars.insert(
                            full_key.clone(),
                            VarInfo {
                                ty: None,
                                is_non_nil,
                                is_nil,
                                is_pointer_or_interface: is_non_nil || is_nil,
                                is_slice,
                                slice_len,
                                is_chan: false,
                                chan_cap: None,
                                is_closed: false,
                                is_float,
                            },
                        );
                        self.apply_struct_init_fields(&full_key, v, env, guards);
                    }
                }
            }
        }
    }

    fn check_expr(
        &mut self,
        expr: &Expr,
        env: &GoEnv,
        guards: &ActiveGuards,
        loop_ctx: Option<&LoopContext>,
    ) {
        match expr {
            Expr::Ident(id) => {
                if let Some((base, field)) = id.name.rsplit_once('.') {
                    if env.vars.get(base).map_or(false, |v| v.is_nil && !v.is_non_nil)
                        && !guards.is_non_nil(base)
                    {
                        self.obligations_total += 1;
                        self.diag(
                            DiagCategory::NilDeref,
                            Severity::Error,
                            &format!("nil pointer dereference accessing `{base}.{field}`"),
                            id.line,
                        );
                    }
                }
            }
            Expr::Binary(b) => {
                if b.op == BinOp::And {
                    self.check_expr(&b.lhs, env, guards, loop_ctx);
                    let bg = self.extract_condition_guards_with_summaries(&b.lhs, env);
                    let mut rhs_env = env.clone();
                    self.refine_cond(&b.lhs, &mut rhs_env, true);
                    let mut rhs_guards = guards.clone();
                    for g in bg.positive {
                        rhs_guards.add(g);
                    }
                    self.check_expr(&b.rhs, &rhs_env, &rhs_guards, loop_ctx);
                    return;
                }
                if b.op == BinOp::Or {
                    self.check_expr(&b.lhs, env, guards, loop_ctx);
                    let bg = self.extract_condition_guards_with_summaries(&b.lhs, env);
                    let mut rhs_env = env.clone();
                    self.refine_cond(&b.lhs, &mut rhs_env, false);
                    let mut rhs_guards = guards.clone();
                    for g in bg.negative {
                        rhs_guards.add(g);
                    }
                    self.check_expr(&b.rhs, &rhs_env, &rhs_guards, loop_ctx);
                    return;
                }

                // Div-by-zero check on Div (/) and Mod (%)
                if matches!(b.op, BinOp::Div | BinOp::Mod) {
                    self.obligations_total += 1;
                    let op_name = if b.op == BinOp::Div { "division" } else { "modulo" };
                    let rhs_iv = self.eval_expr_interval(&b.rhs, env);
                    let mut handled = false;

                    if is_constant_zero(&b.rhs) {
                        self.diag(
                            DiagCategory::DivByZero,
                            Severity::Error,
                            &format!("{op_name} by constant zero"),
                            b.line,
                        );
                        handled = true;
                    } else if is_constant_non_zero(&b.rhs)
                        || rhs_iv.is_non_zero()
                        || self.is_expr_known_non_zero(&b.rhs, env, guards)
                    {
                        self.obligations_proved_safe += 1;
                        handled = true;
                    } else if let Some((div_vir, vir_vars)) = go_expr_to_smt_vir_and_vars(&b.rhs, env) {
                        let violation = VirExpr::Binary(
                            VirBinaryOp::Eq,
                            Box::new(div_vir),
                            Box::new(VirExpr::ConstInt(0, 64)),
                        );
                        if let Some(verdict) = self.verify_with_vir_smt(env, guards, &violation, &vir_vars) {
                            match verdict {
                                SolverVerdict::Pass => {
                                    self.obligations_proved_safe += 1;
                                    handled = true;
                                }
                                SolverVerdict::Fail { model } => {
                                    let witness = format_z3_witness(&vir_vars, &model);
                                    self.diag(
                                        DiagCategory::DivByZero,
                                        Severity::Error,
                                        &format!(
                                            "{op_name} by zero: divisor range [{}, {}] includes 0 [Z3 witness: {}]",
                                            rhs_iv.min, rhs_iv.max, witness
                                        ),
                                        b.line,
                                    );
                                    handled = true;
                                }
                                SolverVerdict::Warn { .. } => {}
                            }
                        }
                    }

                    if !handled {
                        if let Some(rhs_name) = expr_field_or_ident_key(&b.rhs) {
                            if guards.is_non_zero(&rhs_name) || env.is_non_zero(&rhs_name) {
                                self.obligations_proved_safe += 1;
                            } else {
                                self.diag(
                                    DiagCategory::DivByZero,
                                    Severity::Warning,
                                    &format!("{op_name} by `{rhs_name}` may divide by zero without non-zero guard"),
                                    b.line,
                                );
                            }
                        } else {
                            // General RHS expression without bounded variables
                            self.obligations_proved_safe += 1;
                        }
                    }
                }

                self.check_expr(&b.lhs, env, guards, loop_ctx);
                self.check_expr(&b.rhs, env, guards, loop_ctx);
            }
            Expr::Unary(u) => {
                // Pointer dereference check (*p or *s.data)
                if u.op == UnOp::Deref {
                    self.obligations_total += 1;
                    if let Some(key) = expr_field_or_ident_key(&u.operand) {
                        let base_is_nil = key.rsplit_once('.').map_or(false, |(base, _)| {
                            env.vars.get(base).map_or(false, |v| v.is_nil && !v.is_non_nil)
                                && !guards.is_non_nil(base)
                        });
                        if base_is_nil {
                            self.diag(
                                DiagCategory::NilDeref,
                                Severity::Error,
                                &format!("nil pointer dereference on `{key}` (assigned or defaulted to nil)"),
                                u.line,
                            );
                        } else if guards.is_non_nil(&key) || env.vars.get(&key).map_or(false, |v| v.is_non_nil) {
                            self.obligations_proved_safe += 1;
                        } else if env.vars.get(&key).map_or(false, |v| v.is_nil) {
                            self.diag(
                                DiagCategory::NilDeref,
                                Severity::Error,
                                &format!("nil pointer dereference on `{key}` (assigned or defaulted to nil)"),
                                u.line,
                            );
                        } else {
                            self.diag(
                                DiagCategory::NilDeref,
                                Severity::Warning,
                                &format!("potential nil pointer dereference on `{key}` without prior nil check"),
                                u.line,
                            );
                        }
                    } else {
                        self.obligations_proved_safe += 1;
                    }
                }
                self.check_expr(&u.operand, env, guards, loop_ctx);
            }
            Expr::Field(f) => {
                // Selector dereference: p.field when p is a pointer/interface
                if let Some(base_key) = expr_selector_base_key(&f.base) {
                    let is_ptr = env.vars.get(&base_key).map_or(false, |v| v.is_pointer_or_interface);
                    if is_ptr {
                        self.obligations_total += 1;
                        if guards.is_non_nil(&base_key) || env.vars.get(&base_key).map_or(false, |v| v.is_non_nil) {
                            self.obligations_proved_safe += 1;
                        } else if env.vars.get(&base_key).map_or(false, |v| v.is_nil) {
                            self.diag(
                                DiagCategory::NilDeref,
                                Severity::Error,
                                &format!("nil pointer dereference accessing `{base_key}.{}`", f.name),
                                f.line,
                            );
                        } else {
                            self.diag(
                                DiagCategory::NilDeref,
                                Severity::Warning,
                                &format!("potential nil pointer dereference on `{base_key}` accessing field `{}`", f.name),
                                f.line,
                            );
                        }
                    }
                }
                self.check_expr(&f.base, env, guards, loop_ctx);
            }
            Expr::Index(idx) => {
                let slice_name = index_container_key(&idx.base);
                // C2: Go map indexing `m[k]` never panics on missing keys
                let is_map = slice_name
                    .as_ref()
                    .and_then(|s| env.vars.get(s))
                    .map_or(false, |v| matches!(v.ty, Some(Type::Map(..))))
                    || matches!(&*idx.index, Expr::Literal(Literal::Str(..)))
                    || slice_name.as_deref().map_or(false, |s| {
                        let tail = s.rsplit('.').next().unwrap_or(s);
                        tail.ends_with("Map") || tail.ends_with("_map") || tail == "storage" || tail == "cache"
                    });
                if is_map {
                    self.check_expr(&idx.base, env, guards, loop_ctx);
                    self.check_expr(&idx.index, env, guards, loop_ctx);
                    return;
                }
                self.obligations_total += 1;
                // A row of a fully initialised matrix carries its own length fact.
                let row_root = match unwrap_paren(&idx.base) {
                    Expr::Index(inner) => index_container_key(&inner.base)
                        .filter(|root| env.row_len.contains_key(root)),
                    _ => None,
                };
                let row_fact = row_root
                    .as_ref()
                    .and_then(|root| env.row_len.get(root).cloned());
                let known_len = slice_name
                    .as_ref()
                    .and_then(|s| env.vars.get(s).and_then(|v| v.slice_len))
                    .or_else(|| match &row_fact {
                        Some((bound, off)) if bound.is_empty() && *off >= 0 => Some(*off as usize),
                        _ => None,
                    });
                let idx_iv = self.eval_expr_interval(&idx.index, env);
                let mut handled = false;

                // Check literal constant index first
                if let Some(val) = eval_const_int(&idx.index) {
                    if val < 0 {
                        self.diag(
                            DiagCategory::SlicePanic,
                            Severity::Error,
                            &format!("negative slice index {val} will panic"),
                            idx.line,
                        );
                    } else if let Some(ext) = known_len {
                        if (val as usize) >= ext {
                            self.diag(
                                DiagCategory::SlicePanic,
                                Severity::Error,
                                &format!("slice index out of bounds: index {val} >= known length {ext}"),
                                idx.line,
                            );
                        } else {
                            self.obligations_proved_safe += 1;
                        }
                    } else {
                        // No length fact at all: a constant index is only in range when a
                        // guard proves the container non-empty, otherwise `s[0]` panics on an
                        // empty slice.
                        let inside = slice_name.as_deref().map_or(false, |s| {
                            val == 0
                                && (loop_ctx.map_or(false, |c| c.range_slices.contains(s))
                                    || guards.is_len_nonzero(s)
                                    || env
                                        .len_offsets
                                        .get(s)
                                        .map_or(false, |(bound, off)| {
                                            !bound.is_empty() && *off >= 1
                                        }))
                        });
                        if inside {
                            self.obligations_proved_safe += 1;
                        } else {
                            self.diag(
                                DiagCategory::SlicePanic,
                                Severity::Warning,
                                &format!(
                                    "slice index `{}[{val}]` without bounds check against len({})",
                                    slice_name.as_deref().unwrap_or("s"),
                                    slice_name.as_deref().unwrap_or("s")
                                ),
                                idx.line,
                            );
                        }
                    }
                    handled = true;
                } else if let Some(ext) = known_len {
                    if let Some((idx_vir, vir_vars)) = go_expr_to_smt_vir_and_vars(&idx.index, env) {
                        let lt_zero = VirExpr::Binary(
                            VirBinaryOp::Lt,
                            Box::new(idx_vir.clone()),
                            Box::new(VirExpr::ConstInt(0, 64)),
                        );
                        let ge_ext = VirExpr::Binary(
                            VirBinaryOp::Ge,
                            Box::new(idx_vir),
                            Box::new(VirExpr::ConstInt(ext as i128, 64)),
                        );
                        let violation = VirExpr::Binary(
                            VirBinaryOp::Or,
                            Box::new(lt_zero),
                            Box::new(ge_ext),
                        );
                        if let Some(verdict) = self.verify_with_vir_smt(env, guards, &violation, &vir_vars) {
                            match verdict {
                                SolverVerdict::Pass => {
                                    self.obligations_proved_safe += 1;
                                    handled = true;
                                }
                                SolverVerdict::Fail { model } => {
                                    let witness = format_z3_witness(&vir_vars, &model);
                                    let msg = if idx_iv.min < 0 {
                                        format!(
                                            "slice index underflow: index can be negative (bound {ext}) [Z3 witness: {witness}]"
                                        )
                                    } else {
                                        format!(
                                            "slice index out of bounds: index exceeds bound {ext} [Z3 witness: {witness}]"
                                        )
                                    };
                                    self.diag(
                                        DiagCategory::SlicePanic,
                                        Severity::Error,
                                        &msg,
                                        idx.line,
                                    );
                                    handled = true;
                                }
                                SolverVerdict::Warn { .. } => {}
                            }
                        }
                    }
                    if !handled {
                        if idx_iv.is_constant() {
                            if idx_iv.min < 0 {
                                self.diag(
                                    DiagCategory::SlicePanic,
                                    Severity::Error,
                                    &format!("negative slice index {} will panic", idx_iv.min),
                                    idx.line,
                                );
                                handled = true;
                            } else if (idx_iv.min as usize) >= ext {
                                self.diag(
                                    DiagCategory::SlicePanic,
                                    Severity::Error,
                                    &format!("slice index out of bounds: index {} >= known length {}", idx_iv.min, ext),
                                    idx.line,
                                );
                                handled = true;
                            } else {
                                self.obligations_proved_safe += 1;
                                handled = true;
                            }
                        } else if idx_iv.min >= 0
                            && idx_iv.max < INTERVAL_MAX
                            && (idx_iv.max as usize) < ext
                        {
                            self.obligations_proved_safe += 1;
                            handled = true;
                        }
                    }
                } else if let Some(i_name) = expr_field_or_ident_key(&idx.index) {
                    // Unknown slice extent: if the index variable has bounded negative values, check underflow with Z3
                    if idx_iv.has_non_trivial_bounds() && idx_iv.min < 0 {
                        if let Some((idx_vir, vir_vars)) = go_expr_to_smt_vir_and_vars(&idx.index, env) {
                            let violation = VirExpr::Binary(
                                VirBinaryOp::Lt,
                                Box::new(idx_vir),
                                Box::new(VirExpr::ConstInt(0, 64)),
                            );
                            if let Some(SolverVerdict::Fail { model }) =
                                self.verify_with_vir_smt(env, guards, &violation, &vir_vars)
                            {
                                let witness = format_z3_witness(&vir_vars, &model);
                                self.diag(
                                    DiagCategory::SlicePanic,
                                    Severity::Error,
                                    &format!(
                                        "slice index underflow on `{}[{}]`: negative index reachable [Z3 witness: {}]",
                                        slice_name.as_deref().unwrap_or("s"),
                                        i_name,
                                        witness
                                    ),
                                    idx.line,
                                );
                                handled = true;
                            }
                        }
                    }
                }

                if !handled {
                    if let Some(i_name) = expr_field_or_ident_key(&idx.index) {
                        let is_guarded = if let Some(ref s) = slice_name {
                            is_index_guarded_for_slice(&i_name, s, idx_iv.clone(), env, guards, loop_ctx)
                                // A `uint8`/`byte` index is at most 255, so it fits any
                                // container with at least 256 elements.
                                || (known_len.map_or(false, |ext| ext >= 256)
                                    && expr_is_uint8(&idx.index, env))
                                // A proven index interval inside a known extent.
                                || (idx_iv.min >= 0
                                    && idx_iv.max < INTERVAL_MAX
                                    && known_len.map_or(false, |ext| {
                                        (idx_iv.max as i128) < ext as i128
                                    }))
                                // Square matrix: every row has the same length as the matrix
                                // itself, so a bound proved against the matrix covers the row.
                                || row_root.as_ref().map_or(false, |root| {
                                    match (&row_fact, env.len_offsets.get(root)) {
                                        (Some((rb, ro)), Some((mb, mo)))
                                            if !rb.is_empty() && rb == mb && ro == mo =>
                                        {
                                            is_index_guarded_for_slice(
                                                &i_name, root, idx_iv, env, guards, loop_ctx,
                                            )
                                        }
                                        _ => false,
                                    }
                                })
                                // `m[i][n]` where every row has length `n + k`, k >= 1.
                                || row_fact.as_ref().map_or(false, |(rb, ro)| {
                                    !rb.is_empty() && rb == &i_name && *ro >= 1
                                })
                        } else {
                            false
                        };

                        if is_guarded {
                            self.obligations_proved_safe += 1;
                        } else {
                            self.diag(
                                DiagCategory::SlicePanic,
                                Severity::Warning,
                                &format!(
                                    "slice index `{}[{}]` without bounds check against len({})",
                                    slice_name.as_deref().unwrap_or("s"),
                                    i_name,
                                    slice_name.as_deref().unwrap_or("s")
                                ),
                                idx.line,
                            );
                        }
                    } else {
                        // A non-identifier index expression needs its own bound: an interval
                        // inside a known extent, an affine offset of a bounded variable, a
                        // residue below this slice's length, a one-sided clamp, or
                        // `len(s)-k`.  With no container name nothing can be established.
                        let proved = slice_name.as_deref().map_or(false, |s| {
                            self.index_lower_ok(&idx.index, env, guards)
                                && self.index_upper_bounded(
                                    &idx.index, s, known_len, env, guards, loop_ctx,
                                )
                        });
                        if proved {
                            self.obligations_proved_safe += 1;
                        } else {
                            self.diag(
                                DiagCategory::SlicePanic,
                                Severity::Warning,
                                &format!(
                                    "slice index `{}[{}]` without bounds check against len({})",
                                    slice_name.as_deref().unwrap_or("s"),
                                    format_index_expr(&idx.index),
                                    slice_name.as_deref().unwrap_or("s")
                                ),
                                idx.line,
                            );
                        }
                    }
                }

                self.check_expr(&idx.base, env, guards, loop_ctx);
                self.check_expr(&idx.index, env, guards, loop_ctx);
            }
            Expr::Slice(s) => {
                self.check_expr(&s.base, env, guards, loop_ctx);
                if let Some(ref l) = s.low { self.check_expr(l, env, guards, loop_ctx); }
                if let Some(ref h) = s.high { self.check_expr(h, env, guards, loop_ctx); }
                if let Some(ref m) = s.max { self.check_expr(m, env, guards, loop_ctx); }
            }
            Expr::Call(c) => {
                // Skip generic type-argument indexing `fnName[T](...)` as a slice index
                let is_generic_inst = if let Expr::Index(idx) = unwrap_paren(&c.func) {
                    if let Some(base_name) = expr_field_or_ident_key(&idx.base) {
                        !env.vars.contains_key(&base_name)
                    } else {
                        false
                    }
                } else {
                    false
                };
                if !is_generic_inst {
                    self.check_expr(&c.func, env, guards, loop_ctx);
                }
                for a in &c.args { self.check_expr(a, env, guards, loop_ctx); }
            }
            Expr::TypeAssert(t) => {
                self.check_expr(&t.base, env, guards, loop_ctx);
            }
            Expr::CompositeLit(cl) => {
                for e in &cl.elems { self.check_expr(e, env, guards, loop_ctx); }
            }
            Expr::KeyValue(k, v, _) => {
                self.check_expr(k, env, guards, loop_ctx);
                self.check_expr(v, env, guards, loop_ctx);
            }
            Expr::Paren(p) => {
                self.check_expr(p, env, guards, loop_ctx);
            }
            _ => {}
        }
    }

    /// The index expression can never be negative.
    fn index_lower_ok(&self, e: &Expr, env: &GoEnv, guards: &ActiveGuards) -> bool {
        if self.eval_expr_interval(e, env).min >= 0 {
            return true;
        }
        // A `uint8`/`byte`-typed expression is never negative: unsigned arithmetic wraps.
        if expr_is_uint8(e, env) {
            return true;
        }
        // `x % d` stays non-negative only when `x` does (Go keeps the dividend's sign).
        if let Expr::Binary(b) = unwrap_paren(e) {
            if b.op == BinOp::Mod && self.eval_expr_interval(&b.lhs, env).min >= 0 {
                return true;
            }
        }
        if let Some((name, k)) = index_len_minus_offset(e) {
            // `len(x) - k >= 0` follows once `len(x) >= k` is known, also through a
            // `n := len(x)` alias that a forward guard bounded.
            if len_at_least(&name, k, env, guards) {
                return true;
            }
        }
        // An unsigned value is never negative by its type.
        if let Some(key) = expr_field_or_ident_key(e) {
            if env.vars.get(&key).map_or(false, |v| is_unsigned_type(&v.ty)) {
                return true;
            }
            if guards.is_non_negative(&key) {
                return true;
            }
        }
        // A modulo dividend that is known non-negative keeps its residue non-negative.
        if let Expr::Binary(b) = unwrap_paren(e) {
            if b.op == BinOp::Mod {
                if let Some(key) = expr_field_or_ident_key(&b.lhs) {
                    if guards.is_non_negative(&key)
                        || env.vars.get(&key).map_or(false, |v| is_unsigned_type(&v.ty))
                    {
                        return true;
                    }
                }
            }
        }
        if let Some((is_min, args)) = clamp_args(e) {
            if is_min {
                return args.iter().all(|a| self.index_lower_ok(a, env, guards));
            }
            return args.iter().any(|a| self.index_lower_ok(a, env, guards));
        }
        false
    }

    /// The index expression is strictly below `len(slice)`.
    fn index_upper_bounded(
        &self,
        e: &Expr,
        slice: &str,
        known_len: Option<usize>,
        env: &GoEnv,
        guards: &ActiveGuards,
        loop_ctx: Option<&LoopContext>,
    ) -> bool {
        if let Some((name, k)) = index_len_minus_offset(e) {
            if name == slice && k >= 1 {
                if known_len.map_or(false, |ext| ext >= k as usize) {
                    return true;
                }
                if len_at_least(slice, k, env, guards) {
                    return true;
                }
            }
        }
        if let Some(k) = eval_const_int(e) {
            return known_len.map_or(false, |ext| k >= 0 && (k as usize) < ext);
        }
        // A `uint8`-typed index is at most 255 (unsigned arithmetic wraps), so any container
        // with at least 256 elements holds it.
        if known_len.map_or(false, |ext| ext >= 256) && expr_is_uint8(e, env) {
            return true;
        }
        if let Some((v, d)) = index_affine_offset(e) {
            if d <= 0 && (guards.is_bounded(&v, slice) || loop_bound(loop_ctx, &v, slice)) {
                return true;
            }
            if d > 0 && loop_slack(loop_ctx, &v, slice) >= d {
                return true;
            }
        }
        // `len(s) / k` with k >= 2: a slice's own half-way (or finer) position never
        // reaches the end.  `len(slice) == v` is recorded, and `v >= 1` gives
        // `v/k <= v-1 < len(slice)`.
        if let Expr::Binary(b) = unwrap_paren(e) {
            if b.op == BinOp::Div {
                if let (Some(k), Some(v)) = (eval_const_int(&b.rhs), expr_field_or_ident_key(&b.lhs)) {
                    if k >= 2 {
                        if let Some((bound, off)) = env.len_offsets.get(slice) {
                            if bound == &v && *off == 0 {
                                let iv = env.get_interval(&v);
                                if iv.min >= 1 {
                                    return true;
                                }
                                if guards.is_non_zero(&v) && guards.is_non_negative(&v) {
                                    return true;
                                }
                            }
                        }
                    }
                }
            }
        }
        // `(x % a) / b` with positive constants: at most (a-1)/b, and at most
        // x's own proven upper bound divided by b when x is non-negative.
        if let Expr::Binary(b) = unwrap_paren(e) {
            if b.op == BinOp::Div {
                if let Some(div) = eval_const_int(&b.rhs) {
                    if div > 0 {
                        if let Some(inner) = modulo_inner_const(&b.lhs) {
                            let mut upper = inner - 1;
                            let dividend = match unwrap_paren(&b.lhs) {
                                Expr::Binary(m) if m.op == BinOp::Mod => Some(&m.lhs),
                                _ => None,
                            };
                            if let Some(d) = dividend {
                                let iv = self.eval_expr_interval(d, env);
                                // Go's `%` keeps the dividend's sign, so a quotient
                                // bound from x's maximum only holds when x >= 0.
                                if iv.min >= 0 && iv.max < upper {
                                    upper = iv.max;
                                }
                            }
                            let bound = upper / div;
                            if known_len.map_or(false, |ext| (bound as usize) < ext) {
                                return true;
                            }
                        }
                    }
                }
            }
        }
        if let Some(mb) = modulo_upper_bound(e, env) {
            match mb {
                ModBound::Constant(k) => {
                    if let Some(ext) = known_len {
                        if k > 0 && (k as usize) <= ext {
                            return true;
                        }
                    }
                }
                ModBound::ByLengthOf(t) => {
                    if t == slice {
                        return true;
                    }
                    if let (Some(a), Some(b)) =
                        (env.len_offsets.get(&t), env.len_offsets.get(slice))
                    {
                        if a == b {
                            return true;
                        }
                    }
                }
                ModBound::ByName(key) => {
                    if let Some((bound, off)) = env.len_offsets.get(slice) {
                        if bound == &key && *off == 0 {
                            return true;
                        }
                    }
                    if let (Some(a), Some(b)) =
                        (env.len_offsets.get(&key), env.len_offsets.get(slice))
                    {
                        if a == b {
                            return true;
                        }
                    }
                }
            }
        }
        if let Some((is_min, args)) = clamp_args(e) {
            let mut any = false;
            let mut all = true;
            for a in &args {
                let ok = self.index_upper_bounded(a, slice, known_len, env, guards, loop_ctx);
                any |= ok;
                all &= ok;
            }
            return if is_min { any } else { all };
        }
        let iv = self.eval_expr_interval(e, env);
        known_len.map_or(false, |ext| {
            iv.min >= 0 && iv.max < INTERVAL_MAX && (iv.max as usize) < ext
        })
    }

    fn eval_expr_interval(&self, expr: &Expr, env: &GoEnv) -> Interval {
        match expr {
            Expr::Literal(Literal::Int(v, _)) => {
                Interval::point((*v).clamp(INTERVAL_MIN, INTERVAL_MAX))
            }
            // `1e3` is an untyped float constant denoting the integer 1000.
            Expr::Literal(Literal::Float(f, _)) => const_int_from_float(*f)
                .map(|v| Interval::point(v.clamp(INTERVAL_MIN, INTERVAL_MAX)))
                .unwrap_or_else(Interval::unknown),
            Expr::Ident(id) => env.get_interval(&id.name),
            Expr::Field(_) => {
                if let Some(key) = expr_field_or_ident_key(expr) {
                    env.get_interval(&key)
                } else {
                    Interval::unknown()
                }
            }
            Expr::Paren(inner) => self.eval_expr_interval(inner, env),
            Expr::Unary(u) if u.op == UnOp::Neg => {
                let iv = self.eval_expr_interval(&u.operand, env);
                let min = if iv.max >= INTERVAL_MAX {
                    INTERVAL_MIN
                } else {
                    (-iv.max).max(INTERVAL_MIN)
                };
                let max = if iv.min <= INTERVAL_MIN {
                    INTERVAL_MAX
                } else {
                    (-iv.min).min(INTERVAL_MAX)
                };
                Interval::new(min, max)
            }
            Expr::Binary(b) => {
                let l = self.eval_expr_interval(&b.lhs, env);
                let r = self.eval_expr_interval(&b.rhs, env);
                match b.op {
                    BinOp::Add => l.add(&r),
                    BinOp::Sub => l.sub(&r),
                    BinOp::Mul => l.mul(&r),
                    BinOp::Div => {
                        if r.is_constant() && r.min != 0 {
                            if l.min > INTERVAL_MIN && l.max < INTERVAL_MAX {
                                let a = l.min / r.min;
                                let c = l.max / r.min;
                                Interval::new(a.min(c).max(INTERVAL_MIN), a.max(c).min(INTERVAL_MAX))
                            } else if l.min >= 0 && r.min > 0 {
                                Interval::new(l.min / r.min, INTERVAL_MAX)
                            } else {
                                Interval::unknown()
                            }
                        } else {
                            Interval::unknown()
                        }
                    }
                    BinOp::Mod => {
                        if r.is_constant() && r.min > 0 {
                            if l.is_constant() {
                                Interval::point(l.min % r.min)
                            } else if l.min >= 0 {
                                Interval::new(0, r.min - 1)
                            } else {
                                Interval::new(-(r.min - 1), r.min - 1)
                            }
                        } else {
                            Interval::unknown()
                        }
                    }
                    BinOp::BitAnd => {
                        if l.is_constant() && r.is_constant() {
                            Interval::point((l.min & r.min).clamp(INTERVAL_MIN, INTERVAL_MAX))
                        } else if r.min >= 0 && r.max < INTERVAL_MAX {
                            if l.min >= 0 && l.max < INTERVAL_MAX {
                                Interval::new(0, l.max.min(r.max))
                            } else {
                                Interval::new(0, r.max)
                            }
                        } else if l.min >= 0 && l.max < INTERVAL_MAX {
                            Interval::new(0, l.max)
                        } else if l.min >= 0 && r.min >= 0 {
                            Interval::new(0, INTERVAL_MAX)
                        } else {
                            Interval::unknown()
                        }
                    }
                    BinOp::BitClear => {
                        if l.is_constant() && r.is_constant() {
                            Interval::point((l.min & !r.min).clamp(INTERVAL_MIN, INTERVAL_MAX))
                        } else if l.min >= 0 && l.max < INTERVAL_MAX {
                            Interval::new(0, l.max)
                        } else if l.min >= 0 {
                            Interval::new(0, INTERVAL_MAX)
                        } else {
                            Interval::unknown()
                        }
                    }
                    BinOp::BitOr => {
                        if l.is_constant() && r.is_constant() {
                            Interval::point((l.min | r.min).clamp(INTERVAL_MIN, INTERVAL_MAX))
                        } else if l.min >= 0 && r.min >= 0 && l.max < INTERVAL_MAX && r.max < INTERVAL_MAX {
                            let hi = next_pow2_minus_1((l.max | r.max) as u64);
                            Interval::new(l.min.max(r.min), hi.min(INTERVAL_MAX))
                        } else if l.min >= 0 && r.min >= 0 {
                            Interval::new(l.min.max(r.min), INTERVAL_MAX)
                        } else {
                            Interval::unknown()
                        }
                    }
                    BinOp::BitXor => {
                        if l.is_constant() && r.is_constant() {
                            Interval::point((l.min ^ r.min).clamp(INTERVAL_MIN, INTERVAL_MAX))
                        } else if l.min >= 0 && r.min >= 0 && l.max < INTERVAL_MAX && r.max < INTERVAL_MAX {
                            let hi = next_pow2_minus_1((l.max | r.max) as u64);
                            Interval::new(0, hi.min(INTERVAL_MAX))
                        } else if l.min >= 0 && r.min >= 0 {
                            Interval::new(0, INTERVAL_MAX)
                        } else {
                            Interval::unknown()
                        }
                    }
                    BinOp::Shl => {
                        if l.is_constant() && r.is_constant() && r.min >= 0 && r.min < 62 {
                            Interval::point((l.min << r.min).clamp(INTERVAL_MIN, INTERVAL_MAX))
                        } else if l.min >= 0 && l.max < INTERVAL_MAX && r.min >= 0 && r.max < 30 {
                            let lo = (l.min << r.min).clamp(0, INTERVAL_MAX);
                            let hi = (l.max << r.max).clamp(0, INTERVAL_MAX);
                            Interval::new(lo, hi)
                        } else {
                            Interval::unknown()
                        }
                    }
                    BinOp::Shr => {
                        if l.is_constant() && r.is_constant() && r.min >= 0 && r.min < 62 {
                            Interval::point((l.min >> r.min).clamp(INTERVAL_MIN, INTERVAL_MAX))
                        } else if l.min >= 0 && r.min >= 0 && r.max < 62 {
                            let lo = l.min >> r.max;
                            let hi = if l.max < INTERVAL_MAX {
                                l.max >> r.min
                            } else {
                                INTERVAL_MAX
                            };
                            Interval::new(lo, hi)
                        } else {
                            Interval::unknown()
                        }
                    }
                    _ => Interval::unknown(),
                }
            }
            Expr::Call(c) => {
                if let Expr::Ident(fn_id) = unwrap_paren(&c.func) {
                    if fn_id.name == "len" || fn_id.name == "builtin.len" {
                        if let Some(s_key) = c.args.first().and_then(expr_field_or_ident_key) {
                            if let Some(known_len) = env.vars.get(&s_key).and_then(|v| v.slice_len) {
                                return Interval::point((known_len as i64).min(INTERVAL_MAX));
                            }
                            // A length is never negative even when its extent is unknown.
                            return Interval::new(0, INTERVAL_MAX);
                            if let Some(len_iv) = env.len_intervals.get(&s_key) {
                                return len_iv.clone();
                            }
                        }
                        return Interval::unknown();
                    }
                }
                if let Some((summary, _, _)) = self.resolve_summary(&c.func) {
                    if let Some(ref ret_iv) = summary.return_interval {
                        return Interval::new(
                            (ret_iv.min as i64).max(INTERVAL_MIN),
                            (ret_iv.max as i64).min(INTERVAL_MAX),
                        );
                    }
                }
                Interval::unknown()
            }
            _ => Interval::unknown(),
        }
    }

    fn refine_cond(&self, cond: &Expr, env: &mut GoEnv, is_true: bool) {
        match cond {
            Expr::Paren(inner) => self.refine_cond(inner, env, is_true),
            Expr::Unary(u) if u.op == UnOp::Not => {
                self.refine_cond(&u.operand, env, !is_true);
            }
            Expr::Call(c) => {
                if is_true {
                    if let Some((summary, has_recv, fn_name)) = self.resolve_summary(&c.func) {
                        for &(param_idx, ref bound_iv, nz) in &summary.guard_constraints {
                            let arg_idx = if has_recv {
                                param_idx.checked_sub(1)
                            } else {
                                Some(param_idx)
                            };
                            if let Some(arg_expr) = arg_idx.and_then(|i| c.args.get(i)) {
                                if let Some(arg_key) = expr_field_or_ident_key(arg_expr) {
                                    if !env.vars.get(&arg_key).map_or(false, |v| v.is_float) {
                                        let mut cur = env.get_interval(&arg_key);
                                        if bound_iv.min > INTERVAL_MIN as i128 {
                                            cur.min = cur.min.max((bound_iv.min as i64).max(INTERVAL_MIN));
                                        }
                                        if bound_iv.max < INTERVAL_MAX as i128 {
                                            cur.max = cur.max.min((bound_iv.max as i64).min(INTERVAL_MAX));
                                        }
                                        env.set_interval(&arg_key, cur);
                                        if nz || bound_iv.min > 0 || bound_iv.max < 0 {
                                            env.add_non_eq(&arg_key, 0);
                                        }
                                    }
                                }
                            }
                        }
                        if let Some(nz_params) = self.nonzero_guard_params.get(fn_name) {
                            for &param_idx in nz_params {
                                let arg_idx = if has_recv {
                                    param_idx.checked_sub(1)
                                } else {
                                    Some(param_idx)
                                };
                                if let Some(arg_expr) = arg_idx.and_then(|i| c.args.get(i)) {
                                    if let Some(arg_key) = expr_field_or_ident_key(arg_expr) {
                                        env.add_non_eq(&arg_key, 0);
                                    }
                                }
                            }
                        }
                    }
                }
            }
            Expr::Binary(b) => match b.op {
                BinOp::And if is_true => {
                    self.refine_cond(&b.lhs, env, true);
                    self.refine_cond(&b.rhs, env, true);
                }
                BinOp::Or if !is_true => {
                    self.refine_cond(&b.lhs, env, false);
                    self.refine_cond(&b.rhs, env, false);
                }
                BinOp::Lt => self.refine_lt(&b.lhs, &b.rhs, env, is_true),
                BinOp::Le => self.refine_le(&b.lhs, &b.rhs, env, is_true),
                BinOp::Gt => self.refine_lt(&b.rhs, &b.lhs, env, is_true),
                BinOp::Ge => self.refine_le(&b.rhs, &b.lhs, env, is_true),
                BinOp::Eq => {
                    if is_true {
                        self.refine_eq(&b.lhs, &b.rhs, env);
                    } else {
                        self.refine_ne(&b.lhs, &b.rhs, env);
                    }
                }
                BinOp::Ne => {
                    if is_true {
                        self.refine_ne(&b.lhs, &b.rhs, env);
                    } else {
                        self.refine_eq(&b.lhs, &b.rhs, env);
                    }
                }
                _ => {}
            },
            _ => {}
        }
    }

    fn refine_lt(&self, lhs: &Expr, rhs: &Expr, env: &mut GoEnv, is_true: bool) {
        let l = self.eval_expr_interval(lhs, env);
        let r = self.eval_expr_interval(rhs, env);
        if let Some(lhs_key) = expr_field_or_ident_key(lhs) {
            if !env.vars.get(&lhs_key).map_or(false, |v| v.is_float) {
                let mut cur = env.get_interval(&lhs_key);
                if is_true {
                    if r.max < INTERVAL_MAX {
                        cur.max = cur.max.min(r.max.saturating_sub(1));
                    }
                    if let Some(s) = extract_len_call_target(rhs) {
                        env.len_aliases.insert(lhs_key.clone(), s);
                    }
                } else if r.min > INTERVAL_MIN {
                    cur.min = cur.min.max(r.min);
                }
                env.set_interval(&lhs_key, cur);
            }
        }
        if let Some(rhs_key) = expr_field_or_ident_key(rhs) {
            if !env.vars.get(&rhs_key).map_or(false, |v| v.is_float) {
                let mut cur = env.get_interval(&rhs_key);
                if is_true {
                    if l.min > INTERVAL_MIN {
                        cur.min = cur.min.max(l.min.saturating_add(1));
                    }
                } else if l.max < INTERVAL_MAX {
                    cur.max = cur.max.min(l.max);
                    if let Some(s) = extract_len_call_target(lhs) {
                        env.len_aliases.insert(rhs_key.clone(), s);
                    }
                }
                env.set_interval(&rhs_key, cur);
            }
        }
        // Refine len(s) bounds when compared with a constant
        if let Some(s_key) = extract_len_call_target(lhs) {
            let mut cur = env
                .len_intervals
                .get(&s_key)
                .cloned()
                .unwrap_or_else(|| Interval::new(0, INTERVAL_MAX));
            if is_true {
                if r.max < INTERVAL_MAX {
                    cur.max = cur.max.min(r.max.saturating_sub(1));
                }
            } else if r.min > INTERVAL_MIN {
                cur.min = cur.min.max(r.min);
            }
            env.len_intervals.insert(s_key, cur);
        }
        if let Some(s_key) = extract_len_call_target(rhs) {
            let mut cur = env
                .len_intervals
                .get(&s_key)
                .cloned()
                .unwrap_or_else(|| Interval::new(0, INTERVAL_MAX));
            if is_true {
                if l.min > INTERVAL_MIN {
                    cur.min = cur.min.max(l.min.saturating_add(1)).max(0);
                }
            } else if l.max < INTERVAL_MAX {
                cur.max = cur.max.min(l.max);
            }
            env.len_intervals.insert(s_key, cur);
        }
    }

    fn refine_le(&self, lhs: &Expr, rhs: &Expr, env: &mut GoEnv, is_true: bool) {
        let l = self.eval_expr_interval(lhs, env);
        let r = self.eval_expr_interval(rhs, env);
        if let Some(lhs_key) = expr_field_or_ident_key(lhs) {
            if !env.vars.get(&lhs_key).map_or(false, |v| v.is_float) {
                let mut cur = env.get_interval(&lhs_key);
                if is_true {
                    if r.max < INTERVAL_MAX {
                        cur.max = cur.max.min(r.max);
                    }
                    if let Some(s) = extract_len_call_target(rhs) {
                        env.len_aliases.insert(lhs_key.clone(), s);
                    }
                } else if r.min > INTERVAL_MIN {
                    cur.min = cur.min.max(r.min.saturating_add(1));
                }
                env.set_interval(&lhs_key, cur);
            }
        }
        if let Some(rhs_key) = expr_field_or_ident_key(rhs) {
            if !env.vars.get(&rhs_key).map_or(false, |v| v.is_float) {
                let mut cur = env.get_interval(&rhs_key);
                if is_true {
                    if l.min > INTERVAL_MIN {
                        cur.min = cur.min.max(l.min);
                    }
                } else if l.max < INTERVAL_MAX {
                    cur.max = cur.max.min(l.max.saturating_sub(1));
                    if let Some(s) = extract_len_call_target(lhs) {
                        env.len_aliases.insert(rhs_key.clone(), s);
                    }
                }
                env.set_interval(&rhs_key, cur);
            }
        }
        if let Some(s_key) = extract_len_call_target(lhs) {
            let mut cur = env
                .len_intervals
                .get(&s_key)
                .cloned()
                .unwrap_or_else(|| Interval::new(0, INTERVAL_MAX));
            if is_true {
                if r.max < INTERVAL_MAX {
                    cur.max = cur.max.min(r.max);
                }
            } else if r.min > INTERVAL_MIN {
                cur.min = cur.min.max(r.min.saturating_add(1)).max(0);
            }
            env.len_intervals.insert(s_key, cur);
        }
        if let Some(s_key) = extract_len_call_target(rhs) {
            let mut cur = env
                .len_intervals
                .get(&s_key)
                .cloned()
                .unwrap_or_else(|| Interval::new(0, INTERVAL_MAX));
            if is_true {
                if l.min > INTERVAL_MIN {
                    cur.min = cur.min.max(l.min).max(0);
                }
            } else if l.max < INTERVAL_MAX {
                cur.max = cur.max.min(l.max.saturating_sub(1));
            }
            env.len_intervals.insert(s_key, cur);
        }
    }

    fn refine_eq(&self, lhs: &Expr, rhs: &Expr, env: &mut GoEnv) {
        if is_nil_expr(unwrap_paren(rhs)) {
            if let Some(key) = expr_field_or_ident_key(lhs) {
                if let Some(info) = env.vars.get_mut(&key) {
                    info.is_non_nil = false;
                }
            }
            return;
        }
        if is_nil_expr(unwrap_paren(lhs)) {
            if let Some(key) = expr_field_or_ident_key(rhs) {
                if let Some(info) = env.vars.get_mut(&key) {
                    info.is_non_nil = false;
                }
            }
            return;
        }
        if let Some(s_key) = extract_len_call_target(lhs) {
            let r = self.eval_expr_interval(rhs, env);
            if r.has_non_trivial_bounds() {
                env.len_intervals.insert(s_key.clone(), r);
            }
            if let Some(rhs_key) = expr_field_or_ident_key(rhs) {
                env.len_aliases.insert(rhs_key, s_key);
            }
        } else if let Some(s_key) = extract_len_call_target(rhs) {
            let l = self.eval_expr_interval(lhs, env);
            if l.has_non_trivial_bounds() {
                env.len_intervals.insert(s_key.clone(), l);
            }
            if let Some(lhs_key) = expr_field_or_ident_key(lhs) {
                env.len_aliases.insert(lhs_key, s_key);
            }
        }
        if let Some(lhs_key) = expr_field_or_ident_key(lhs) {
            if !env.vars.get(&lhs_key).map_or(false, |v| v.is_float) {
                let r = self.eval_expr_interval(rhs, env);
                if r.has_non_trivial_bounds() {
                    let cur = env.get_interval(&lhs_key);
                    let lo = cur.min.max(r.min);
                    let hi = cur.max.min(r.max);
                    if lo <= hi {
                        env.set_interval(&lhs_key, Interval::new(lo, hi));
                    } else {
                        env.set_interval(&lhs_key, r);
                    }
                }
            }
        } else if let Some(rhs_key) = expr_field_or_ident_key(rhs) {
            if !env.vars.get(&rhs_key).map_or(false, |v| v.is_float) {
                let l = self.eval_expr_interval(lhs, env);
                if l.has_non_trivial_bounds() {
                    let cur = env.get_interval(&rhs_key);
                    let lo = cur.min.max(l.min);
                    let hi = cur.max.min(l.max);
                    if lo <= hi {
                        env.set_interval(&rhs_key, Interval::new(lo, hi));
                    } else {
                        env.set_interval(&rhs_key, l);
                    }
                }
            }
        }
    }

    fn refine_ne(&self, lhs: &Expr, rhs: &Expr, env: &mut GoEnv) {
        if is_nil_expr(unwrap_paren(rhs)) {
            if let Some(key) = expr_field_or_ident_key(lhs) {
                env.mark_non_nil(&key);
            }
            return;
        }
        if is_nil_expr(unwrap_paren(lhs)) {
            if let Some(key) = expr_field_or_ident_key(rhs) {
                env.mark_non_nil(&key);
            }
            return;
        }
        if let Some(s_key) = extract_len_call_target(lhs) {
            if is_constant_zero(rhs) {
                let mut cur = env
                    .len_intervals
                    .get(&s_key)
                    .cloned()
                    .unwrap_or_else(|| Interval::new(0, INTERVAL_MAX));
                cur.min = cur.min.max(1);
                env.len_intervals.insert(s_key, cur);
            }
        } else if let Some(s_key) = extract_len_call_target(rhs) {
            if is_constant_zero(lhs) {
                let mut cur = env
                    .len_intervals
                    .get(&s_key)
                    .cloned()
                    .unwrap_or_else(|| Interval::new(0, INTERVAL_MAX));
                cur.min = cur.min.max(1);
                env.len_intervals.insert(s_key, cur);
            }
        }
        if let Some(lhs_key) = expr_field_or_ident_key(lhs) {
            if !env.vars.get(&lhs_key).map_or(false, |v| v.is_float) {
                let r = self.eval_expr_interval(rhs, env);
                if r.is_constant() {
                    let c = r.min;
                    env.add_non_eq(&lhs_key, c);
                    let cur = env.get_interval(&lhs_key);
                    if cur.min == c && cur.max > c {
                        env.set_interval(&lhs_key, Interval::new(c + 1, cur.max));
                    } else if cur.max == c && cur.min < c {
                        env.set_interval(&lhs_key, Interval::new(cur.min, c - 1));
                    }
                }
            }
        } else if let Some(rhs_key) = expr_field_or_ident_key(rhs) {
            if !env.vars.get(&rhs_key).map_or(false, |v| v.is_float) {
                let l = self.eval_expr_interval(lhs, env);
                if l.is_constant() {
                    let c = l.min;
                    env.add_non_eq(&rhs_key, c);
                    let cur = env.get_interval(&rhs_key);
                    if cur.min == c && cur.max > c {
                        env.set_interval(&rhs_key, Interval::new(c + 1, cur.max));
                    } else if cur.max == c && cur.min < c {
                        env.set_interval(&rhs_key, Interval::new(cur.min, c - 1));
                    }
                }
            }
        }
    }

    /// Discharges a symbolic Go safety obligation using Keller-VIR and Z3 (`QF_LIA` or `QF_BV`)
    /// whenever at least one referenced integer variable carries non-trivial path/guard bounds
    /// or the obligation uses bitwise operators.
    fn verify_with_vir_smt(
        &self,
        env: &GoEnv,
        guards: &ActiveGuards,
        violation: &VirExpr,
        var_names: &[String],
    ) -> Option<SolverVerdict> {
        if var_names.is_empty() {
            return None;
        }
        if var_names
            .iter()
            .any(|n| env.vars.get(n).map_or(false, |v| v.is_float))
        {
            return None;
        }

        let mut assumptions = Vec::new();
        let mut clean_vars = Vec::with_capacity(var_names.len());
        let mut has_interval_bound = false;

        for name in var_names {
            let clean = smt_var_name(name);
            if !clean_vars.contains(&clean) {
                clean_vars.push(clean.clone());
            }
            let iv = env.get_interval(name);
            let var_expr = VirExpr::Var(clean);
            if iv.min > INTERVAL_MIN {
                has_interval_bound = true;
                assumptions.push(VirExpr::Binary(
                    VirBinaryOp::Ge,
                    Box::new(var_expr.clone()),
                    Box::new(VirExpr::ConstInt(iv.min as i128, 64)),
                ));
            }
            if iv.max < INTERVAL_MAX {
                has_interval_bound = true;
                assumptions.push(VirExpr::Binary(
                    VirBinaryOp::Le,
                    Box::new(var_expr.clone()),
                    Box::new(VirExpr::ConstInt(iv.max as i128, 64)),
                ));
            }
            if guards.is_non_zero(name) {
                assumptions.push(VirExpr::Binary(
                    VirBinaryOp::Ne,
                    Box::new(var_expr.clone()),
                    Box::new(VirExpr::ConstInt(0, 64)),
                ));
            }
            if let Some(neqs) = env.non_eq_consts.get(name) {
                for &c in neqs {
                    assumptions.push(VirExpr::Binary(
                        VirBinaryOp::Ne,
                        Box::new(var_expr.clone()),
                        Box::new(VirExpr::ConstInt(c as i128, 64)),
                    ));
                }
            }
        }

        let uses_bitwise = vir_expr_uses_bitwise(violation);
        if (!has_interval_bound || assumptions.is_empty()) && !uses_bitwise {
            return None;
        }

        let verdict = crate::vir::obligations::discharge_vir_obligation(
            &assumptions,
            violation,
            &clean_vars,
            1500,
        );

        if !has_interval_bound || assumptions.is_empty() {
            match verdict {
                SolverVerdict::Pass => return Some(SolverVerdict::Pass),
                SolverVerdict::Fail { .. } if vir_has_bitand_const(violation) => return Some(verdict),
                _ => return None,
            }
        }

        Some(verdict)
    }

    fn extract_condition_guards_with_summaries(&self, expr: &Expr, env: &GoEnv) -> ConditionGuards {
        let mut cg = extract_condition_guards_with_env(expr, Some(env));
        self.collect_call_condition_guards(expr, &mut cg);
        cg
    }

    fn collect_call_condition_guards(&self, expr: &Expr, cg: &mut ConditionGuards) {
        match unwrap_paren(expr) {
            Expr::Unary(u) if u.op == UnOp::Not => {
                let mut inner_cg = ConditionGuards {
                    positive: Vec::new(),
                    negative: Vec::new(),
                };
                self.collect_call_condition_guards(&u.operand, &mut inner_cg);
                cg.positive.extend(inner_cg.negative);
                cg.negative.extend(inner_cg.positive);
            }
            Expr::Binary(b) if b.op == BinOp::And => {
                self.collect_call_condition_guards(&b.lhs, cg);
                self.collect_call_condition_guards(&b.rhs, cg);
            }
            Expr::Call(c) => {
                if let Some((summary, has_recv, fn_name)) = self.resolve_summary(&c.func) {
                    if let Some(nz_params) = self.nonzero_guard_params.get(fn_name) {
                        for &param_idx in nz_params {
                            let arg_idx = if has_recv {
                                param_idx.checked_sub(1)
                            } else {
                                Some(param_idx)
                            };
                            if let Some(arg_expr) = arg_idx.and_then(|i| c.args.get(i)) {
                                if let Some(arg_key) = expr_field_or_ident_key(arg_expr) {
                                    cg.positive.push(Guard::NonZero(arg_key));
                                }
                            }
                        }
                    }
                    for &(param_idx, ref bound_iv, nz) in &summary.guard_constraints {
                        if nz || bound_iv.min > 0 || bound_iv.max < 0 {
                            let arg_idx = if has_recv {
                                param_idx.checked_sub(1)
                            } else {
                                Some(param_idx)
                            };
                            if let Some(arg_expr) = arg_idx.and_then(|i| c.args.get(i)) {
                                if let Some(arg_key) = expr_field_or_ident_key(arg_expr) {
                                    cg.positive.push(Guard::NonZero(arg_key));
                                }
                            }
                        }
                    }
                }
            }
            _ => {}
        }
    }
}

fn next_pow2_minus_1(val: u64) -> i64 {
    if val == 0 {
        0
    } else if val >= (INTERVAL_MAX as u64) {
        INTERVAL_MAX
    } else {
        let bits = 64 - val.leading_zeros();
        if bits >= 62 {
            INTERVAL_MAX
        } else {
            ((1u64 << bits) - 1) as i64
        }
    }
}

fn vir_expr_uses_bitwise(expr: &VirExpr) -> bool {
    match expr {
        VirExpr::Binary(op, l, r) => {
            matches!(
                op,
                VirBinaryOp::BitAnd
                    | VirBinaryOp::BitOr
                    | VirBinaryOp::BitXor
                    | VirBinaryOp::Shl
                    | VirBinaryOp::Shr
            ) || vir_expr_uses_bitwise(l)
                || vir_expr_uses_bitwise(r)
        }
        VirExpr::Unary(_, inner) => vir_expr_uses_bitwise(inner),
        VirExpr::Ite(c, t, e) => {
            vir_expr_uses_bitwise(c) || vir_expr_uses_bitwise(t) || vir_expr_uses_bitwise(e)
        }
        _ => false,
    }
}

fn vir_has_bitand_const(expr: &VirExpr) -> bool {
    match expr {
        VirExpr::Binary(VirBinaryOp::BitAnd, l, r) => {
            matches!(l.as_ref(), VirExpr::ConstInt(_, _))
                || matches!(r.as_ref(), VirExpr::ConstInt(_, _))
        }
        VirExpr::Binary(_, l, r) => vir_has_bitand_const(l) || vir_has_bitand_const(r),
        VirExpr::Unary(_, inner) => vir_has_bitand_const(inner),
        _ => false,
    }
}

fn is_index_guarded_for_slice(
    i_name: &str,
    s_name: &str,
    idx_iv: Interval,
    env: &GoEnv,
    guards: &ActiveGuards,
    loop_ctx: Option<&LoopContext>,
) -> bool {
    if guards.is_bounded(i_name, s_name)
        || loop_ctx.map_or(false, |c| c.bounded_indices.get(i_name) == Some(&s_name.to_string()))
    {
        return true;
    }
    if let Some(orig_slice) = env.len_aliases.get(s_name) {
        if guards.is_bounded(i_name, orig_slice)
            || loop_ctx.map_or(false, |c| c.bounded_indices.get(i_name) == Some(orig_slice))
        {
            return true;
        }
    }
    // Equal-length slices: a bound proved against `other` covers `s_name` too.
    for g in &guards.guards {
        if let Guard::LenEq(a, b) = g {
            let other = if a == s_name {
                Some(b)
            } else if b == s_name {
                Some(a)
            } else {
                None
            };
            if let Some(other) = other {
                if guards.is_bounded(i_name, other)
                    || loop_ctx.map_or(false, |c| {
                        c.bounded_indices.get(i_name).map(|s| s.as_str()) == Some(other.as_str())
                    })
                {
                    return true;
                }
            }
        }
    }
    // A length-derived index: `len(s) == n + k` with k >= 1 makes `s[n]` the last-element
    // form (`n == len(s) - k`), which is the same assumption the frontend already makes for
    // the inline spelling `s[len(s)-k]`.
    if let Some((bound, off)) = env.len_offsets.get(s_name) {
        if bound == i_name && *off >= 1 {
            return true;
        }
    }
    if idx_iv.min >= 0 && idx_iv.max < INTERVAL_MAX {
        if let Some(len_iv) = env.len_intervals.get(s_name) {
            if len_iv.min > idx_iv.max {
                return true;
            }
        }
    }
    // A bound proved against a slice whose length relation is the same as this slice's
    // (`b := make([]int, len(a))`, then `b[i]` under `i < len(a)`) covers this slice too.
    if let Some(rel) = env.len_offsets.get(s_name) {
        for g in &guards.guards {
            if let Guard::IndexBounded { index, slice } = g {
                if index == i_name && env.len_offsets.get(slice) == Some(rel) {
                    return true;
                }
            }
        }
    }
    // `s[n]` where `len(s) == n + k` for some k >= 1: the index is `k` below the length.
    if let Some((bound, off)) = env.len_offsets.get(s_name) {
        if !bound.is_empty() && bound == i_name && *off >= 1 {
            return true;
        }
    }
    // `len(s_name) == len(other) + off` with off >= 1: a bound proved against `other`
    // (loop condition `i < len(other)`) is also a bound against `s_name`.
    if let Some((bound, off)) = env.len_offsets.get(s_name) {
        if !bound.is_empty() {
            if let Some(loop_slice) = loop_ctx.and_then(|c| c.bounded_indices.get(i_name)) {
                // `len(s_name) = bound + off` and the loop was bounded by a slice with
                // exactly that relation: equal lengths, so the bound carries over.  The
                // comparison has to accept the *relation*, not one specific slice name,
                // because `extract_len_bound_slice` picks one representative of a group.
                if let Some(rel) = env.len_offsets.get(loop_slice) {
                    if rel == &(bound.clone(), *off) {
                        return true;
                    }
                }
                if *off >= 1 {
                    if loop_slice == bound {
                        return true;
                    }
                    if let Some((b2, o2)) = env.len_offsets.get(loop_slice) {
                        if b2 == bound && *off > *o2 {
                            return true;
                        }
                    }
                }
            }
        }
    }
    // A row of a matrix whose rows were all initialised to the same length: a bound
    // recorded against the wildcard row length also covers this row.
    if let Some(root) = s_name.split_once('[').map(|(r, _)| r) {
        if guards.is_bounded(i_name, &format!("{root}[*]")) {
            return true;
        }
    }
    false
}

/// `len(slice) >= k`, from a recorded `len(slice) == bound + off`, a proven length
/// interval, or a `n := len(slice)` alias whose interval or guard gives `n >= k`.
fn len_at_least(slice: &str, k: i64, env: &GoEnv, guards: &ActiveGuards) -> bool {
    if k <= 0 {
        return true;
    }
    if let Some(len_iv) = env.len_intervals.get(slice) {
        if len_iv.min < INTERVAL_MAX && len_iv.min >= k {
            return true;
        }
    }
    if let Some((bound, off)) = env.len_offsets.get(slice) {
        if *off >= k {
            return true;
        }
        let iv = env.get_interval(bound);
        if iv.min < INTERVAL_MAX && iv.min + *off >= k {
            return true;
        }
        // `bound >= 1` (guarded or proven) gives `len(slice) >= off + 1`.
        if *off + 1 >= k
            && guards.is_non_zero(bound)
            && guards.is_non_negative(bound)
            && iv.min >= 0
        {
            return true;
        }
    }
    for (alias, target) in &env.len_aliases {
        if target != slice {
            continue;
        }
        let iv = env.get_interval(alias);
        if iv.min < INTERVAL_MAX && iv.min >= k {
            return true;
        }
        if k == 1 && guards.is_non_zero(alias) && iv.min >= 0 {
            return true;
        }
    }
    k == 1 && guards.is_len_nonzero(slice)
}

fn extract_len_call_target(expr: &Expr) -> Option<String> {
    if let Expr::Call(c) = unwrap_paren(expr) {
        if let Expr::Ident(fn_id) = unwrap_paren(&c.func) {
            if fn_id.name == "len" || fn_id.name == "builtin.len" {
                return c.args.first().and_then(index_container_key);
            }
        }
    }
    None
}

fn extract_len_alias_from_init(expr: &Expr, env: &GoEnv) -> Option<String> {
    let e = unwrap_paren(expr);
    if let Some(s) = extract_len_call_target(e) {
        return Some(s);
    }
    if let Expr::Binary(b) = e {
        if b.op == BinOp::Sub {
            if let Some(s) = extract_len_call_target(&b.lhs) {
                if eval_const_int(&b.rhs).map_or(false, |c| c >= 0) {
                    return Some(s);
                }
            }
        }
    }
    if let Expr::ChanMake(cm) = e {
        if matches!(cm.ty, Type::Slice(_)) {
            if let Some(ref cap_expr) = cm.cap {
                if let Some(s) = extract_len_call_target(cap_expr) {
                    return Some(s);
                }
                if let Some(k) = expr_field_or_ident_key(cap_expr) {
                    if let Some(s) = env.len_aliases.get(&k) {
                        return Some(s.clone());
                    }
                }
            }
        }
    }
    None
}

fn extract_go_loop_descriptor(
    cond: &Expr,
    post: &Stmt,
    env: &GoEnv,
) -> Option<(crate::vir::induct::LoopDescriptor, crate::vir::induct::LoopGuardOp)> {
    use crate::vir::induct::{LoopDescriptor, LoopGuardOp};

    let (step_var, step_val): (String, i128) = match post {
        Stmt::IncDec(e, is_inc, _) => {
            let n = expr_field_or_ident_key(e)?;
            (n, if *is_inc { 1 } else { -1 })
        }
        Stmt::Assign(a) if a.lhs.len() == 1 && a.rhs.len() == 1 => {
            let n = expr_field_or_ident_key(&a.lhs[0])?;
            let step = eval_const_int(&a.rhs[0]).unwrap_or(1) as i128;
            match a.op {
                Some(BinOp::Add) if step > 0 => (n, step),
                Some(BinOp::Sub) if step > 0 => (n, -step),
                _ => return None,
            }
        }
        _ => return None,
    };

    let init_iv = env.get_interval(&step_var);
    if init_iv.min <= INTERVAL_MIN {
        return None;
    }

    let (guard_op, ub_expr): (LoopGuardOp, &Expr) = match unwrap_paren(cond) {
        Expr::Binary(b) => {
            if expr_field_or_ident_key(&b.lhs).as_deref() == Some(step_var.as_str()) {
                let gop = match b.op {
                    BinOp::Lt => LoopGuardOp::Lt,
                    BinOp::Le => LoopGuardOp::Le,
                    BinOp::Gt => LoopGuardOp::Gt,
                    BinOp::Ge => LoopGuardOp::Ge,
                    _ => return None,
                };
                (gop, &b.rhs)
            } else if expr_field_or_ident_key(&b.rhs).as_deref() == Some(step_var.as_str()) {
                let gop = match b.op {
                    BinOp::Gt => LoopGuardOp::Lt,
                    BinOp::Ge => LoopGuardOp::Le,
                    BinOp::Lt => LoopGuardOp::Gt,
                    BinOp::Le => LoopGuardOp::Ge,
                    _ => return None,
                };
                (gop, &b.lhs)
            } else {
                return None;
            }
        }
        _ => return None,
    };

    let upper_bound_const = eval_const_int(ub_expr).map(|v| v as i128);
    let upper_bound_var = if upper_bound_const.is_none() {
        expr_field_or_ident_key(ub_expr)
    } else {
        None
    };

    Some((
        LoopDescriptor {
            loop_id: format!("go_for_{step_var}"),
            counter_var: step_var,
            init_val: init_iv.min as i128,
            step_val,
            upper_bound_var,
            upper_bound_const,
        },
        guard_op,
    ))
}

/// `v` -> ("v", 0), `v + k` -> ("v", k), `v - k` -> ("v", -k).
/// `len(s) - k` / `len(s) + k` with k >= 0.
fn len_minus_const(expr: &Expr) -> Option<(String, i64)> {
    let Expr::Binary(b) = unwrap_paren(expr) else {
        return None;
    };
    match b.op {
        BinOp::Sub => {
            let name = extract_len_call_target(&b.lhs)?;
            let k = eval_const_int(&b.rhs)?;
            if k < 0 {
                return None;
            }
            Some((name, k))
        }
        BinOp::Add => {
            let name = extract_len_call_target(&b.lhs)?;
            let k = eval_const_int(&b.rhs)?;
            if k > 0 {
                return None;
            }
            Some((name, -k))
        }
        _ => None,
    }
}

fn extract_bound_expr_offset(expr: &Expr) -> Option<(String, i64)> {
    let e = unwrap_paren(expr);
    if let Some(v) = expr_field_or_ident_key(e) {
        return Some((v, 0));
    }
    // `len(x)` is the length of `x` itself, so it shares `x`'s key with offset 0; this is
    // what lets `dp := make([]T, len(a)+1)` be related to a loop over `a`.
    if let Some(v) = extract_len_call_target(e) {
        return Some((v, 0));
    }
    if let Expr::Binary(b) = e {
        if b.op == BinOp::Add || b.op == BinOp::Sub {
            if let Some(v) = extract_len_call_target(&b.lhs) {
                if let Some(k) = eval_const_int(&b.rhs) {
                    return Some((v, if b.op == BinOp::Add { k } else { -k }));
                }
            }
        }
    }
    if let Expr::Binary(b) = e {
        if let Some(v) = expr_field_or_ident_key(&b.lhs) {
            if let Some(k) = eval_const_int(&b.rhs) {
                match b.op {
                    BinOp::Add => return Some((v, k)),
                    BinOp::Sub => return Some((v, -k)),
                    _ => {}
                }
            }
        }
    }
    None
}

fn extract_len_bound_slice(rhs: &Expr, allow_le: bool, env: Option<&GoEnv>) -> Option<String> {
    let r = unwrap_paren(rhs);
    // Symbolic length: len(s) == v + off, so a bound `i < v + b` is in range of `s` when
    // b <= off, and `i <= v + b` when b + 1 <= off.
    if let Some((v, b)) = extract_bound_expr_offset(r) {
        if let Some(e) = env {
            let mut best: Option<(String, i64)> = None;
            let mut slice_keys: Vec<&String> = e.len_offsets.keys().collect();
            slice_keys.sort();
            for s in slice_keys {
                let (bound, off) = &e.len_offsets[s];
                if bound != &v {
                    continue;
                }
                let ok = if allow_le { b + 1 <= *off } else { b <= *off };
                if ok {
                    match &best {
                        Some((_, bo)) if *bo >= *off => {}
                        _ => best = Some((s.clone(), *off)),
                    }
                }
            }
            if let Some((s, _)) = best {
                return Some(s);
            }
        }
    }
    if !allow_le {
        if let Some(s) = extract_len_call_target(r) {
            return Some(s);
        }
        if let Some(key) = expr_field_or_ident_key(r) {
            if let Some(s) = env.and_then(|e| e.len_aliases.get(&key)) {
                return Some(s.clone());
            }
        }
    }
    if let Expr::Binary(b) = r {
        if b.op == BinOp::Sub {
            if let Some(c) = eval_const_int(&b.rhs) {
                if (!allow_le && c >= 0) || (allow_le && c >= 1) {
                    if let Some(s) = extract_len_call_target(&b.lhs) {
                        return Some(s);
                    }
                    if let Some(key) = expr_field_or_ident_key(&b.lhs) {
                        if let Some(s) = env.and_then(|e| e.len_aliases.get(&key)) {
                            return Some(s.clone());
                        }
                    }
                }
            }
        }
    }
    None
}

/// `for i := len(s) - k; i > c; i--` keeps `i < len(s)` for the whole body: the initial
/// value is at most `len(s)` and the counter only decreases.  Returns `(i, s)`.
fn descending_bound_slice(
    init: &Stmt,
    cond: &Expr,
    post: &Stmt,
    _env: &GoEnv,
) -> Option<(String, String)> {
    let Stmt::Assign(a) = init else { return None };
    if a.lhs.len() != 1 || a.rhs.len() != 1 {
        return None;
    }
    let var = expr_field_or_ident_key(&a.lhs[0])?;
    let slice = extract_len_alias_from_init(&a.rhs[0], _env)
        .or_else(|| extract_len_bound_slice(&a.rhs[0], false, Some(_env)))?;
    // The counter must only ever decrease.
    let steps_down = match post {
        Stmt::IncDec(e, is_inc, _) => expr_field_or_ident_key(e).as_deref() == Some(var.as_str()) && !*is_inc,
        Stmt::Assign(p) if p.lhs.len() == 1 => {
            expr_field_or_ident_key(&p.lhs[0]).as_deref() == Some(var.as_str())
                && p.op == Some(BinOp::Sub)
        }
        _ => false,
    };
    if !steps_down {
        return None;
    }
    // The condition must compare the counter with a non-positive lower limit.
    let mentions_counter = match unwrap_paren(cond) {
        Expr::Binary(b) => {
            expr_field_or_ident_key(&b.lhs).as_deref() == Some(var.as_str())
                && matches!(
                    b.op,
                    BinOp::Gt | BinOp::Ge | BinOp::Ne | BinOp::Lt | BinOp::Le
                )
                && eval_const_int(&b.rhs).is_some()
        }
        _ => false,
    };
    if !mentions_counter {
        return None;
    }
    Some((var, slice))
}

/// `j <= i` / `j < i` where `i` already carries an `IndexBounded(i, s)` guard: `j` is
/// bounded by the same slice.
fn inherited_loop_bounds(cond: &Expr, guards: &ActiveGuards) -> Vec<(String, String)> {
    let mut out = Vec::new();
    let Expr::Binary(b) = unwrap_paren(cond) else {
        return out;
    };
    match b.op {
        BinOp::And => {
            out.extend(inherited_loop_bounds(&b.lhs, guards));
            out.extend(inherited_loop_bounds(&b.rhs, guards));
        }
        BinOp::Lt | BinOp::Le => {
            if let Some(idx) = expr_field_or_ident_key(&b.lhs) {
                if let Some(outer) = expr_field_or_ident_key(&b.rhs) {
                    for g in &guards.guards {
                        if let Guard::IndexBounded { index, slice } = g {
                            if index == &outer {
                                out.push((idx.clone(), slice.clone()));
                            }
                        }
                    }
                }
            }
        }
        _ => {}
    }
    out
}

/// `for i := 0; i < len(m); i++` (or `i <= len(m)-1`) covers exactly the index range of `m`.
fn full_coverage_loop(
    init: &Stmt,
    cond: &Expr,
    post: &Stmt,
    env: &GoEnv,
) -> Option<(String, String)> {
    let Stmt::Assign(a) = init else { return None };
    if a.lhs.len() != 1 || a.rhs.len() != 1 {
        return None;
    }
    let var = expr_field_or_ident_key(&a.lhs[0])?;
    if eval_const_int(&a.rhs[0]) != Some(0) {
        return None;
    }
    let steps_up = match post {
        Stmt::IncDec(e, is_inc, _) => {
            expr_field_or_ident_key(e).as_deref() == Some(var.as_str()) && *is_inc
        }
        Stmt::Assign(p) if p.lhs.len() == 1 && p.rhs.len() == 1 => {
            expr_field_or_ident_key(&p.lhs[0]).as_deref() == Some(var.as_str())
                && p.op == Some(BinOp::Add)
                && eval_const_int(&p.rhs[0]) == Some(1)
        }
        _ => false,
    };
    if !steps_up {
        return None;
    }
    let Expr::Binary(b) = unwrap_paren(cond) else { return None };
    if !matches!(b.op, BinOp::Lt | BinOp::Le) {
        return None;
    }
    if expr_field_or_ident_key(&b.lhs).as_deref() != Some(var.as_str()) {
        return None;
    }
    let matrix = extract_len_bound_slice(&b.rhs, b.op == BinOp::Le, Some(env))?;
    Some((var, matrix))
}

/// Record the row length of `matrix` from `matrix[idx] = make([]T, expr)` inside a loop
/// that writes every row.  A row written at a non-loop index, or a loop that does not
/// cover the whole matrix, leaves the matrix without a row-length fact.
/// The loop's covered matrix may be named by any slice sharing the loop bound's length
/// relation (`dp := make([][]T, N)` next to `D := make([]int, N)`); resolve by relation so
/// the choice does not depend on map iteration order.
fn row_matrix_matches(root: &str, matrix: &str, env: &GoEnv) -> bool {
    root == matrix
        || match (env.len_offsets.get(root), env.len_offsets.get(matrix)) {
            (Some(a), Some(b)) => a == b,
            _ => false,
        }
}

fn learn_row_lengths(body: &Block, matrix: &str, idx_var: &str, env: &mut GoEnv) {
    // The body must write every row exactly once, at the loop's own index.
    let mut writes = 0usize;
    for stmt in &body.stmts {
        let Stmt::Assign(a) = stmt else { continue };
        if a.lhs.len() != 1 {
            continue;
        }
        let Expr::Index(li) = unwrap_paren(&a.lhs[0]) else { continue };
        let Some(root) = index_container_key(&li.base) else { continue };
        if !row_matrix_matches(&root, matrix, env) {
            continue;
        }
        writes += 1;
        if expr_field_or_ident_key(&li.index).as_deref() != Some(idx_var) {
            return;
        }
    }
    if writes != 1 {
        return;
    }
    for stmt in &body.stmts {
        let Stmt::Assign(a) = stmt else { continue };
        if a.lhs.len() != 1 || a.rhs.len() != 1 {
            continue;
        }
        let Expr::Index(lhs_idx) = unwrap_paren(&a.lhs[0]) else {
            continue;
        };
        let Some(root) = index_container_key(&lhs_idx.base) else { continue };
        if !row_matrix_matches(&root, matrix, env) {
            continue;
        }
        let row_sel = expr_field_or_ident_key(&lhs_idx.index);
        if row_sel.as_deref() != Some(idx_var) {
            continue;
        }
        if let Some((bound, off)) = extract_symbolic_slice_len(&a.rhs[0]) {
            env.set_row_len(&root, bound.clone(), off);
            // Every row shares this length, so a bound written against it (e.g. `j < k`)
            // proves an index into any row of this matrix.
            env.set_len_offset(&format!("{root}[*]"), bound, off);
        } else if let Some(k) = extract_slice_len(&a.rhs[0], env) {
            env.set_row_len(&root, String::new(), k as i64);
            env.set_len_offset(&format!("{root}[*]"), String::new(), k as i64);
        }
    }
}

fn collect_for_bounded_indices(cond: &Expr, env: &GoEnv, loop_ctx: &mut LoopContext) {
    match unwrap_paren(cond) {
        Expr::Binary(b) => match b.op {
            BinOp::And => {
                collect_for_bounded_indices(&b.lhs, env, loop_ctx);
                collect_for_bounded_indices(&b.rhs, env, loop_ctx);
            }
            BinOp::Lt | BinOp::Le => {
                if let Some(idx_name) = expr_field_or_ident_key(&b.lhs) {
                    loop_ctx.loop_vars.insert(idx_name.clone());
                    let bound = extract_len_bound_slice(&b.rhs, b.op == BinOp::Le, Some(env));
                    if let Some((ls, k)) = len_minus_const(&b.rhs) {
                        let slack = if b.op == BinOp::Le { k - 1 } else { k };
                        if slack > 0 && bound.as_deref() == Some(ls.as_str()) {
                            loop_ctx.slack.insert(idx_name.clone(), slack);
                        }
                    }
                    if let Some(s) = bound {
                        loop_ctx.bounded_indices.insert(idx_name, s);
                    }
                }
            }
            BinOp::Gt | BinOp::Ge => {
                if let Some(idx_name) = expr_field_or_ident_key(&b.rhs) {
                    loop_ctx.loop_vars.insert(idx_name.clone());
                    if let Some(s) = extract_len_bound_slice(&b.lhs, b.op == BinOp::Ge, Some(env)) {
                        loop_ctx.bounded_indices.insert(idx_name, s);
                    }
                }
            }
            _ => {}
        },
        _ => {}
    }
}

// ─── Guard & Context Helpers ───────────────────────────────────────────────────

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
enum Guard {
    NonNil(String),
    NonZero(String),
    IndexBounded { index: String, slice: String },
    /// `len(a) == len(b)` established by a guard such as
    /// `if len(a) != len(b) { return }`: an index bound proved against one slice's length
    /// discharges against the other too.  Only meaningful while neither name is reassigned.
    LenEq(String, String),
    /// `len(s) >= 1` established by `if len(s) != 0`, `len(s) > 0`, `len(s) >= 1` (or the
    /// negated forms of `< 1`, `<= 0`, `== 0`).  Makes `s[len(s)-1]` in range and dies when
    /// `s` is reassigned.
    LenNonZero(String),
    /// `x >= 0` established by `if x > 0`, `x >= 0`, or the negations of `x < 1`, `x <= 0`.
    /// Dies when `x` is reassigned.
    NonNegative(String),
}

#[derive(Debug, Clone, Default)]
struct ActiveGuards {
    guards: HashSet<Guard>,
}

impl ActiveGuards {
    fn new() -> Self { Self::default() }

    fn add(&mut self, g: Guard) {
        self.guards.insert(g);
    }

    fn is_non_nil(&self, name: &str) -> bool {
        self.guards.contains(&Guard::NonNil(name.to_string()))
    }

    fn is_non_zero(&self, name: &str) -> bool {
        self.guards.contains(&Guard::NonZero(name.to_string()))
    }

    fn is_bounded(&self, index: &str, slice: &str) -> bool {
        self.guards.contains(&Guard::IndexBounded {
            index: index.to_string(),
            slice: slice.to_string(),
        })
    }

    fn is_len_nonzero(&self, slice: &str) -> bool {
        self.guards.contains(&Guard::LenNonZero(slice.to_string()))
    }

    fn is_non_negative(&self, v: &str) -> bool {
        self.guards.contains(&Guard::NonNegative(v.to_string()))
    }

    fn invalidate_var(&mut self, name: &str) {
        let prefix = format!("{name}.");
        self.guards.retain(|g| match g {
            Guard::NonNil(v) | Guard::NonZero(v) => v != name && !v.starts_with(&prefix),
            Guard::IndexBounded { index, slice } => {
                index != name
                    && slice != name
                    && !index.starts_with(&prefix)
                    && !slice.starts_with(&prefix)
            }
            Guard::LenEq(a, b) => a != name && b != name && !a.starts_with(&prefix) && !b.starts_with(&prefix),
            Guard::LenNonZero(s) => s != name && !s.starts_with(&prefix),
            Guard::NonNegative(v) => v != name && !v.starts_with(&prefix),
        });
    }

    fn intersect(&mut self, a: &ActiveGuards, b: &ActiveGuards) {
        for g in &a.guards {
            if b.guards.contains(g) {
                self.guards.insert(g.clone());
            }
        }
    }
}

#[derive(Debug, Clone, Default)]
struct LoopContext {
    loop_vars: HashSet<String>,
    bounded_indices: HashMap<String, String>, // index_var -> slice_var
    /// index_var -> how many positions past the index are still inside the slice.  Set by
    /// `for i := 0; i < len(s)-k; i++` (slack k) so `s[i+k]` is in range.
    slack: HashMap<String, i64>,
    /// Containers iterated by `for ... := range x`: inside the body `x` has at least one
    /// element, so `x[0]` is in range there.
    range_slices: HashSet<String>,
}

struct ConditionGuards {
    positive: Vec<Guard>,
    negative: Vec<Guard>,
}

fn extract_condition_guards(expr: &Expr) -> ConditionGuards {
    extract_condition_guards_with_env(expr, None)
}

fn extract_condition_guards_with_env(expr: &Expr, env: Option<&GoEnv>) -> ConditionGuards {
    let mut positive = Vec::new();
    let mut negative = Vec::new();

    match expr {
        Expr::Unary(u) if u.op == UnOp::Not => {
            let inner = extract_condition_guards_with_env(&u.operand, env);
            return ConditionGuards {
                positive: inner.negative,
                negative: inner.positive,
            };
        }
        Expr::Binary(b) => match b.op {
            BinOp::Ne => {
                // x != nil / nil != x
                if is_nil_expr(&b.rhs) {
                    if let Some(key) = expr_field_or_ident_key(&b.lhs) {
                        positive.push(Guard::NonNil(key));
                    }
                } else if is_nil_expr(&b.lhs) {
                    if let Some(key) = expr_field_or_ident_key(&b.rhs) {
                        positive.push(Guard::NonNil(key));
                    }
                }
                // x != 0 / 0 != x
                if is_constant_zero(&b.rhs) {
                    if let Some(key) = expr_field_or_ident_key(&b.lhs) {
                        positive.push(Guard::NonZero(key));
                    }
                } else if is_constant_zero(&b.lhs) {
                    if let Some(key) = expr_field_or_ident_key(&b.rhs) {
                        positive.push(Guard::NonZero(key));
                    }
                }
                // len(s) != 0: the slice is non-empty.
                if is_constant_zero(&b.rhs) {
                    if let Some(s) = extract_len_call_target(&b.lhs) {
                        positive.push(Guard::LenNonZero(s));
                    }
                } else if is_constant_zero(&b.lhs) {
                    if let Some(s) = extract_len_call_target(&b.rhs) {
                        positive.push(Guard::LenNonZero(s));
                    }
                }
                // len(a) != len(b) in the fall-through: the two slices have one length, so
                // a bound proved against either one covers both.
                if let (Some(a), Some(c)) = (
                    extract_len_call_target(&b.lhs),
                    extract_len_call_target(&b.rhs),
                ) {
                    negative.push(Guard::LenEq(a, c));
                }
            }
            BinOp::Eq => {
                // x == nil / nil == x
                if is_nil_expr(&b.rhs) {
                    if let Some(key) = expr_field_or_ident_key(&b.lhs) {
                        negative.push(Guard::NonNil(key)); // inside else / after early return, x != nil!
                    }
                } else if is_nil_expr(&b.lhs) {
                    if let Some(key) = expr_field_or_ident_key(&b.rhs) {
                        negative.push(Guard::NonNil(key));
                    }
                }
                // x == 0 / 0 == x
                if is_constant_zero(&b.rhs) {
                    if let Some(key) = expr_field_or_ident_key(&b.lhs) {
                        negative.push(Guard::NonZero(key));
                    }
                } else if is_constant_zero(&b.lhs) {
                    if let Some(key) = expr_field_or_ident_key(&b.rhs) {
                        negative.push(Guard::NonZero(key));
                    }
                }
                // len(s) == 0 -> in the fall-through branch len(s) >= 1.
                if is_constant_zero(&b.rhs) {
                    if let Some(s) = extract_len_call_target(&b.lhs) {
                        negative.push(Guard::LenNonZero(s));
                    }
                } else if is_constant_zero(&b.lhs) {
                    if let Some(s) = extract_len_call_target(&b.rhs) {
                        negative.push(Guard::LenNonZero(s));
                    }
                }
                // len(a) == len(b) in the taken branch.
                if let (Some(a), Some(c)) = (
                    extract_len_call_target(&b.lhs),
                    extract_len_call_target(&b.rhs),
                ) {
                    positive.push(Guard::LenEq(a, c));
                }
            }
            BinOp::Gt => {
                // x > 0 implies x >= 0
                if is_constant_zero(&b.rhs) {
                    if let Some(key) = expr_field_or_ident_key(&b.lhs) {
                        positive.push(Guard::NonNegative(key));
                    }
                }
                // len(s) > 0
                if is_constant_zero(&b.rhs) {
                    if let Some(s) = extract_len_call_target(&b.lhs) {
                        positive.push(Guard::LenNonZero(s));
                    }
                }
                // x > 0
                if is_constant_zero(&b.rhs) {
                    if let Some(key) = expr_field_or_ident_key(&b.lhs) {
                        positive.push(Guard::NonZero(key));
                    }
                }
                // len(s) > i
                if let Some(i_name) = expr_field_or_ident_key(&b.rhs) {
                    if let Some(s_name) = extract_len_bound_slice(&b.lhs, false, env) {
                        positive.push(Guard::IndexBounded {
                            index: i_name,
                            slice: s_name,
                        });
                    }
                }
            }
            BinOp::Lt => {
                // 0 < x
                if is_constant_zero(&b.lhs) {
                    if let Some(key) = expr_field_or_ident_key(&b.rhs) {
                        positive.push(Guard::NonZero(key));
                    }
                }
                // x < 1 -> in the fall-through, x >= 1
                if eval_const_int(&b.rhs).map_or(false, |k| k <= 1) {
                    if let Some(key) = expr_field_or_ident_key(&b.lhs) {
                        negative.push(Guard::NonNegative(key));
                    }
                }
                // i < len(s)
                if let Some(i_name) = expr_field_or_ident_key(&b.lhs) {
                    if let Some(s_name) = extract_len_bound_slice(&b.rhs, false, env) {
                        positive.push(Guard::IndexBounded {
                            index: i_name,
                            slice: s_name,
                        });
                    }
                }
            }
            BinOp::Le => {
                // x <= 0 -> in else, x >= 1
                if is_constant_zero(&b.rhs) {
                    if let Some(key) = expr_field_or_ident_key(&b.lhs) {
                        negative.push(Guard::NonNegative(key));
                    }
                }
                // x <= 0 -> in else, x > 0 (NonZero)
                if is_constant_zero(&b.rhs) {
                    if let Some(key) = expr_field_or_ident_key(&b.lhs) {
                        negative.push(Guard::NonZero(key));
                    }
                }
                // i <= len(s) - 1
                if let Some(i_name) = expr_field_or_ident_key(&b.lhs) {
                    if let Some(s_name) = extract_len_bound_slice(&b.rhs, true, env) {
                        positive.push(Guard::IndexBounded {
                            index: i_name,
                            slice: s_name,
                        });
                    }
                }
                // len(s) <= i -> in else, i < len(s)
                if let Some(i_name) = expr_field_or_ident_key(&b.rhs) {
                    if let Some(s_name) = extract_len_bound_slice(&b.lhs, false, env) {
                        negative.push(Guard::IndexBounded {
                            index: i_name,
                            slice: s_name,
                        });
                    }
                }
            }
            BinOp::Ge => {
                // x >= 0 / 0 <= x
                if is_constant_zero(&b.rhs) {
                    if let Some(key) = expr_field_or_ident_key(&b.lhs) {
                        positive.push(Guard::NonNegative(key));
                    }
                } else if is_constant_zero(&b.lhs) {
                    if let Some(key) = expr_field_or_ident_key(&b.rhs) {
                        positive.push(Guard::NonNegative(key));
                    }
                }
                // len(s) >= k, k >= 1
                if eval_const_int(&b.rhs).map_or(false, |k| k >= 1) {
                    if let Some(s) = extract_len_call_target(&b.lhs) {
                        positive.push(Guard::LenNonZero(s));
                    }
                }
                // 0 >= x -> in else, x > 0 (NonZero)
                if is_constant_zero(&b.lhs) {
                    if let Some(key) = expr_field_or_ident_key(&b.rhs) {
                        negative.push(Guard::NonZero(key));
                    }
                }
                // i >= len(s) -> in else, i < len(s)
                if let Some(i_name) = expr_field_or_ident_key(&b.lhs) {
                    if let Some(s_name) = extract_len_bound_slice(&b.rhs, false, env) {
                        negative.push(Guard::IndexBounded {
                            index: i_name,
                            slice: s_name,
                        });
                    }
                }
            }
            BinOp::And => {
                let left = extract_condition_guards_with_env(&b.lhs, env);
                let right = extract_condition_guards_with_env(&b.rhs, env);
                positive.extend(left.positive);
                positive.extend(right.positive);
            }
            BinOp::Or => {
                let left = extract_condition_guards_with_env(&b.lhs, env);
                let right = extract_condition_guards_with_env(&b.rhs, env);
                negative.extend(left.negative);
                negative.extend(right.negative);
            }
            _ => {}
        },
        Expr::Paren(p) => return extract_condition_guards_with_env(p, env),
        _ => {}
    }

    ConditionGuards { positive, negative }
}

fn block_has_fallthrough(block: &Block) -> bool {
    block.stmts.iter().any(stmt_has_fallthrough)
}

fn stmt_has_fallthrough(stmt: &Stmt) -> bool {
    match stmt {
        Stmt::Branch(BranchKind::Fallthrough, _, _) => true,
        Stmt::If(i) => {
            block_has_fallthrough(&i.then)
                || i.els.as_ref().map_or(false, |e| block_has_fallthrough(e))
        }
        Stmt::For(f) => block_has_fallthrough(&f.body),
        Stmt::Range(r) => block_has_fallthrough(&r.body),
        Stmt::Switch(s) => s.cases.iter().any(|c| block_has_fallthrough(&c.body)),
        Stmt::Select(s) => {
            s.cases.iter().any(|c| block_has_fallthrough(&c.body))
                || s.default.as_ref().map_or(false, |d| block_has_fallthrough(d))
        }
        Stmt::Block(b) => block_has_fallthrough(b),
        _ => false,
    }
}

fn block_always_terminates(block: &Block) -> bool {
    for stmt in &block.stmts {
        match stmt {
            Stmt::Return(_) => return true,
            Stmt::Branch(BranchKind::Break | BranchKind::Continue | BranchKind::Goto, _, _) => return true,
            Stmt::Expr(ExprStmt { expr: Expr::Call(c), .. }) => {
                if let Expr::Ident(id) = &*c.func {
                    if id.name == "panic" || id.name == "builtin.panic" || id.name == "log.Fatal" || id.name == "os.Exit" {
                        return true;
                    }
                }
            }
            _ => {}
        }
    }
    false
}

/// `v + d` decomposition of an index expression.
fn index_affine_offset(e: &Expr) -> Option<(String, i64)> {
    match unwrap_paren(e) {
        Expr::Ident(id) => Some((id.name.clone(), 0)),
        Expr::Binary(b) => match b.op {
            BinOp::Add => {
                if let (Some(v), Some(k)) =
                    (expr_field_or_ident_key(&b.lhs), eval_const_int(&b.rhs))
                {
                    Some((v, k))
                } else if let (Some(k), Some(v)) =
                    (eval_const_int(&b.lhs), expr_field_or_ident_key(&b.rhs))
                {
                    Some((v, k))
                } else {
                    None
                }
            }
            BinOp::Sub => {
                let v = expr_field_or_ident_key(&b.lhs)?;
                let k = eval_const_int(&b.rhs)?;
                Some((v, -k))
            }
            _ => None,
        },
        _ => None,
    }
}

/// Strip a numeric conversion when it cannot change the length's value: widening to `int`
/// always, narrowing only when the source length provably fits the target width
/// (`len(chars) == 85` so `byte(len(chars))` is lossless).
fn strip_lossless_conversion<'a>(e: &'a Expr, env: &GoEnv) -> &'a Expr {
    let inner = unwrap_paren(e);
    let Expr::Call(c) = inner else { return inner };
    let Expr::Ident(id) = &*c.func else { return inner };
    if c.args.len() != 1 {
        return inner;
    }
    let tail = id.name.rsplit('.').next().unwrap_or(&id.name);
    let arg = unwrap_paren(&c.args[0]);
    let bits = match tail {
        "int" | "int64" | "uint" | "uint64" | "uintptr" => return arg,
        "byte" | "uint8" => 8u32,
        "int16" | "uint16" => 16,
        "int32" | "uint32" | "rune" => 32,
        _ => return inner,
    };
    if let Some(name) = extract_len_call_target(arg) {
        if let Some(n) = env.vars.get(&name).and_then(|v| v.slice_len) {
            if (n as u64) < (1u64 << (bits - 1)) {
                return arg;
            }
        }
    }
    inner
}

/// Strip a numeric conversion (`byte(len(s))` -> `len(s)`).
fn strip_numeric_conversion(e: &Expr) -> &Expr {
    let inner = unwrap_paren(e);
    if let Expr::Call(c) = inner {
        if let Expr::Ident(id) = &*c.func {
            let tail = id.name.rsplit('.').next().unwrap_or(&id.name);
            // Only conversions that cannot truncate or wrap a length: `int` and the 64-bit
            // and pointer-sized unsigned types.  `byte(len(s))` may wrap, so it proves
            // nothing about `len(s)`.
            if c.args.len() == 1
                && matches!(tail, "int" | "int64" | "uint" | "uint64" | "uintptr")
            {
                return unwrap_paren(&c.args[0]);
            }
        }
    }
    inner
}

/// `x % d`: the residue is below `d` whenever `x` cannot be negative (Go's `%` keeps the
/// sign of the dividend, so a possibly-negative dividend proves nothing).
fn modulo_upper_bound(e: &Expr, env: &GoEnv) -> Option<ModBound> {
    let Expr::Binary(b) = unwrap_paren(e) else {
        return None;
    };
    if b.op != BinOp::Mod {
        return None;
    }
    if let Some(k) = eval_const_int(&b.rhs) {
        if k > 0 {
            return Some(ModBound::Constant(k));
        }
        return None;
    }
    if let Some(name) = extract_len_call_target(&b.rhs) {
        return Some(ModBound::ByLengthOf(name));
    }
    // `x % charLen` where `charLen` is this slice's length by a recorded relation.
    if let Some(key) = expr_field_or_ident_key(&b.rhs) {
        return Some(ModBound::ByName(key));
    }
    None
}

#[derive(Debug, Clone)]
enum ModBound {
    Constant(i64),
    ByLengthOf(String),
    ByName(String),
}

/// `min`/`max` over a list of arguments (the go-style builtins and `math` helpers).
/// The positive constant divisor of a `%` expression, if any.
fn modulo_inner_const(e: &Expr) -> Option<i64> {
    let Expr::Binary(b) = unwrap_paren(e) else {
        return None;
    };
    if b.op != BinOp::Mod {
        return None;
    }
    let k = eval_const_int(&b.rhs)?;
    if k > 0 {
        Some(k)
    } else {
        None
    }
}

fn clamp_args(e: &Expr) -> Option<(bool, Vec<&Expr>)> {
    let Expr::Call(c) = unwrap_paren(e) else {
        return None;
    };
    let Expr::Ident(id) = &*c.func else {
        return None;
    };
    let tail = id.name.rsplit('.').next().unwrap_or(&id.name);
    let is_min = tail == "min" || tail == "Min" || id.name.contains("min.Int") || id.name.contains("math.Min");
    let is_max = tail == "max" || tail == "Max" || id.name.contains("max.Int") || id.name.contains("math.Max");
    if !is_min && !is_max {
        return None;
    }
    if c.args.is_empty() {
        return None;
    }
    Some((is_min, c.args.iter().collect()))
}

fn is_scalar_const_comparison(cond: &Expr) -> bool {
    let mut e = unwrap_paren(cond);
    while let Expr::Unary(u) = e {
        if u.op != UnOp::Not {
            break;
        }
        e = unwrap_paren(&u.operand);
    }
    let Expr::Binary(b) = e else {
        return false;
    };
    if !matches!(
        b.op,
        BinOp::Lt | BinOp::Le | BinOp::Gt | BinOp::Ge | BinOp::Eq | BinOp::Ne
    ) {
        return false;
    }
    let lhs_scalar = expr_field_or_ident_key(&b.lhs).is_some();
    let rhs_scalar = expr_field_or_ident_key(&b.rhs).is_some();
    (lhs_scalar && eval_const_int(&b.rhs).is_some()) || (rhs_scalar && eval_const_int(&b.lhs).is_some())
}

/// `byte` / `uint8` (including named aliases resolving to them).
fn is_uint8_type(ty: &Option<Type>) -> bool {
    match ty {
        Some(Type::Basic(bt)) => matches!(bt, BasicType::Byte | BasicType::Uint8),
        Some(Type::Named(n)) => matches!(n.rsplit('.').next().unwrap_or(n), "byte" | "uint8"),
        _ => false,
    }
}

/// Go types any arithmetic on `uint8`/`byte` operands as `uint8` again (the result wraps),
/// so such an expression is always in `0..=255`.  This is what makes a value usable as an
/// index of any container with at least 256 elements.
fn expr_is_uint8(expr: &Expr, env: &GoEnv) -> bool {
    match unwrap_paren(expr) {
        Expr::Literal(Literal::Int(v, _)) => (0..=255).contains(v),
        Expr::Ident(id) => env.vars.get(&id.name).map_or(false, |v| is_uint8_type(&v.ty)),
        Expr::Field(_) => expr_field_or_ident_key(expr)
            .map_or(false, |k| env.vars.get(&k).map_or(false, |v| is_uint8_type(&v.ty))),
        Expr::Call(c) => match unwrap_paren(&c.func) {
            Expr::Ident(f) => matches!(
                f.name.rsplit('.').next().unwrap_or(&f.name),
                "byte" | "uint8"
            ),
            _ => false,
        },
        Expr::Binary(b) => match b.op {
            BinOp::Add
            | BinOp::Sub
            | BinOp::Mul
            | BinOp::Div
            | BinOp::Mod
            | BinOp::BitAnd
            | BinOp::BitOr
            | BinOp::BitXor
            | BinOp::BitClear
            | BinOp::Shl
            | BinOp::Shr => expr_is_uint8(&b.lhs, env) && expr_is_uint8(&b.rhs, env),
            _ => false,
        },
        _ => false,
    }
}

fn is_unsigned_type(ty: &Option<Type>) -> bool {
    match ty {
        Some(Type::Basic(bt)) => matches!(
            bt,
            BasicType::Byte
                | BasicType::Uint8
                | BasicType::Uint16
                | BasicType::Uint32
                | BasicType::Uint64
                | BasicType::Uint
                | BasicType::Uintptr
        ),
        Some(Type::Named(n)) => {
            let tail = n.rsplit('.').next().unwrap_or(n);
            matches!(
                tail,
                "byte" | "uint8" | "uint16" | "uint32" | "uint64" | "uint" | "uintptr"
            )
        }
        _ => false,
    }
}

/// Range over a slice of unsigned elements or over a string yields non-negative values.
fn range_value_interval(ty: Option<&Type>) -> Interval {
    match ty {
        Some(Type::Slice(inner)) | Some(Type::Array(_, inner)) => match &**inner {
            Type::Basic(BasicType::Byte) | Type::Basic(BasicType::Uint8) => {
                Interval::new(0, 255)
            }
            t if is_unsigned_type(&Some(t.clone())) => Interval::new(0, INTERVAL_MAX),
            _ => Interval::unknown(),
        },
        Some(Type::Basic(BasicType::String)) => Interval::new(0, INTERVAL_MAX),
        Some(Type::Named(n)) if n == "string" => Interval::new(0, INTERVAL_MAX),
        _ => Interval::unknown(),
    }
}

fn loop_bound(loop_ctx: Option<&LoopContext>, v: &str, slice: &str) -> bool {
    loop_ctx.map_or(false, |lc| {
        lc.bounded_indices.get(v).map_or(false, |bs| bs == slice)
    })
}

fn loop_slack(loop_ctx: Option<&LoopContext>, v: &str, slice: &str) -> i64 {
    loop_ctx.map_or(0, |lc| {
        if lc.bounded_indices.get(v).map_or(false, |bs| bs == slice) {
            lc.slack.get(v).copied().unwrap_or(0)
        } else {
            0
        }
    })
}

/// `len(s) - k` (k >= 1): the index sits `k` below the slice's own length.
fn index_len_minus_offset(e: &Expr) -> Option<(String, i64)> {
    let Expr::Binary(b) = unwrap_paren(e) else {
        return None;
    };
    let (call, k) = match b.op {
        BinOp::Sub => (&b.lhs, eval_const_int(&b.rhs)?),
        BinOp::Add => (&b.lhs, -eval_const_int(&b.rhs)?),
        _ => return None,
    };
    let name = extract_len_call_target(call)?;
    Some((name, k))
}

fn format_index_expr(e: &Expr) -> String {
    match unwrap_paren(e) {
        Expr::Ident(id) => id.name.rsplit('.').next().unwrap_or(&id.name).to_string(),
        Expr::Literal(Literal::Int(v, _)) => v.to_string(),
        Expr::Field(_) => expr_field_or_ident_key(e).unwrap_or_else(|| "_".to_string()),
        Expr::Call(c) => {
            let f = match &*c.func {
                Expr::Ident(id) => id.name.rsplit('.').next().unwrap_or("f").to_string(),
                _ => "f".to_string(),
            };
            let args: Vec<String> = c.args.iter().map(format_index_expr).collect();
            format!("{}({})", f, args.join(", "))
        }
        Expr::Binary(b) => {
            let op = match b.op {
                BinOp::Add => "+",
                BinOp::Sub => "-",
                BinOp::Mul => "*",
                BinOp::Div => "/",
                BinOp::Mod => "%",
                BinOp::BitAnd => "&",
                BinOp::BitOr => "|",
                BinOp::BitXor => "^",
                BinOp::Shl => "<<",
                BinOp::Shr => ">>",
                BinOp::And => "&&",
                BinOp::Or => "||",
                BinOp::Eq => "==",
                BinOp::Ne => "!=",
                BinOp::Lt => "<",
                BinOp::Le => "<=",
                BinOp::Gt => ">",
                BinOp::Ge => ">=",
                BinOp::BitClear => "&",
                BinOp::Arrow => "<-",
            };
            format!(
                "{} {} {}",
                format_index_expr(&b.lhs),
                op,
                format_index_expr(&b.rhs)
            )
        }
        Expr::Index(i) => format!(
            "{}[{}]",
            format_index_expr(&i.base),
            format_index_expr(&i.index)
        ),
        _ => "_".to_string(),
    }
}

fn is_nil_expr(e: &Expr) -> bool {
    matches!(e, Expr::Literal(Literal::Nil(_)))
}

fn is_known_non_nil(e: &Expr) -> bool {
    match e {
        Expr::Unary(u) => u.op == UnOp::Addr, // &x is non-nil
        Expr::ChanMake(_) => true,            // make(...) returns non-nil
        Expr::CompositeLit(_) => true,        // T{...} is value / non-nil
        Expr::Call(c) => {
            if let Expr::Ident(id) = &*c.func {
                id.name == "new" || id.name == "builtin.new" || id.name == "make" || id.name == "builtin.make"
            } else {
                false
            }
        }
        _ => false,
    }
}

fn is_known_nil(e: &Expr) -> bool {
    is_nil_expr(e)
}

/// An untyped float constant with an integral value (`1e3`) used where an integer is
/// required denotes exactly that integer in Go.
fn const_int_from_float(f: f64) -> Option<i64> {
    if f.is_finite() && f.fract() == 0.0 && f >= -9.007_199_254_740_992e15 && f <= 9.007_199_254_740_992e15 {
        Some(f as i64)
    } else {
        None
    }
}

fn eval_const_int(e: &Expr) -> Option<i64> {
    match e {
        Expr::Literal(Literal::Int(v, _)) => Some(*v),
        Expr::Literal(Literal::Float(f, _)) => const_int_from_float(*f),
        Expr::Unary(u) if u.op == UnOp::Neg => eval_const_int(&u.operand).map(|v| -v),
        Expr::Paren(p) => eval_const_int(p),
        _ => None,
    }
}

fn is_constant_zero(e: &Expr) -> bool {
    eval_const_int(e) == Some(0)
}

fn is_constant_non_zero(e: &Expr) -> bool {
    match eval_const_int(e) {
        Some(v) => v != 0,
        None => match e {
            Expr::Literal(Literal::Float(f, _)) => *f != 0.0,
            _ => false,
        },
    }
}

fn collect_idents_in_expr(e: &Expr, idents: &mut HashSet<String>) {
    match e {
        Expr::Ident(id) => { idents.insert(id.name.clone()); }
        Expr::Binary(b) => {
            collect_idents_in_expr(&b.lhs, idents);
            collect_idents_in_expr(&b.rhs, idents);
        }
        Expr::Unary(u) => collect_idents_in_expr(&u.operand, idents),
        Expr::Call(c) => {
            collect_idents_in_expr(&c.func, idents);
            for a in &c.args { collect_idents_in_expr(a, idents); }
        }
        Expr::Index(i) => {
            collect_idents_in_expr(&i.base, idents);
            collect_idents_in_expr(&i.index, idents);
        }
        Expr::Slice(s) => {
            collect_idents_in_expr(&s.base, idents);
            if let Some(ref l) = s.low { collect_idents_in_expr(l, idents); }
            if let Some(ref h) = s.high { collect_idents_in_expr(h, idents); }
        }
        Expr::Field(f) => collect_idents_in_expr(&f.base, idents),
        Expr::CompositeLit(cl) => {
            for elem in &cl.elems { collect_idents_in_expr(elem, idents); }
        }
        Expr::FuncLit(fl) => {
            // inside func literal, collect variables used in body
            for stmt in &fl.body.stmts {
                collect_idents_in_stmt(stmt, idents);
            }
        }
        Expr::Paren(p) => collect_idents_in_expr(p, idents),
        _ => {}
    }
}

fn collect_idents_in_stmt(stmt: &Stmt, idents: &mut HashSet<String>) {
    match stmt {
        Stmt::Assign(a) => {
            for l in &a.lhs { collect_idents_in_expr(l, idents); }
            for r in &a.rhs { collect_idents_in_expr(r, idents); }
        }
        Stmt::Expr(e) => collect_idents_in_expr(&e.expr, idents),
        Stmt::If(i) => {
            collect_idents_in_expr(&i.cond, idents);
            for s in &i.then.stmts { collect_idents_in_stmt(s, idents); }
        }
        Stmt::For(f) => {
            for s in &f.body.stmts { collect_idents_in_stmt(s, idents); }
        }
        Stmt::Return(r) => {
            for v in &r.values { collect_idents_in_expr(v, idents); }
        }
        Stmt::Send(s) => {
            collect_idents_in_expr(&s.ch, idents);
            collect_idents_in_expr(&s.val, idents);
        }
        _ => {}
    }
}

// ─── Keller-VIR Lowering & SMT Helpers ─────────────────────────────────────────

/// Lower a Go AST function to an optimized `VirFunction` (via Keller-VIR SSA/opt pass).
pub fn lower_to_vir_function(func: &Function) -> VirFunction {
    let mut params = Vec::new();
    if let Some(ref recv) = func.receiver {
        params.push(VirParam {
            name: recv.name.clone().unwrap_or_else(|| "recv".to_string()),
            ty: go_type_to_vir(&recv.ty),
        });
    }
    for (idx, p) in func.params.iter().enumerate() {
        params.push(VirParam {
            name: p.name.clone().unwrap_or_else(|| format!("arg{idx}")),
            ty: go_type_to_vir(&p.ty),
        });
    }

    let return_type = match func.results.len() {
        0 => VirType::Tuple(Vec::new()),
        1 => go_type_to_vir(&func.results[0].ty),
        _ => VirType::Tuple(func.results.iter().map(|r| go_type_to_vir(&r.ty)).collect()),
    };

    let mut named_results = Vec::new();
    for r in &func.results {
        if let Some(ref rname) = r.name {
            named_results.push(rname.clone());
        }
    }

    let mut effects = EffectSet::default();
    let mut builder = GoVirBuilder::new(named_results);
    builder.lower_block(&func.body, &mut effects);
    if !builder.cur_terminated {
        let fallback_ret = builder
            .named_results
            .first()
            .map(|n| VirExpr::Var(smt_var_name(n)));
        builder.finish_current_block(VirTerminator::Return(fallback_ret));
    }
    if effects.effects.is_empty() {
        effects.add(Effect::Pure);
    }

    let mut blocks = builder.blocks;
    if blocks.is_empty() {
        blocks.push(VirBasicBlock {
            label: "entry".to_string(),
            statements: Vec::new(),
            terminator: VirTerminator::Return(None),
        });
    }

    let vir_func = VirFunction {
        name: func.name.clone(),
        params,
        return_type,
        effects,
        blocks,
    };
    crate::vir::opt::optimize_function(vir_func)
}

struct GoVirBuilder {
    next_id: usize,
    blocks: Vec<VirBasicBlock>,
    cur_label: String,
    cur_stmts: Vec<VirStatement>,
    cur_terminated: bool,
    named_results: Vec<String>,
}

impl GoVirBuilder {
    fn new(named_results: Vec<String>) -> Self {
        let mut cur_stmts = Vec::new();
        for rname in &named_results {
            cur_stmts.push(VirStatement::Assign(
                smt_var_name(rname),
                VirExpr::ConstInt(0, 64),
            ));
        }
        Self {
            next_id: 0,
            blocks: Vec::new(),
            cur_label: "entry".to_string(),
            cur_stmts,
            cur_terminated: false,
            named_results,
        }
    }

    fn fresh_label(&mut self, prefix: &str) -> String {
        let id = self.next_id;
        self.next_id += 1;
        format!("{prefix}_{id}")
    }

    fn finish_current_block(&mut self, term: VirTerminator) {
        if !self.cur_terminated {
            let stmts = std::mem::take(&mut self.cur_stmts);
            self.blocks.push(VirBasicBlock {
                label: self.cur_label.clone(),
                statements: stmts,
                terminator: term,
            });
            self.cur_terminated = true;
        }
    }

    fn start_block(&mut self, label: String) {
        self.cur_label = label;
        self.cur_stmts = Vec::new();
        self.cur_terminated = false;
    }

    fn lower_block(&mut self, block: &Block, effects: &mut EffectSet) {
        for stmt in &block.stmts {
            if self.cur_terminated {
                break;
            }
            self.lower_stmt(stmt, effects);
        }
    }

    fn lower_stmt(&mut self, stmt: &Stmt, effects: &mut EffectSet) {
        if self.cur_terminated {
            return;
        }
        match stmt {
            Stmt::Decl(d) => {
                if let Some(ref init) = d.init {
                    collect_go_expr_obligations(init, &mut self.cur_stmts, effects);
                    let rhs = go_expr_to_vir(init);
                    for name in &d.names {
                        self.cur_stmts
                            .push(VirStatement::Assign(smt_var_name(name), rhs.clone()));
                    }
                } else {
                    for name in &d.names {
                        self.cur_stmts.push(VirStatement::Assign(
                            smt_var_name(name),
                            VirExpr::ConstInt(0, 64),
                        ));
                    }
                }
            }
            Stmt::Assign(a) => {
                for r in &a.rhs {
                    collect_go_expr_obligations(r, &mut self.cur_stmts, effects);
                }
                for (i, l) in a.lhs.iter().enumerate() {
                    if let Some(key) = expr_field_or_ident_key(l) {
                        if let Some(r) = a.rhs.get(i).or_else(|| a.rhs.first()) {
                            let rhs_vir = go_expr_to_vir(r);
                            let val_vir = if let Some(op) = a.op {
                                if op == BinOp::BitClear {
                                    VirExpr::Binary(
                                        VirBinaryOp::BitAnd,
                                        Box::new(VirExpr::Var(smt_var_name(&key))),
                                        Box::new(VirExpr::Binary(
                                            VirBinaryOp::BitXor,
                                            Box::new(rhs_vir),
                                            Box::new(VirExpr::ConstInt(-1, 64)),
                                        )),
                                    )
                                } else {
                                    VirExpr::Binary(
                                        go_binop_to_vir(op),
                                        Box::new(VirExpr::Var(smt_var_name(&key))),
                                        Box::new(rhs_vir),
                                    )
                                }
                            } else {
                                rhs_vir
                            };
                            self.cur_stmts
                                .push(VirStatement::Assign(smt_var_name(&key), val_vir));
                        }
                    }
                }
            }
            Stmt::IncDec(e, is_inc, _) => {
                if let Some(key) = expr_field_or_ident_key(e) {
                    let var = VirExpr::Var(smt_var_name(&key));
                    let op = if *is_inc { VirBinaryOp::Add } else { VirBinaryOp::Sub };
                    self.cur_stmts.push(VirStatement::Assign(
                        smt_var_name(&key),
                        VirExpr::Binary(op, Box::new(var), Box::new(VirExpr::ConstInt(1, 64))),
                    ));
                }
            }
            Stmt::Expr(e) => {
                collect_go_expr_obligations(&e.expr, &mut self.cur_stmts, effects);
            }
            Stmt::If(i) => {
                if let Some(ref init) = i.init {
                    self.lower_stmt(init, effects);
                }
                collect_go_expr_obligations(&i.cond, &mut self.cur_stmts, effects);
                let cond_vir = go_expr_to_vir(&i.cond);
                let then_label = self.fresh_label("then");
                let join_label = self.fresh_label("if_join");
                let else_label = if i.els.is_some() {
                    self.fresh_label("else")
                } else {
                    join_label.clone()
                };

                self.finish_current_block(VirTerminator::Branch {
                    guard: cond_vir,
                    then_block: then_label.clone(),
                    else_block: else_label.clone(),
                });

                self.start_block(then_label);
                self.lower_block(&i.then, effects);
                let then_reaches_join = !self.cur_terminated;
                self.finish_current_block(VirTerminator::Goto(join_label.clone()));

                let else_reaches_join = if let Some(ref els) = i.els {
                    self.start_block(else_label);
                    self.lower_block(els, effects);
                    let reaches = !self.cur_terminated;
                    self.finish_current_block(VirTerminator::Goto(join_label.clone()));
                    reaches
                } else {
                    true
                };

                if then_reaches_join || else_reaches_join {
                    self.start_block(join_label);
                }
            }
            Stmt::For(f) => {
                if let Some(ref init) = f.init {
                    self.lower_stmt(init, effects);
                }
                let head_label = self.fresh_label("for_head");
                let body_label = self.fresh_label("for_body");
                let exit_label = self.fresh_label("for_exit");

                self.finish_current_block(VirTerminator::Goto(head_label.clone()));
                self.start_block(head_label.clone());
                if let Some(ref cond) = f.cond {
                    collect_go_expr_obligations(cond, &mut self.cur_stmts, effects);
                    let cond_vir = go_expr_to_vir(cond);
                    self.finish_current_block(VirTerminator::Branch {
                        guard: cond_vir,
                        then_block: body_label.clone(),
                        else_block: exit_label.clone(),
                    });
                } else {
                    self.finish_current_block(VirTerminator::Goto(body_label.clone()));
                }

                self.start_block(body_label);
                self.lower_block(&f.body, effects);
                if !self.cur_terminated {
                    if let Some(ref post) = f.post {
                        self.lower_stmt(post, effects);
                    }
                    self.finish_current_block(VirTerminator::Goto(head_label));
                }
                self.start_block(exit_label);
            }
            Stmt::Range(r) => {
                collect_go_expr_obligations(&r.iter, &mut self.cur_stmts, effects);
                let body_label = self.fresh_label("range_body");
                let exit_label = self.fresh_label("range_exit");
                self.finish_current_block(VirTerminator::Goto(body_label.clone()));
                self.start_block(body_label);
                self.lower_block(&r.body, effects);
                self.finish_current_block(VirTerminator::Goto(exit_label.clone()));
                self.start_block(exit_label);
            }
            Stmt::Switch(s) => {
                if let Some(ref init) = s.init {
                    self.lower_stmt(init, effects);
                }
                if let Some(ref tag) = s.tag {
                    collect_go_expr_obligations(tag, &mut self.cur_stmts, effects);
                }
                let join_label = self.fresh_label("switch_join");
                let case_labels: Vec<String> = (0..s.cases.len())
                    .map(|_| self.fresh_label("case"))
                    .collect();
                if let Some(first_lbl) = case_labels.first() {
                    self.finish_current_block(VirTerminator::Goto(first_lbl.clone()));
                } else {
                    self.finish_current_block(VirTerminator::Goto(join_label.clone()));
                }
                let mut any_reaches_join = s.cases.is_empty();
                for (idx, c) in s.cases.iter().enumerate() {
                    self.start_block(case_labels[idx].clone());
                    self.lower_block(&c.body, effects);
                    if !self.cur_terminated {
                        any_reaches_join = true;
                        self.finish_current_block(VirTerminator::Goto(join_label.clone()));
                    }
                }
                if any_reaches_join {
                    self.start_block(join_label);
                }
            }
            Stmt::Return(r) => {
                for v in &r.values {
                    collect_go_expr_obligations(v, &mut self.cur_stmts, effects);
                }
                let ret_expr = if let Some(first) = r.values.first() {
                    Some(match unwrap_paren(first) {
                        Expr::Literal(Literal::Bool(b, _)) => {
                            VirExpr::ConstInt(if *b { 1 } else { 0 }, 64)
                        }
                        _ => go_expr_to_vir(first),
                    })
                } else if let Some(first_named) = self.named_results.first() {
                    Some(VirExpr::Var(smt_var_name(first_named)))
                } else {
                    None
                };
                self.finish_current_block(VirTerminator::Return(ret_expr));
            }
            Stmt::Go(g) => {
                effects.add(Effect::Thread);
                collect_go_expr_obligations(&g.call, &mut self.cur_stmts, effects);
            }
            Stmt::Send(s) => {
                effects.add(Effect::Thread);
                collect_go_expr_obligations(&s.val, &mut self.cur_stmts, effects);
            }
            Stmt::Recv(_) | Stmt::Close(_) | Stmt::Select(_) => {
                effects.add(Effect::Thread);
            }
            Stmt::Block(b) => {
                self.lower_block(b, effects);
            }
            Stmt::Defer(d) => {
                collect_go_expr_obligations(&d.call, &mut self.cur_stmts, effects);
            }
            Stmt::Branch(_, _, _) => {}
        }
    }
}

fn go_binop_to_vir(op: BinOp) -> VirBinaryOp {
    match op {
        BinOp::Add => VirBinaryOp::Add,
        BinOp::Sub => VirBinaryOp::Sub,
        BinOp::Mul => VirBinaryOp::Mul,
        BinOp::Div => VirBinaryOp::Div,
        BinOp::Mod => VirBinaryOp::Rem,
        BinOp::BitAnd | BinOp::BitClear => VirBinaryOp::BitAnd,
        BinOp::BitOr => VirBinaryOp::BitOr,
        BinOp::BitXor => VirBinaryOp::BitXor,
        BinOp::Shl => VirBinaryOp::Shl,
        BinOp::Shr => VirBinaryOp::Shr,
        BinOp::Eq => VirBinaryOp::Eq,
        BinOp::Ne => VirBinaryOp::Ne,
        BinOp::Lt => VirBinaryOp::Lt,
        BinOp::Le => VirBinaryOp::Le,
        BinOp::Gt => VirBinaryOp::Gt,
        BinOp::Ge => VirBinaryOp::Ge,
        BinOp::And => VirBinaryOp::And,
        BinOp::Or | BinOp::Arrow => VirBinaryOp::Or,
    }
}

fn go_type_to_vir(ty: &Type) -> VirType {
    match ty {
        Type::Basic(b) => match b {
            BasicType::Bool => VirType::Bool,
            BasicType::Int8 => VirType::Int(8),
            BasicType::Int16 => VirType::Int(16),
            BasicType::Int32 | BasicType::Rune => VirType::Int(32),
            BasicType::Int | BasicType::Int64 => VirType::Int(64),
            BasicType::Uint8 | BasicType::Byte => VirType::Uint(8),
            BasicType::Uint16 => VirType::Uint(16),
            BasicType::Uint32 => VirType::Uint(32),
            BasicType::Uint | BasicType::Uint64 | BasicType::Uintptr => VirType::Uint(64),
            BasicType::Float32 => VirType::Float(32),
            BasicType::Float64 | BasicType::Complex64 | BasicType::Complex128 => VirType::Float(64),
            BasicType::String => VirType::Custom("string".to_string()),
            BasicType::Error => VirType::Custom("error".to_string()),
            BasicType::Any => VirType::Custom("any".to_string()),
        },
        Type::Pointer(inner) => VirType::Pointer(Box::new(go_type_to_vir(inner))),
        Type::Slice(inner) => VirType::Pointer(Box::new(go_type_to_vir(inner))),
        Type::Array(Some(n), inner) => VirType::Array(Box::new(go_type_to_vir(inner)), *n),
        Type::Array(None, inner) => VirType::Pointer(Box::new(go_type_to_vir(inner))),
        Type::Named(n) => VirType::Custom(n.clone()),
        _ => VirType::Custom("go_val".to_string()),
    }
}

fn go_expr_to_vir(expr: &Expr) -> VirExpr {
    match expr {
        Expr::Paren(inner) => go_expr_to_vir(inner),
        Expr::Literal(lit) => match lit {
            Literal::Int(v, _) => VirExpr::ConstInt(*v as i128, 64),
            Literal::Float(f, _) => VirExpr::ConstFloat(f.to_string()),
            Literal::Bool(b, _) => VirExpr::ConstBool(*b),
            Literal::Str(s, _) => VirExpr::Var(format!("str_{}", sanitize_ident(s))),
            Literal::Nil(_) => VirExpr::ConstInt(0, 64),
        },
        Expr::Ident(id) => VirExpr::Var(smt_var_name(&id.name)),
        Expr::Field(_) => {
            if let Some(key) = expr_field_or_ident_key(expr) {
                VirExpr::Var(smt_var_name(&key))
            } else {
                VirExpr::ConstInt(0, 64)
            }
        }
        Expr::Unary(u) => match u.op {
            UnOp::Neg => VirExpr::Unary(VirUnaryOp::Neg, Box::new(go_expr_to_vir(&u.operand))),
            UnOp::Not => VirExpr::Unary(VirUnaryOp::Not, Box::new(go_expr_to_vir(&u.operand))),
            UnOp::BitNot => VirExpr::Binary(
                VirBinaryOp::BitXor,
                Box::new(go_expr_to_vir(&u.operand)),
                Box::new(VirExpr::ConstInt(-1, 64)),
            ),
            _ => VirExpr::Call {
                target: "go.unary".to_string(),
                args: vec![go_expr_to_vir(&u.operand)],
            },
        },
        Expr::Binary(b) => {
            let lhs = Box::new(go_expr_to_vir(&b.lhs));
            let rhs = Box::new(go_expr_to_vir(&b.rhs));
            if b.op == BinOp::BitClear {
                return VirExpr::Binary(
                    VirBinaryOp::BitAnd,
                    lhs,
                    Box::new(VirExpr::Binary(
                        VirBinaryOp::BitXor,
                        rhs,
                        Box::new(VirExpr::ConstInt(-1, 64)),
                    )),
                );
            }
            let op = go_binop_to_vir(b.op);
            VirExpr::Binary(op, lhs, rhs)
        }
        Expr::Call(c) => {
            let target = match unwrap_paren(&c.func) {
                Expr::Ident(id) => id.name.clone(),
                Expr::Field(f) => f.name.clone(),
                _ => "call".to_string(),
            };
            VirExpr::Call {
                target,
                args: c.args.iter().map(go_expr_to_vir).collect(),
            }
        }
        Expr::Index(idx) => VirExpr::Load {
            mem_token: "slice".to_string(),
            address: Box::new(VirExpr::Binary(
                VirBinaryOp::Add,
                Box::new(go_expr_to_vir(&idx.base)),
                Box::new(go_expr_to_vir(&idx.index)),
            )),
            ty: VirType::Int(64),
        },
        _ => VirExpr::ConstInt(0, 64),
    }
}

fn collect_go_expr_obligations(
    expr: &Expr,
    out: &mut Vec<VirStatement>,
    effects: &mut EffectSet,
) {
    match expr {
        Expr::Paren(inner) => collect_go_expr_obligations(inner, out, effects),
        Expr::Unary(u) => collect_go_expr_obligations(&u.operand, out, effects),
        Expr::Binary(b) => {
            collect_go_expr_obligations(&b.lhs, out, effects);
            collect_go_expr_obligations(&b.rhs, out, effects);
            if matches!(b.op, BinOp::Div | BinOp::Mod) {
                effects.add(Effect::Panic);
                out.push(VirStatement::Assert(
                    VirExpr::Binary(
                        VirBinaryOp::Ne,
                        Box::new(go_expr_to_vir(&b.rhs)),
                        Box::new(VirExpr::ConstInt(0, 64)),
                    ),
                    DiagnosticKind::DivisionByZero,
                ));
            }
        }
        Expr::Index(idx) => {
            effects.add(Effect::Panic);
            collect_go_expr_obligations(&idx.base, out, effects);
            collect_go_expr_obligations(&idx.index, out, effects);
            out.push(VirStatement::Assert(
                VirExpr::Binary(
                    VirBinaryOp::Ge,
                    Box::new(go_expr_to_vir(&idx.index)),
                    Box::new(VirExpr::ConstInt(0, 64)),
                ),
                DiagnosticKind::OutOfBounds,
            ));
        }
        Expr::Call(c) => {
            if let Expr::Ident(id) = unwrap_paren(&c.func) {
                if id.name == "make" || id.name == "builtin.make" || id.name == "new" || id.name == "builtin.new" {
                    effects.add(Effect::Alloc);
                } else if id.name.starts_with("fmt.") || id.name.starts_with("log.") {
                    effects.add(Effect::Io);
                } else if id.name == "panic" || id.name == "builtin.panic" {
                    effects.add(Effect::Panic);
                }
            }
            for a in &c.args {
                collect_go_expr_obligations(a, out, effects);
            }
        }
        Expr::ChanMake(_) => {
            effects.add(Effect::Alloc);
        }
        _ => {}
    }
}

fn is_float_type(ty: &Type) -> bool {
    match ty {
        Type::Basic(
            BasicType::Float32
            | BasicType::Float64
            | BasicType::Complex64
            | BasicType::Complex128,
        ) => true,
        Type::Named(n) => n == "float32" || n == "float64",
        _ => false,
    }
}

fn is_int_type(ty: &Type) -> bool {
    match ty {
        Type::Basic(
            BasicType::Int
            | BasicType::Int8
            | BasicType::Int16
            | BasicType::Int32
            | BasicType::Int64
            | BasicType::Uint
            | BasicType::Uint8
            | BasicType::Uint16
            | BasicType::Uint32
            | BasicType::Uint64
            | BasicType::Uintptr
            | BasicType::Byte
            | BasicType::Rune,
        ) => true,
        Type::Named(n) => matches!(
            n.as_str(),
            "int" | "int8" | "int16" | "int32" | "int64" | "uint" | "uint8" | "uint16"
                | "uint32" | "uint64" | "byte" | "rune"
        ),
        _ => false,
    }
}

fn is_float_expr(expr: &Expr) -> bool {
    match expr {
        Expr::Literal(Literal::Float(_, _)) => true,
        Expr::Paren(inner) => is_float_expr(inner),
        Expr::Unary(u) if u.op == UnOp::Neg => is_float_expr(&u.operand),
        Expr::Binary(b) => is_float_expr(&b.lhs) || is_float_expr(&b.rhs),
        _ => false,
    }
}

/// The element type of a slice-valued expression whose type is not written down
/// (`make([]byte, n)`, `[]byte("…")`, `[]T{…}`, `s[:]`).
fn slice_elem_type(expr: &Expr, env: &GoEnv) -> Option<Type> {
    match unwrap_paren(expr) {
        Expr::CompositeLit(cl) => match &cl.ty {
            Some(Type::Slice(t)) | Some(Type::Array(_, t)) => Some((**t).clone()),
            _ => None,
        },
        Expr::ChanMake(cm) => match &cm.ty {
            Type::Slice(t) => Some((**t).clone()),
            _ => None,
        },
        Expr::Call(c) => {
            let Expr::Ident(id) = unwrap_paren(&c.func) else {
                return None;
            };
            match id.name.as_str() {
                "[]byte" => Some(Type::Basic(BasicType::Byte)),
                "[]rune" => Some(Type::Basic(BasicType::Rune)),
                _ => None,
            }
        }
        Expr::Slice(sx) => expr_field_or_ident_key(&sx.base).and_then(|k| {
            env.vars.get(&k).and_then(|v| match v.ty.as_ref() {
                Some(Type::Slice(t)) | Some(Type::Array(_, t)) => Some((**t).clone()),
                _ => None,
            })
        }),
        _ => None,
    }
}

fn is_slice_init(expr: &Expr) -> bool {
    match unwrap_paren(expr) {
        Expr::CompositeLit(cl) => {
            matches!(&cl.ty, Some(Type::Slice(_)) | Some(Type::Array(_, _)))
        }
        Expr::ChanMake(cm) => matches!(cm.ty, Type::Slice(_)),
        Expr::Slice(_) => true,
        Expr::Call(c) => {
            if let Expr::Ident(id) = unwrap_paren(&c.func) {
                id.name == "make"
                    || id.name == "builtin.make"
                    || id.name == "append"
                    || id.name == "builtin.append"
                    // `[]byte("…")` / `[]rune("…")` conversions are slices.
                    || id.name == "[]byte"
                    || id.name == "[]rune"
            } else {
                false
            }
        }
        _ => false,
    }
}

/// Symbolic length of a slice literal: `make([]T, v)`, `make([]T, v+k)`, `make([]T, v-k)`, or
/// `make([]T, len(a))`-style expressions that reduce to a single variable.  Returns
/// `(var, offset)` with `len(slice) == var + offset`.
fn extract_symbolic_slice_len(expr: &Expr) -> Option<(String, i64)> {
    let e = unwrap_paren(expr);
    let Expr::ChanMake(cm) = e else { return None };
    if !matches!(cm.ty, Type::Slice(_)) {
        return None;
    }
    let cap = unwrap_paren(cm.cap.as_deref()?);
    if eval_const_int(cap).is_some() {
        return None;
    }
    if let Some(v) = expr_field_or_ident_key(cap) {
        return Some((v, 0));
    }
    // `make([]T, len(a)+k)` relates the new slice to `a`'s length, so record it under
    // `a`'s key just like `make([]T, n+k)` does under `n`.
    if let Some(v) = extract_len_call_target(cap) {
        return Some((v, 0));
    }
    if let Expr::Binary(b) = cap {
        if let Some(v) = expr_field_or_ident_key(&b.lhs) {
            if let Some(k) = eval_const_int(&b.rhs) {
                match b.op {
                    BinOp::Add if k >= 0 => return Some((v, k)),
                    BinOp::Sub if k >= 0 => return Some((v, -k)),
                    _ => {}
                }
            }
        }
        if let Some(v) = extract_len_call_target(&b.lhs) {
            if let Some(k) = eval_const_int(&b.rhs) {
                match b.op {
                    BinOp::Add if k >= 0 => return Some((v, k)),
                    BinOp::Sub if k >= 0 => return Some((v, -k)),
                    _ => {}
                }
            }
        }
    }
    None
}

/// `n := len(a) - k` states `len(a) == n + k`; returns `(a, k)`.
fn extract_len_relation_from_value(expr: &Expr) -> Option<(String, i64)> {
    let e = unwrap_paren(expr);
    // `n := len(s)` states len(s) == n + 0.
    if let Some(s) = extract_len_call_target(e) {
        return Some((s, 0));
    }
    let Expr::Binary(b) = e else { return None };
    if b.op != BinOp::Sub {
        return None;
    }
    let s = extract_len_call_target(&b.lhs)?;
    let k = eval_const_int(&b.rhs)?;
    if k < 0 {
        return None;
    }
    Some((s, k))
}

fn extract_slice_len(expr: &Expr, env: &GoEnv) -> Option<usize> {
    match unwrap_paren(expr) {
        Expr::CompositeLit(cl) => {
            if let Some(Type::Array(Some(n), _)) = &cl.ty {
                return Some(*n);
            }
            if matches!(&cl.ty, Some(Type::Slice(_)) | Some(Type::Array(None, _)))
                && !cl
                    .elems
                    .iter()
                    .any(|e| matches!(e, Expr::KeyValue(_, _, _)))
            {
                return Some(cl.elems.len());
            }
            None
        }
        Expr::Call(c) => {
            // `[]byte("…")` / `[]rune("…")`: one element per byte / rune.
            let Expr::Ident(id) = &*c.func else { return None };
            if c.args.len() != 1 {
                return None;
            }
            let Expr::Literal(Literal::Str(s, _)) = unwrap_paren(&c.args[0]) else {
                return None;
            };
            match id.name.as_str() {
                "[]byte" => Some(s.len()),
                "[]rune" => Some(s.chars().count()),
                _ => None,
            }
        }
        Expr::ChanMake(cm) if matches!(cm.ty, Type::Slice(_)) => {
            let cap_expr = cm.cap.as_deref()?;
            if let Some(n) = eval_const_int(cap_expr) {
                if n >= 0 {
                    return Some(n as usize);
                }
            } else if let Some(key) = expr_field_or_ident_key(cap_expr) {
                let iv = env.get_interval(&key);
                if iv.is_constant() && iv.min >= 0 {
                    return Some(iv.min as usize);
                }
            }
            None
        }
        _ => {
            if let Some(key) = expr_field_or_ident_key(expr) {
                return env.vars.get(&key).and_then(|v| v.slice_len);
            }
            None
        }
    }
}

fn collect_mutated_vars_in_block(block: &Block, out: &mut HashSet<String>) {
    for stmt in &block.stmts {
        collect_mutated_vars_in_stmt(stmt, out);
    }
}

fn collect_mutated_vars_in_stmt(stmt: &Stmt, out: &mut HashSet<String>) {
    match stmt {
        Stmt::Assign(a) => {
            for l in &a.lhs {
                if let Some(key) = expr_field_or_ident_key(l) {
                    out.insert(key);
                }
            }
        }
        Stmt::Decl(d) => {
            for name in &d.names {
                out.insert(name.clone());
            }
        }
        Stmt::IncDec(e, _, _) => {
            if let Some(key) = expr_field_or_ident_key(e) {
                out.insert(key);
            }
        }
        Stmt::If(i) => {
            if let Some(ref init) = i.init {
                collect_mutated_vars_in_stmt(init, out);
            }
            collect_mutated_vars_in_block(&i.then, out);
            if let Some(ref els) = i.els {
                collect_mutated_vars_in_block(els, out);
            }
        }
        Stmt::For(f) => {
            if let Some(ref init) = f.init {
                collect_mutated_vars_in_stmt(init, out);
            }
            if let Some(ref post) = f.post {
                collect_mutated_vars_in_stmt(post, out);
            }
            collect_mutated_vars_in_block(&f.body, out);
        }
        Stmt::Range(r) => {
            if let Some(ref k) = r.key {
                out.insert(k.clone());
            }
            if let Some(ref v) = r.val {
                out.insert(v.clone());
            }
            collect_mutated_vars_in_block(&r.body, out);
        }
        Stmt::Switch(s) => {
            if let Some(ref init) = s.init {
                collect_mutated_vars_in_stmt(init, out);
            }
            for c in &s.cases {
                collect_mutated_vars_in_block(&c.body, out);
            }
        }
        Stmt::Select(s) => {
            for c in &s.cases {
                if let Some(ref comm) = c.comm {
                    collect_mutated_vars_in_stmt(comm, out);
                }
                collect_mutated_vars_in_block(&c.body, out);
            }
            if let Some(ref def) = s.default {
                collect_mutated_vars_in_block(def, out);
            }
        }
        Stmt::Block(b) => collect_mutated_vars_in_block(b, out),
        _ => {}
    }
}

fn widen_loop_mutations(body: &Block, post: Option<&Stmt>, env: &mut GoEnv) {
    let mut body_mutated = HashSet::new();
    collect_mutated_vars_in_block(body, &mut body_mutated);

    for name in &body_mutated {
        env.set_interval(name, Interval::unknown());
        env.non_eq_consts.remove(name);
    }

    if let Some(post_stmt) = post {
        if let Stmt::IncDec(e, is_inc, _) = post_stmt {
            if let Some(name) = expr_field_or_ident_key(e) {
                if !body_mutated.contains(&name) {
                    let cur = env.get_interval(&name);
                    let next = if *is_inc && cur.min > INTERVAL_MIN {
                        Interval::new(cur.min, INTERVAL_MAX)
                    } else if !*is_inc && cur.max < INTERVAL_MAX {
                        Interval::new(INTERVAL_MIN, cur.max)
                    } else {
                        Interval::unknown()
                    };
                    env.set_interval(&name, next);
                    env.non_eq_consts.remove(&name);
                    return;
                }
            }
        }
        if let Stmt::Assign(a) = post_stmt {
            if a.lhs.len() == 1 {
                if let Some(name) = expr_field_or_ident_key(&a.lhs[0]) {
                    if !body_mutated.contains(&name) {
                        let cur = env.get_interval(&name);
                        let step = a.rhs.first().and_then(eval_const_int);
                        let next = match (a.op, step) {
                            (Some(BinOp::Add), Some(c)) if c >= 0 && cur.min > INTERVAL_MIN => {
                                Some(Interval::new(cur.min, INTERVAL_MAX))
                            }
                            (Some(BinOp::Sub), Some(c)) if c >= 0 && cur.max < INTERVAL_MAX => {
                                Some(Interval::new(INTERVAL_MIN, cur.max))
                            }
                            _ => None,
                        };
                        if let Some(iv) = next {
                            env.set_interval(&name, iv);
                            env.non_eq_consts.remove(&name);
                            return;
                        }
                    }
                }
            }
        }
        let mut post_mutated = HashSet::new();
        collect_mutated_vars_in_stmt(post_stmt, &mut post_mutated);
        for name in post_mutated {
            env.set_interval(&name, Interval::unknown());
            env.non_eq_consts.remove(&name);
        }
    }
}

fn go_expr_to_smt_vir_and_vars(expr: &Expr, env: &GoEnv) -> Option<(VirExpr, Vec<String>)> {
    let mut vars = Vec::new();
    let vir = go_expr_to_smt_vir_rec(expr, env, &mut vars)?;
    Some((vir, vars))
}

fn go_expr_to_smt_vir_rec(
    expr: &Expr,
    env: &GoEnv,
    vars: &mut Vec<String>,
) -> Option<VirExpr> {
    match expr {
        Expr::Paren(inner) => go_expr_to_smt_vir_rec(inner, env, vars),
        Expr::Literal(Literal::Int(v, _)) => Some(VirExpr::ConstInt(*v as i128, 64)),
        Expr::Ident(_) | Expr::Field(_) => {
            let key = expr_field_or_ident_key(expr)?;
            if env.vars.get(&key).map_or(false, |v| v.is_float) {
                return None;
            }
            if !vars.contains(&key) {
                vars.push(key.clone());
            }
            Some(VirExpr::Var(smt_var_name(&key)))
        }
        Expr::Unary(u) if u.op == UnOp::Neg => {
            let inner = go_expr_to_smt_vir_rec(&u.operand, env, vars)?;
            Some(VirExpr::Unary(VirUnaryOp::Neg, Box::new(inner)))
        }
        Expr::Unary(u) if u.op == UnOp::BitNot => {
            let inner = go_expr_to_smt_vir_rec(&u.operand, env, vars)?;
            Some(VirExpr::Binary(
                VirBinaryOp::BitXor,
                Box::new(inner),
                Box::new(VirExpr::ConstInt(-1, 64)),
            ))
        }
        Expr::Binary(b) => {
            if b.op == BinOp::BitClear {
                let lhs = go_expr_to_smt_vir_rec(&b.lhs, env, vars)?;
                let rhs = go_expr_to_smt_vir_rec(&b.rhs, env, vars)?;
                return Some(VirExpr::Binary(
                    VirBinaryOp::BitAnd,
                    Box::new(lhs),
                    Box::new(VirExpr::Binary(
                        VirBinaryOp::BitXor,
                        Box::new(rhs),
                        Box::new(VirExpr::ConstInt(-1, 64)),
                    )),
                ));
            }
            let op = match b.op {
                BinOp::Add => VirBinaryOp::Add,
                BinOp::Sub => VirBinaryOp::Sub,
                BinOp::Mul => {
                    if eval_const_int(&b.lhs).is_none() && eval_const_int(&b.rhs).is_none() {
                        return None;
                    }
                    VirBinaryOp::Mul
                }
                BinOp::BitAnd => VirBinaryOp::BitAnd,
                BinOp::BitOr => VirBinaryOp::BitOr,
                BinOp::BitXor => VirBinaryOp::BitXor,
                BinOp::Shl => VirBinaryOp::Shl,
                BinOp::Shr => VirBinaryOp::Shr,
                _ => return None,
            };
            let lhs = go_expr_to_smt_vir_rec(&b.lhs, env, vars)?;
            let rhs = go_expr_to_smt_vir_rec(&b.rhs, env, vars)?;
            Some(VirExpr::Binary(op, Box::new(lhs), Box::new(rhs)))
        }
        Expr::Call(c) => {
            if let Expr::Ident(fn_id) = unwrap_paren(&c.func) {
                if fn_id.name == "len" || fn_id.name == "builtin.len" {
                    if let Some(s_key) = c.args.first().and_then(expr_field_or_ident_key) {
                        if let Some(ext) = env.vars.get(&s_key).and_then(|v| v.slice_len) {
                            return Some(VirExpr::ConstInt(ext as i128, 64));
                        }
                    }
                }
            }
            None
        }
        _ => None,
    }
}

fn expr_selector_base_key(expr: &Expr) -> Option<String> {
    match unwrap_paren(expr) {
        Expr::Ident(id) => Some(id.name.clone()),
        Expr::Field(f) => {
            let base = expr_selector_base_key(&f.base)?;
            Some(format!("{base}.{}", f.name))
        }
        Expr::Unary(u) if u.op == UnOp::Deref => expr_selector_base_key(&u.operand),
        Expr::TypeAssert(ta) => expr_selector_base_key(&ta.base),
        _ => None,
    }
}

fn expr_field_or_ident_key(expr: &Expr) -> Option<String> {
    match unwrap_paren(expr) {
        Expr::Ident(id) => Some(id.name.clone()),
        Expr::Field(f) => {
            let base = expr_selector_base_key(&f.base)?;
            Some(format!("{base}.{}", f.name))
        }
        _ => None,
    }
}

/// Key naming an *indexable container*: an identifier, a field chain, or an element of
/// one (`a[i]`, `m[k][j]`) rendered as a stable string. Dimensions need this so that
/// `for j := range a[i]` binds `j` to the container `a[i]` that `a[i][j]` indexes.
/// It is deliberately separate from `expr_field_or_ident_key`, which drives assignment
/// target dispatch and must keep treating element writes as element writes.
fn index_container_key(expr: &Expr) -> Option<String> {
    match unwrap_paren(expr) {
        Expr::Index(ix) => {
            let base = index_container_key(&ix.base)?;
            let idx = expr_field_or_ident_key(&ix.index)
                .or_else(|| eval_const_int(&ix.index).map(|v| v.to_string()))?;
            Some(format!("{base}[{idx}]"))
        }
        other => expr_field_or_ident_key(other),
    }
}

fn unwrap_paren(mut expr: &Expr) -> &Expr {
    while let Expr::Paren(inner) = expr {
        expr = inner;
    }
    expr
}

fn smt_var_name(name: &str) -> String {
    let clean = sanitize_ident(name);
    match clean.as_str() {
        "div" | "mod" | "and" | "or" | "not" | "select" | "store" | "abs" | "ite"
        | "true" | "false" | "as" | "let" | "distinct" | "xor" | "assert" | "Int"
        | "Bool" | "Real" => format!("v_{clean}"),
        _ => clean,
    }
}

fn format_z3_witness(vars: &[String], model: &HashMap<String, String>) -> String {
    let mut parts = Vec::new();
    for v in vars {
        let smt_name = smt_var_name(v);
        if let Some(val) = model.get(&smt_name).or_else(|| model.get(v)) {
            parts.push(format!("{v}={val}"));
        }
    }
    if parts.is_empty() {
        "counterexample found".to_string()
    } else {
        parts.join(", ")
    }
}
