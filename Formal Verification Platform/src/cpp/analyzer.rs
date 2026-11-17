//! C++ Invariant Verification Engine.
//!
//! Verifies 7 critical C++ defect classes:
//! 1. `cpp-iterator-invalidation`: Vector modification while iterating or using invalid iterators
//! 2. `cpp-pure-virtual-call`: Calling pure virtual method from constructor/destructor or deleted object
//! 3. `cpp-use-after-delete`: Accessing pointer after delete or delete[]
//! 4. `cpp-double-delete`: Deleting pointer twice without nulling
//! 5. `cpp-null-deref`: Pointer dereference without null check
//! 6. `cpp-vector-oob`: Unbounded vector index vec[i] or .at(i)
//! 7. `cpp-div-by-zero`: Division by variable that can evaluate to 0

use crate::cpp::ast::*;
use crate::cpp::lower::{
    count_braces, cpp_expr_canonical_name, cpp_expr_to_vir, cpp_expr_to_vir_and_vars,
    cpp_divisor_never_zero, cpp_divisor_strip_casts, extract_balanced_delim,
    extract_divisors_from_line, is_cpp_scalar_cast_type,
    extract_paren_expr, format_z3_witness,
    lower_function_to_vir, parse_cpp_expr, sanitize_cpp_ident, CppBinaryOp, CppExpr, CppUnaryOp,
    Interval, UNKNOWN_BOUND,
};
use crate::langaudit::Finding;
use crate::python::solver::SolverVerdict;
use crate::vir::ast::{VirBinaryOp, VirExpr, VirFunction, VirTerminator, VirUnaryOp};
use crate::vir::interproc::{FunctionSummary, ProgramSummaries, VirInterval};
use crate::vir::obligations::discharge_vir_obligation;
use std::collections::{HashMap, HashSet};

fn next_pow2_minus_1(v: u64) -> i64 {
    if v == 0 {
        return 0;
    }
    let lz = v.leading_zeros();
    if lz == 0 {
        UNKNOWN_BOUND
    } else {
        let mask = u64::MAX >> lz;
        (mask as i64).min(UNKNOWN_BOUND)
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PtrState {
    Null,
    NonNull,
    Allocated {
        region_id: usize,
        extent: Option<i64>,
    },
    Deleted {
        region_id: Option<usize>,
    },
    Multi(Vec<PtrState>),
    Unknown,
}

impl PtrState {
    pub fn may_be_deleted(&self) -> bool {
        match self {
            PtrState::Deleted { .. } => true,
            PtrState::Multi(list) => list.iter().any(|s| s.may_be_deleted()),
            _ => false,
        }
    }

    pub fn may_be_null(&self) -> bool {
        match self {
            PtrState::Null => true,
            PtrState::Multi(list) => list.iter().any(|s| s.may_be_null()),
            _ => false,
        }
    }

    pub fn collect_regions(&self, out: &mut Vec<usize>) {
        match self {
            PtrState::Allocated { region_id, .. }
            | PtrState::Deleted {
                region_id: Some(region_id),
            } => {
                if !out.contains(region_id) {
                    out.push(*region_id);
                }
            }
            PtrState::Multi(list) => {
                for s in list {
                    s.collect_regions(out);
                }
            }
            _ => {}
        }
    }

    pub fn strip_null(&self) -> Self {
        match self {
            PtrState::Null | PtrState::Unknown => PtrState::NonNull,
            PtrState::Multi(list) => {
                let filtered: Vec<PtrState> = list
                    .iter()
                    .filter(|s| !matches!(s, PtrState::Null))
                    .cloned()
                    .collect();
                match filtered.len() {
                    0 => PtrState::NonNull,
                    1 => filtered.into_iter().next().unwrap(),
                    _ => PtrState::Multi(filtered),
                }
            }
            other => other.clone(),
        }
    }

    pub fn join(&self, other: &Self) -> Self {
        if self == other {
            return self.clone();
        }
        let mut flat = Vec::new();
        let mut push_state = |s: &PtrState| match s {
            PtrState::Multi(inner) => {
                for item in inner {
                    if !flat.contains(item) {
                        flat.push(item.clone());
                    }
                }
            }
            other_s => {
                if !flat.contains(other_s) {
                    flat.push(other_s.clone());
                }
            }
        };
        push_state(self);
        push_state(other);
        if flat.len() == 1 {
            flat.into_iter().next().unwrap()
        } else {
            PtrState::Multi(flat)
        }
    }

    fn join_opt(a: Option<PtrState>, b: Option<PtrState>) -> Option<PtrState> {
        match (a, b) {
            (Some(s1), Some(s2)) => Some(s1.join(&s2)),
            (Some(s), None) | (None, Some(s)) => {
                if s.may_be_deleted() || s.may_be_null() {
                    Some(s.join(&PtrState::NonNull))
                } else {
                    Some(s)
                }
            }
            (None, None) => None,
        }
    }
}

#[derive(Debug, Clone)]
struct Env {
    vars: HashMap<String, Interval>,
    field_intervals: HashMap<String, Interval>,
    non_zero_vars: HashSet<String>,
    unsigned_vars: HashSet<String>,
    guarded_indices: HashSet<String>,
    guarded_ptrs: HashSet<String>,
    pointers: HashMap<String, PtrState>,
    field_pointers: HashMap<String, PtrState>,
    freed_regions: HashSet<usize>,
    next_region_id: usize,
    class_members: HashSet<String>,
    local_vars: HashSet<String>,
    /// Variables whose declared type is a user-defined class, so `a / b` is an
    /// overloaded `operator/` rather than builtin integer division.
    class_typed: HashSet<String>,
    path_assumptions: Vec<(HashSet<String>, VirExpr)>,
}

/// Names that are never a user-defined class: builtin arithmetic and the `std`
/// types that behave like them.
fn is_builtin_cpp_type(ty: &str) -> bool {
    let t = ty
        .trim()
        .trim_start_matches("const ")
        .trim_end_matches('&')
        .trim();
    let base = match t.find('<') {
        Some(p) => t[..p].trim(),
        None => t,
    };
    matches!(
        base,
        "void"
            | "bool"
            | "char"
            | "wchar_t"
            | "char8_t"
            | "char16_t"
            | "char32_t"
            | "short"
            | "int"
            | "long"
            | "float"
            | "double"
            | "signed"
            | "unsigned"
            | "auto"
            | "size_t"
            | "ssize_t"
            | "ptrdiff_t"
            | "int8_t"
            | "int16_t"
            | "int32_t"
            | "int64_t"
            | "uint8_t"
            | "uint16_t"
            | "uint32_t"
            | "uint64_t"
            | "intmax_t"
            | "uintmax_t"
    )
}

impl Env {
    fn from_func(func: &FunctionDecl, class_members: HashSet<String>) -> Self {
        let mut unsigned_vars = HashSet::new();
        let mut local_vars = HashSet::new();
        let mut class_typed = HashSet::new();
        for p in &func.params {
            local_vars.insert(p.name.clone());
            let t = p.type_name.as_str();
            if t.contains("unsigned") || t.contains("size_t") || t.contains("uint") {
                unsigned_vars.insert(p.name.clone());
            }
            if !p.type_name.trim().is_empty()
                && !is_builtin_cpp_type(&p.type_name)
                && !p.type_name.contains('*')
            {
                class_typed.insert(p.name.clone());
            }
        }
        Self {
            vars: HashMap::new(),
            field_intervals: HashMap::new(),
            non_zero_vars: HashSet::new(),
            unsigned_vars,
            guarded_indices: HashSet::new(),
            guarded_ptrs: HashSet::new(),
            pointers: HashMap::new(),
            field_pointers: HashMap::new(),
            freed_regions: HashSet::new(),
            next_region_id: 1,
            class_members,
            local_vars,
            class_typed,
            path_assumptions: Vec::new(),
        }
    }

    fn alloc_region(&mut self) -> usize {
        let id = self.next_region_id;
        self.next_region_id += 1;
        id
    }

    fn normalize_path(&self, raw: &str) -> String {
        let s = raw.trim().replace("->", ".");
        let s = s.strip_prefix("(*this).").map(|r| format!("this.{}", r)).unwrap_or(s);
        if !s.contains('.') && self.class_members.contains(&s) && !self.local_vars.contains(&s) {
            return format!("this.{}", s);
        }
        s
    }

    fn resolve_ptr_state(&self, state: &PtrState) -> PtrState {
        match state {
            PtrState::Allocated { region_id, .. } if self.freed_regions.contains(region_id) => {
                PtrState::Deleted {
                    region_id: Some(*region_id),
                }
            }
            PtrState::Multi(list) => {
                let mapped: Vec<PtrState> = list.iter().map(|s| self.resolve_ptr_state(s)).collect();
                let mut dedup = Vec::new();
                for s in mapped {
                    if !dedup.contains(&s) {
                        dedup.push(s);
                    }
                }
                if dedup.len() == 1 {
                    dedup.into_iter().next().unwrap()
                } else {
                    PtrState::Multi(dedup)
                }
            }
            other => other.clone(),
        }
    }

    fn get_ptr_state(&self, name: &str) -> Option<PtrState> {
        let key = self.normalize_path(name);
        let raw = if key.contains('.') {
            self.field_pointers.get(&key)
        } else {
            self.pointers.get(&key)
        }?;
        Some(self.resolve_ptr_state(raw))
    }

    fn set_ptr_state(&mut self, name: &str, state: PtrState) {
        let key = self.normalize_path(name);
        self.invalidate_var_assumptions(&key);
        match &state {
            PtrState::Null => {
                self.guarded_ptrs.remove(&key);
                self.non_zero_vars.remove(&key);
            }
            PtrState::Allocated { .. } | PtrState::NonNull => {
                self.non_zero_vars.insert(key.clone());
            }
            _ => {}
        }
        if key.contains('.') {
            self.field_pointers.insert(key, state);
        } else {
            self.pointers.insert(key, state);
        }
    }

    fn delete_ptr(&mut self, name: &str) {
        let key = self.normalize_path(name);
        let current = self.get_ptr_state(&key).unwrap_or(PtrState::Unknown);
        let mut regions = Vec::new();
        current.collect_regions(&mut regions);
        for r in &regions {
            self.freed_regions.insert(*r);
        }
        let primary_region = regions.first().copied();
        self.guarded_ptrs.remove(&key);
        self.non_zero_vars.remove(&key);
        let del_state = PtrState::Deleted {
            region_id: primary_region,
        };
        if key.contains('.') {
            self.field_pointers.insert(key, del_state);
        } else {
            self.pointers.insert(key, del_state);
        }
    }

    fn all_tracked_pointers(&self) -> Vec<(String, PtrState)> {
        let mut out = Vec::new();
        for (k, v) in &self.pointers {
            out.push((k.clone(), self.resolve_ptr_state(v)));
        }
        for (k, v) in &self.field_pointers {
            out.push((k.clone(), self.resolve_ptr_state(v)));
        }
        out
    }

    fn is_non_zero(&self, name: &str) -> bool {
        let key = self.normalize_path(name);
        if self.non_zero_vars.contains(&key) || self.non_zero_vars.contains(name) {
            return true;
        }
        let iv = self.get_interval(&key);
        iv.is_strictly_positive() || iv.is_strictly_negative()
    }

    fn mark_non_zero(&mut self, name: &str) {
        let key = self.normalize_path(name);
        self.non_zero_vars.insert(key);
    }

    fn remove_non_zero(&mut self, name: &str) {
        let key = self.normalize_path(name);
        self.non_zero_vars.remove(&key);
        self.non_zero_vars.remove(name);
    }

    fn is_guarded_ptr(&self, name: &str) -> bool {
        let key = self.normalize_path(name);
        self.guarded_ptrs.contains(&key) || self.guarded_ptrs.contains(name)
    }

    fn mark_guarded_ptr(&mut self, name: &str) {
        let key = self.normalize_path(name);
        self.guarded_ptrs.insert(key.clone());
        self.non_zero_vars.insert(key.clone());
        if let Some(cur) = self.get_ptr_state(&key) {
            let stripped = cur.strip_null();
            if key.contains('.') {
                self.field_pointers.insert(key, stripped);
            } else {
                self.pointers.insert(key, stripped);
            }
        }
    }

    fn mark_null_if_ptr(&mut self, name: &str) {
        let key = self.normalize_path(name);
        self.guarded_ptrs.remove(&key);
        self.non_zero_vars.remove(&key);
        if key.contains('.') {
            if self.field_pointers.contains_key(&key) {
                self.field_pointers.insert(key, PtrState::Null);
            }
        } else if self.pointers.contains_key(&key) {
            self.pointers.insert(key, PtrState::Null);
        }
    }

    fn get_interval(&self, name: &str) -> Interval {
        let key = self.normalize_path(name);
        if key.contains('.') {
            self.field_intervals
                .get(&key)
                .cloned()
                .unwrap_or_else(Interval::unknown)
        } else {
            self.vars
                .get(&key)
                .or_else(|| self.vars.get(name))
                .cloned()
                .unwrap_or_else(Interval::unknown)
        }
    }

    fn invalidate_var_assumptions(&mut self, name: &str) {
        let key = self.normalize_path(name);
        self.path_assumptions
            .retain(|(deps, _)| !deps.contains(&key) && !deps.contains(name));
    }

    fn has_path_assumption_for(&self, vars: &[String]) -> bool {
        let norm_vars: HashSet<String> = vars.iter().map(|v| self.normalize_path(v)).collect();
        self.path_assumptions.iter().any(|(deps, _)| {
            deps.iter()
                .any(|d| norm_vars.contains(&self.normalize_path(d)) || vars.contains(d))
        })
    }

    fn set_var_interval(&mut self, name: &str, iv: Interval) {
        let key = self.normalize_path(name);
        self.invalidate_var_assumptions(&key);
        if iv.is_strictly_positive() || iv.is_strictly_negative() {
            self.non_zero_vars.insert(key.clone());
        } else {
            self.non_zero_vars.remove(&key);
            self.non_zero_vars.remove(name);
        }
        if key.contains('.') {
            if iv == Interval::unknown() {
                self.field_intervals.remove(&key);
            } else {
                self.field_intervals.insert(key, iv);
            }
        } else if iv == Interval::unknown() {
            self.vars.remove(&key);
        } else {
            self.vars.insert(key, iv);
        }
    }

    fn weak_update_var_interval(&mut self, name: &str, iv: Interval) {
        let cur = self.get_interval(name);
        let merged = cur.union(&iv);
        self.set_var_interval(name, merged);
    }

    fn refine_var(&mut self, name: &str, new_min: Option<i64>, new_max: Option<i64>) {
        let key = self.normalize_path(name);
        let mut cur = self.get_interval(&key);
        if let Some(mn) = new_min {
            if mn > -UNKNOWN_BOUND {
                cur.min = cur.min.max(mn);
            }
        }
        if let Some(mx) = new_max {
            if mx < UNKNOWN_BOUND {
                cur.max = cur.max.min(mx);
            }
        }
        if cur.is_strictly_positive() || cur.is_strictly_negative() {
            self.non_zero_vars.insert(key.clone());
        } else if cur.is_constant() && cur.min == 0 {
            self.non_zero_vars.remove(&key);
            self.non_zero_vars.remove(name);
        }
        if cur != Interval::unknown() {
            if key.contains('.') {
                self.field_intervals.insert(key, cur);
            } else {
                self.vars.insert(key, cur);
            }
        }
    }

    fn lookup_summary<'a>(
        summaries: &'a ProgramSummaries,
        callee: &str,
        current_class: Option<&str>,
    ) -> Option<&'a FunctionSummary> {
        if let Some(s) = summaries.get(callee) {
            return Some(s);
        }
        if let Some(cls) = current_class {
            let qualified = format!("{}::{}", cls, callee);
            if let Some(s) = summaries.get(&qualified) {
                return Some(s);
            }
        }
        if let Some((_, short)) = callee.rsplit_once("::") {
            if let Some(s) = summaries.get(short) {
                return Some(s);
            }
        }
        let suffix = format!("::{}", callee);
        let mut matches = summaries
            .summaries
            .iter()
            .filter(|(k, _)| k.ends_with(&suffix));
        if let Some((_, first)) = matches.next() {
            if matches.next().is_none() {
                return Some(first);
            }
        }
        None
    }

    fn eval_interval_with_summaries(
        &self,
        expr: &CppExpr,
        container_sizes: &HashMap<String, usize>,
        summaries: &ProgramSummaries,
        current_class: Option<&str>,
    ) -> Interval {
        match expr {
            CppExpr::IntLit(v) => Interval::point(*v),
            CppExpr::BoolLit(b) => Interval::point(if *b { 1 } else { 0 }),
            CppExpr::NullLit => Interval::point(0),
            CppExpr::Var(name) => self.get_interval(name),
            CppExpr::Member { .. } => {
                if let Some(path) = cpp_expr_canonical_name(expr) {
                    self.get_interval(&path)
                } else {
                    Interval::unknown()
                }
            }
            CppExpr::SizeCall(vname) => container_sizes
                .get(vname)
                .map(|&sz| Interval::point(sz as i64))
                .unwrap_or_else(|| Interval::new(0, UNKNOWN_BOUND)),
            CppExpr::Call { callee, .. } => {
                if let Some(sum) = Self::lookup_summary(summaries, callee, current_class) {
                    if let Some(ref riv) = sum.return_interval {
                        let lo = (riv.min as i64).max(-UNKNOWN_BOUND);
                        let hi = (riv.max as i64).min(UNKNOWN_BOUND);
                        return Interval::new(lo, hi);
                    }
                }
                Interval::unknown()
            }
            CppExpr::MethodCall {
                receiver, method, ..
            } => {
                if method == "size" || method == "length" {
                    if let Some(path) = cpp_expr_canonical_name(receiver) {
                        if let Some(&sz) = container_sizes.get(&path) {
                            return Interval::point(sz as i64);
                        }
                    }
                }
                if let Some(sum) = Self::lookup_summary(summaries, method, current_class) {
                    if let Some(ref riv) = sum.return_interval {
                        let lo = (riv.min as i64).max(-UNKNOWN_BOUND);
                        let hi = (riv.max as i64).min(UNKNOWN_BOUND);
                        return Interval::new(lo, hi);
                    }
                }
                Interval::unknown()
            }
            CppExpr::Unary(CppUnaryOp::Plus, inner) => {
                self.eval_interval_with_summaries(inner, container_sizes, summaries, current_class)
            }
            CppExpr::Unary(CppUnaryOp::Neg, inner) => {
                let iv = self.eval_interval_with_summaries(
                    inner,
                    container_sizes,
                    summaries,
                    current_class,
                );
                let new_min = if iv.has_upper() {
                    iv.max.saturating_neg()
                } else {
                    -UNKNOWN_BOUND
                };
                let new_max = if iv.has_lower() {
                    iv.min.saturating_neg()
                } else {
                    UNKNOWN_BOUND
                };
                Interval::new(new_min, new_max)
            }
            CppExpr::Unary(CppUnaryOp::Not, _) => Interval::new(0, 1),
            CppExpr::Unary(CppUnaryOp::BitNot, inner) => {
                let iv = self.eval_interval_with_summaries(
                    inner,
                    container_sizes,
                    summaries,
                    current_class,
                );
                if iv.is_constant() {
                    Interval::point(!iv.min)
                } else {
                    Interval::unknown()
                }
            }
            CppExpr::Unary(CppUnaryOp::AddrOf | CppUnaryOp::Deref, _) => Interval::unknown(),
            CppExpr::Binary(op, lhs, rhs) => {
                let l = self.eval_interval_with_summaries(
                    lhs,
                    container_sizes,
                    summaries,
                    current_class,
                );
                let r = self.eval_interval_with_summaries(
                    rhs,
                    container_sizes,
                    summaries,
                    current_class,
                );
                match op {
                    CppBinaryOp::Add => l.add(&r),
                    CppBinaryOp::Sub => l.sub(&r),
                    CppBinaryOp::Mul => l.mul(&r),
                    CppBinaryOp::Div => {
                        if r.is_constant() && r.min != 0 && l.has_lower() && l.has_upper() {
                            let d = r.min;
                            let a = l.min / d;
                            let b = l.max / d;
                            Interval::new(a.min(b), a.max(b))
                        } else {
                            Interval::unknown()
                        }
                    }
                    CppBinaryOp::Rem => {
                        if r.is_constant() && r.min > 0 {
                            let bound = r.min - 1;
                            if l.min >= 0 {
                                Interval::new(0, bound.min(l.max))
                            } else {
                                Interval::new(-bound, bound)
                            }
                        } else {
                            Interval::unknown()
                        }
                    }
                    CppBinaryOp::BitAnd => {
                        if l.is_constant() && r.is_constant() {
                            Interval::point(l.min & r.min)
                        } else if r.min >= 0 && r.max < UNKNOWN_BOUND {
                            let hi = if l.min >= 0 && l.max < UNKNOWN_BOUND {
                                r.max.min(l.max)
                            } else {
                                r.max
                            };
                            Interval::new(0, hi)
                        } else if l.min >= 0 && l.max < UNKNOWN_BOUND {
                            Interval::new(0, l.max)
                        } else {
                            Interval::unknown()
                        }
                    }
                    CppBinaryOp::BitOr => {
                        if l.is_constant() && r.is_constant() {
                            Interval::point(l.min | r.min)
                        } else if l.min >= 0
                            && r.min >= 0
                            && l.max < UNKNOWN_BOUND
                            && r.max < UNKNOWN_BOUND
                        {
                            let hi = next_pow2_minus_1((l.max as u64) | (r.max as u64));
                            Interval::new(l.min.max(r.min), hi)
                        } else {
                            Interval::unknown()
                        }
                    }
                    CppBinaryOp::BitXor => {
                        if l.is_constant() && r.is_constant() {
                            Interval::point(l.min ^ r.min)
                        } else if l.min >= 0
                            && r.min >= 0
                            && l.max < UNKNOWN_BOUND
                            && r.max < UNKNOWN_BOUND
                        {
                            let hi = next_pow2_minus_1((l.max as u64) | (r.max as u64));
                            Interval::new(0, hi)
                        } else {
                            Interval::unknown()
                        }
                    }
                    CppBinaryOp::Shl => {
                        if l.is_constant() && r.is_constant() && (0..62).contains(&r.min) {
                            Interval::point(l.min.wrapping_shl(r.min as u32))
                        } else if l.min >= 0
                            && l.max < (UNKNOWN_BOUND >> 16)
                            && r.min >= 0
                            && r.max <= 16
                        {
                            Interval::new(l.min << r.min, l.max << r.max)
                        } else {
                            Interval::unknown()
                        }
                    }
                    CppBinaryOp::Shr => {
                        if l.is_constant() && r.is_constant() && (0..62).contains(&r.min) {
                            Interval::point(l.min >> r.min)
                        } else if l.min >= 0
                            && l.max < UNKNOWN_BOUND
                            && r.min >= 0
                            && r.max < 62
                        {
                            Interval::new(l.min >> r.max, l.max >> r.min)
                        } else {
                            Interval::unknown()
                        }
                    }
                    CppBinaryOp::Eq
                    | CppBinaryOp::Ne
                    | CppBinaryOp::Lt
                    | CppBinaryOp::Le
                    | CppBinaryOp::Gt
                    | CppBinaryOp::Ge
                    | CppBinaryOp::And
                    | CppBinaryOp::Or => Interval::new(0, 1),
                }
            }
        }
    }

    fn is_expr_nonzero(
        &self,
        expr: &CppExpr,
        container_sizes: &HashMap<String, usize>,
        summaries: &ProgramSummaries,
        current_class: Option<&str>,
    ) -> bool {
        let iv = self.eval_interval_with_summaries(expr, container_sizes, summaries, current_class);
        if iv.is_strictly_positive() || iv.is_strictly_negative() {
            return true;
        }
        match expr {
            CppExpr::Var(name) => self.is_non_zero(name),
            CppExpr::Member { .. } => cpp_expr_canonical_name(expr)
                .map(|p| self.is_non_zero(&p))
                .unwrap_or(false),
            CppExpr::Call { callee, .. } => Self::lookup_summary(summaries, callee, current_class)
                .map(|s| s.non_zero_return)
                .unwrap_or(false),
            CppExpr::MethodCall { method, .. } => {
                Self::lookup_summary(summaries, method, current_class)
                    .map(|s| s.non_zero_return)
                    .unwrap_or(false)
            }
            CppExpr::Binary(CppBinaryOp::BitOr, lhs, rhs) => {
                self.is_expr_nonzero(lhs, container_sizes, summaries, current_class)
                    || self.is_expr_nonzero(rhs, container_sizes, summaries, current_class)
            }
            _ => false,
        }
    }

    fn join(&self, other: &Self, pre_env: &Self) -> Self {
        let mut vars = HashMap::new();
        for k in self.vars.keys().chain(other.vars.keys()) {
            if vars.contains_key(k) {
                continue;
            }
            let iv1 = self.get_interval(k);
            let iv2 = other.get_interval(k);
            let merged = iv1.union(&iv2);
            if merged != Interval::unknown() {
                vars.insert(k.clone(), merged);
            }
        }
        let mut field_intervals = HashMap::new();
        for k in self
            .field_intervals
            .keys()
            .chain(other.field_intervals.keys())
        {
            if field_intervals.contains_key(k) {
                continue;
            }
            let iv1 = self.get_interval(k);
            let iv2 = other.get_interval(k);
            let merged = iv1.union(&iv2);
            if merged != Interval::unknown() {
                field_intervals.insert(k.clone(), merged);
            }
        }
        let mut non_zero_vars: HashSet<String> = self
            .non_zero_vars
            .intersection(&other.non_zero_vars)
            .cloned()
            .collect();
        for (k, iv) in vars.iter().chain(field_intervals.iter()) {
            if iv.is_strictly_positive() || iv.is_strictly_negative() {
                non_zero_vars.insert(k.clone());
            }
        }
        let mut unsigned_vars = self.unsigned_vars.clone();
        unsigned_vars.extend(other.unsigned_vars.iter().cloned());
        let guarded_indices: HashSet<String> = self
            .guarded_indices
            .intersection(&other.guarded_indices)
            .cloned()
            .collect();
        let guarded_ptrs: HashSet<String> = self
            .guarded_ptrs
            .intersection(&other.guarded_ptrs)
            .cloned()
            .collect();

        let freed_regions: HashSet<usize> = self
            .freed_regions
            .intersection(&other.freed_regions)
            .copied()
            .collect();

        let mut pointers = HashMap::new();
        for k in self.pointers.keys().chain(other.pointers.keys()) {
            if pointers.contains_key(k) {
                continue;
            }
            if let Some(joined_ptr) =
                PtrState::join_opt(self.get_ptr_state(k), other.get_ptr_state(k))
            {
                pointers.insert(k.clone(), joined_ptr);
            }
        }

        let mut field_pointers = HashMap::new();
        for k in self
            .field_pointers
            .keys()
            .chain(other.field_pointers.keys())
        {
            if field_pointers.contains_key(k) {
                continue;
            }
            if let Some(joined_ptr) =
                PtrState::join_opt(self.get_ptr_state(k), other.get_ptr_state(k))
            {
                field_pointers.insert(k.clone(), joined_ptr);
            }
        }

        let path_assumptions: Vec<(HashSet<String>, VirExpr)> = pre_env
            .path_assumptions
            .iter()
            .filter(|(deps, _)| {
                deps.iter().all(|d| {
                    self.get_interval(d) == pre_env.get_interval(d)
                        && other.get_interval(d) == pre_env.get_interval(d)
                })
            })
            .cloned()
            .collect();
        let mut local_vars = self.local_vars.clone();
        local_vars.extend(other.local_vars.iter().cloned());
        let mut class_typed = self.class_typed.clone();
        class_typed.extend(other.class_typed.iter().cloned());

        Self {
            vars,
            field_intervals,
            non_zero_vars,
            unsigned_vars,
            guarded_indices,
            guarded_ptrs,
            pointers,
            field_pointers,
            freed_regions,
            next_region_id: self.next_region_id.max(other.next_region_id),
            class_members: self.class_members.clone(),
            local_vars,
            class_typed,
            path_assumptions,
        }
    }
}

#[derive(Debug, Clone)]
enum PendingCf {
    If {
        cond_expr: Option<CppExpr>,
    },
    ElseIf {
        cond_expr: Option<CppExpr>,
        closed_if: ClosedIfState,
    },
    Else {
        closed_if: ClosedIfState,
    },
    For {
        header: String,
    },
    While {
        cond_expr: Option<CppExpr>,
    },
    Do,
}

#[derive(Debug, Clone)]
struct ClosedIfState {
    accumulated_then: Option<Env>,
    else_snapshot: Env,
    pre_if_env: Env,
}

#[derive(Debug, Clone)]
enum ScopeKind {
    If {
        else_snapshot: Env,
        pre_if_env: Env,
        accumulated_then: Option<Env>,
        exited_early: bool,
    },
    Else {
        accumulated_then: Option<Env>,
        pre_if_env: Env,
        exited_early: bool,
    },
    Loop {
        post_loop_env: Env,
    },
    Block,
}

#[derive(Debug, Clone)]
struct ScopeFrame {
    kind: ScopeKind,
    target_close_depth: i32,
}

pub fn enrich_cpp_summaries(funcs: &[VirFunction], summaries: &mut ProgramSummaries) {
    for func in funcs {
        if func.blocks.len() == 3 {
            if let VirTerminator::Branch {
                guard,
                then_block,
                else_block,
            } = &func.blocks[0].terminator
            {
                let then_blk = func.blocks.iter().find(|b| b.label == *then_block);
                let else_blk = func.blocks.iter().find(|b| b.label == *else_block);
                if let (Some(tb), Some(eb)) = (then_blk, else_blk) {
                    let is_zero = |e: &Option<VirExpr>| {
                        matches!(
                            e,
                            Some(VirExpr::ConstInt(0, _)) | Some(VirExpr::ConstBool(false))
                        )
                    };
                    let is_one = |e: &Option<VirExpr>| {
                        matches!(
                            e,
                            Some(VirExpr::ConstInt(1, _)) | Some(VirExpr::ConstBool(true))
                        )
                    };
                    if let (VirTerminator::Return(t_ret), VirTerminator::Return(e_ret)) =
                        (&tb.terminator, &eb.terminator)
                    {
                        if is_zero(t_ret) && is_one(e_ret) && tb.statements.is_empty() {
                            let neg_cond =
                                VirExpr::Unary(VirUnaryOp::Not, Box::new(guard.clone()));
                            let mut synth = func.clone();
                            synth.blocks = vec![crate::vir::ast::VirBasicBlock {
                                label: "entry".to_string(),
                                statements: Vec::new(),
                                terminator: VirTerminator::Return(Some(neg_cond)),
                            }];
                            let extra = ProgramSummaries::from_functions(&[synth]);
                            if let Some(ext_sum) = extra.get(&func.name) {
                                if let Some(cur) = summaries.summaries.get_mut(&func.name) {
                                    for gc in &ext_sum.guard_constraints {
                                        if !cur.guard_constraints.contains(gc) {
                                            cur.guard_constraints.push(gc.clone());
                                        }
                                    }
                                }
                            }
                        } else if is_one(t_ret) && is_zero(e_ret) && tb.statements.is_empty() {
                            let mut synth = func.clone();
                            synth.blocks = vec![crate::vir::ast::VirBasicBlock {
                                label: "entry".to_string(),
                                statements: Vec::new(),
                                terminator: VirTerminator::Return(Some(guard.clone())),
                            }];
                            let extra = ProgramSummaries::from_functions(&[synth]);
                            if let Some(ext_sum) = extra.get(&func.name) {
                                if let Some(cur) = summaries.summaries.get_mut(&func.name) {
                                    for gc in &ext_sum.guard_constraints {
                                        if !cur.guard_constraints.contains(gc) {
                                            cur.guard_constraints.push(gc.clone());
                                        }
                                    }
                                }
                            }
                        }
                    }
                }
            }
        }
        // Bitwise return interval enrichment when default interval is None
        if let Some(cur) = summaries.summaries.get_mut(&func.name) {
            if cur.return_interval.is_none() && func.blocks.len() == 1 {
                if let VirTerminator::Return(Some(ret_expr)) = &func.blocks[0].terminator {
                    if let Some(iv) = eval_vir_bitwise_interval(ret_expr) {
                        if iv.min > 0 || iv.max < 0 {
                            cur.non_zero_return = true;
                        }
                        cur.return_interval = Some(iv);
                    }
                }
            }
        }
    }
}

fn eval_vir_bitwise_interval(expr: &VirExpr) -> Option<VirInterval> {
    match expr {
        VirExpr::ConstInt(v, _) => Some(VirInterval::point(*v)),
        VirExpr::Binary(op, l, r) => {
            let li = eval_vir_bitwise_interval(l);
            let ri = eval_vir_bitwise_interval(r);
            match op {
                VirBinaryOp::BitAnd => match (li, ri) {
                    (_, Some(rv)) if rv.min >= 0 && rv.max <= 65536 => Some(VirInterval {
                        min: 0,
                        max: rv.max,
                    }),
                    (Some(lv), _) if lv.min >= 0 && lv.max <= 65536 => Some(VirInterval {
                        min: 0,
                        max: lv.max,
                    }),
                    _ => None,
                },
                VirBinaryOp::BitOr => match (li, ri) {
                    (Some(lv), Some(rv))
                        if lv.min >= 0 && rv.min >= 0 && lv.max <= 65536 && rv.max <= 65536 =>
                    {
                        let hi = next_pow2_minus_1((lv.max as u64) | (rv.max as u64)) as i128;
                        Some(VirInterval {
                            min: lv.min.max(rv.min),
                            max: hi,
                        })
                    }
                    _ => None,
                },
                VirBinaryOp::Shr => match (li, ri) {
                    (Some(lv), Some(rv))
                        if lv.min >= 0 && lv.max <= 65536 && rv.min >= 0 && rv.max < 62 =>
                    {
                        Some(VirInterval {
                            min: lv.min >> rv.max,
                            max: lv.max >> rv.min,
                        })
                    }
                    _ => None,
                },
                VirBinaryOp::Shl => match (li, ri) {
                    (Some(lv), Some(rv))
                        if lv.min >= 0 && lv.max <= 65536 && rv.min >= 0 && rv.max <= 16 =>
                    {
                        Some(VirInterval {
                            min: lv.min << rv.min,
                            max: lv.max << rv.max,
                        })
                    }
                    _ => None,
                },
                VirBinaryOp::Add => {
                    let lv = li?;
                    let rv = ri?;
                    Some(VirInterval {
                        min: lv.min.saturating_add(rv.min),
                        max: lv.max.saturating_add(rv.max),
                    })
                }
                VirBinaryOp::Sub => {
                    let lv = li?;
                    let rv = ri?;
                    Some(VirInterval {
                        min: lv.min.saturating_sub(rv.max),
                        max: lv.max.saturating_sub(rv.min),
                    })
                }
                _ => None,
            }
        }
        _ => None,
    }
}

/// Divisors `d` of the `a / d` and `a % d` sub-expressions of a condition.
fn collect_cond_divisors(expr: &CppExpr, out: &mut Vec<String>) {
    match expr {
        CppExpr::Binary(op, lhs, rhs) => {
            if matches!(op, CppBinaryOp::Div | CppBinaryOp::Rem) {
                if let Some(name) = cpp_expr_canonical_name(rhs) {
                    if !out.contains(&name) {
                        out.push(name);
                    }
                }
            }
            collect_cond_divisors(lhs, out);
            collect_cond_divisors(rhs, out);
        }
        CppExpr::Unary(_, inner) => collect_cond_divisors(inner, out),
        CppExpr::Call { args, .. } | CppExpr::MethodCall { args, .. } => {
            for a in args {
                collect_cond_divisors(a, out);
            }
        }
        CppExpr::Member { base, .. } => collect_cond_divisors(base, out),
        _ => {}
    }
}

/// Integer constants of a translation unit: `#define NAME <int>`, and
/// `const`/`constexpr` scalar declarations with a literal initialiser. Only
/// values that are literally written in the source are collected; anything
/// computed at run time is deliberately left out.
pub fn collect_file_int_constants(source: &str) -> HashMap<String, i64> {
    let mut map = HashMap::new();
    for raw in source.lines() {
        let line = raw.trim();
        if let Some(rest) = line.strip_prefix('#') {
            let rest = rest.trim_start();
            let Some(rest) = rest.strip_prefix("define") else {
                continue;
            };
            let mut parts = rest.split_whitespace();
            let Some(name) = parts.next() else { continue };
            if name.contains('(') {
                continue;
            }
            let value: String = parts.collect::<Vec<_>>().join(" ");
            if let Some(v) = parse_cpp_int_literal(&value) {
                map.insert(name.to_string(), v);
            }
            continue;
        }

        let mut s = line;
        let mut saw_const = false;
        loop {
            let mut advanced = false;
            for kw in ["static", "inline", "constexpr", "const"] {
                if let Some(rest) = s.strip_prefix(kw) {
                    if !rest.starts_with(|c: char| c.is_ascii_alphanumeric() || c == '_') {
                        s = rest.trim_start();
                        saw_const = true;
                        advanced = true;
                        break;
                    }
                }
            }
            if !advanced {
                break;
            }
        }
        if !saw_const || s.contains('(') || s.contains('[') {
            continue;
        }
        let (lhs, rhs) = match s.split_once('=') {
            Some(pair) => pair,
            None => match s.split_once('{') {
                Some(pair) => pair,
                None => continue,
            },
        };
        let lhs = lhs.trim_end();
        let name: String = lhs
            .chars()
            .rev()
            .take_while(|c| c.is_ascii_alphanumeric() || *c == '_')
            .collect::<String>()
            .chars()
            .rev()
            .collect();
        if name.is_empty() || name.starts_with(|c: char| c.is_ascii_digit()) {
            continue;
        }
        let ty = lhs[..lhs.len() - name.len()].trim();
        if ty.is_empty() {
            continue;
        }
        let ty_word = ty.split_whitespace().last().unwrap_or(ty);
        if !is_cpp_scalar_cast_type(ty_word) && ty_word != "auto" {
            continue;
        }
        let value = rhs.split([';', '}']).next().unwrap_or("").trim();
        if let Some(v) = parse_cpp_int_literal(value) {
            map.insert(name, v);
        }
    }
    map
}

/// A single integer token: decimal/hex with optional `u`/`l` suffix and `'`
/// digit separators. Anything else (expressions, doubles) is rejected.
fn parse_cpp_int_literal(raw: &str) -> Option<i64> {
    let s = raw.trim();
    if s.is_empty() {
        return None;
    }
    let digits: String = s
        .chars()
        .take_while(|c| c.is_ascii_alphanumeric() || *c == 'x' || *c == 'X')
        .collect();
    if digits.is_empty() {
        return None;
    }
    let mut core = digits.as_str();
    while let Some(stripped) = core.strip_suffix(['u', 'U', 'l', 'L']) {
        core = stripped;
    }
    if core.is_empty() {
        return None;
    }
    let clean: String = core.chars().filter(|c| *c != '\'').collect();
    if let Some(hex) = clean.strip_prefix("0x").or_else(|| clean.strip_prefix("0X")) {
        i64::from_str_radix(hex, 16).ok()
    } else if clean.chars().all(|c| c.is_ascii_digit()) {
        clean.parse::<i64>().ok()
    } else {
        None
    }
}

pub struct Analyzer {
    pub file_path: String,
    pub obligations_total: usize,
    pub obligations_proved_safe: usize,
    pub findings: Vec<Finding>,
    pub summaries: ProgramSummaries,
    current_class: Option<String>,
    /// File-wide integer constants (`const int N = 5;`, `#define MOD 1000000007`).
    /// They are immutable, so a non-zero value proves the divisor non-zero.
    file_consts: HashMap<String, i64>,
}

impl Analyzer {
    pub fn new(file_path: &str) -> Self {
        Self::with_summaries(file_path, ProgramSummaries::default())
    }

    pub fn with_summaries(file_path: &str, summaries: ProgramSummaries) -> Self {
        Self {
            file_path: file_path.to_string(),
            obligations_total: 0,
            obligations_proved_safe: 0,
            findings: Vec::new(),
            summaries,
            current_class: None,
            file_consts: HashMap::new(),
        }
    }

    /// Record the file-wide integer constants collected from the source text.
    pub fn set_file_constants(&mut self, consts: HashMap<String, i64>) {
        self.file_consts = consts;
    }

    pub fn analyze_tu(&mut self, tu: &TranslationUnit) {
        // Collect class pure virtual method maps: class_name -> set of pure virtual method names
        let mut class_pure_virtuals: HashMap<String, HashSet<String>> = HashMap::new();
        let mut class_member_map: HashMap<String, HashSet<String>> = HashMap::new();
        for class in &tu.classes {
            let pvs: HashSet<String> = class
                .pure_virtual_methods()
                .iter()
                .map(|m| m.name.clone())
                .collect();
            class_pure_virtuals.insert(class.name.clone(), pvs);
            let members: HashSet<String> = class.members.iter().map(|m| m.name.clone()).collect();
            class_member_map.insert(class.name.clone(), members);
        }

        // Propagate base class pure virtuals and members
        for class in &tu.classes {
            for base in &class.base_classes {
                if let Some(base_pvs) = class_pure_virtuals.get(base).cloned() {
                    let cur_methods: HashSet<String> =
                        class.methods.iter().map(|m| m.name.clone()).collect();
                    let cur_pvs = class_pure_virtuals.entry(class.name.clone()).or_default();
                    for bpv in base_pvs {
                        if !cur_methods.contains(&bpv) {
                            cur_pvs.insert(bpv);
                        }
                    }
                }
                if let Some(base_mems) = class_member_map.get(base).cloned() {
                    class_member_map
                        .entry(class.name.clone())
                        .or_default()
                        .extend(base_mems);
                }
            }
        }

        // Collect container initial sizes from TU
        let mut container_sizes: HashMap<String, usize> = HashMap::new();
        for c in &tu.containers {
            if let Some(sz) = c.initial_size {
                container_sizes.insert(c.var_name.clone(), sz);
            }
        }

        if self.summaries.summaries.is_empty() {
            let mut vir_funcs = Vec::new();
            for func in &tu.functions {
                vir_funcs.push(lower_function_to_vir(func, &container_sizes));
            }
            self.summaries = ProgramSummaries::from_functions(&vir_funcs);
            enrich_cpp_summaries(&vir_funcs, &mut self.summaries);
        }

        // Analyze each function
        for func in &tu.functions {
            let class_members = func
                .class_name
                .as_ref()
                .and_then(|c| class_member_map.get(c))
                .cloned()
                .unwrap_or_default();
            self.analyze_function(func, &class_pure_virtuals, &container_sizes, class_members);
        }

        // Analyze class methods declared inside class bodies that were not in functions
        for class in &tu.classes {
            let pvs = class_pure_virtuals.get(&class.name).cloned().unwrap_or_default();
            let class_members = class_member_map
                .get(&class.name)
                .cloned()
                .unwrap_or_default();
            for method in &class.methods {
                if !method.body_lines.is_empty() {
                    let is_ctor = method.name == class.name;
                    let is_dtor = method.name == format!("~{}", class.name);
                    let f = FunctionDecl {
                        name: format!("{}::{}", class.name, method.name),
                        class_name: Some(class.name.clone()),
                        return_type: method.return_type.clone(),
                        params: Vec::new(),
                        line: method.line,
                        body_lines: method.body_lines.clone(),
                        is_constructor: is_ctor,
                        is_destructor: is_dtor,
                    };
                    self.analyze_function(
                        &f,
                        &class_pure_virtuals,
                        &container_sizes,
                        class_members.clone(),
                    );
                }
            }

            // Check if class itself has pure virtual call sites
            for call in &tu.virtual_calls {
                if call.receiver_is_abstract && pvs.contains(&call.method_name) {
                    self.obligations_total += 1;
                    self.findings.push(Finding {
                        file: self.file_path.clone(),
                        line: call.line,
                        class: "cpp-pure-virtual-call".into(),
                        verdict: "possible-defect".into(),
                        message: format!(
                            "Virtual call to pure virtual method '{}' through potentially abstract receiver '{}'",
                            call.method_name, call.receiver
                        ),
                    });
                }
            }
        }
    }

    fn analyze_function(
        &mut self,
        func: &FunctionDecl,
        class_pure_virtuals: &HashMap<String, HashSet<String>>,
        global_container_sizes: &HashMap<String, usize>,
        class_members: HashSet<String>,
    ) {
        self.current_class = func.class_name.clone().or_else(|| {
            func.name
                .split_once("::")
                .map(|(cls, _)| cls.to_string())
        });
        let mut active_iterators: HashMap<String, (String, usize, bool)> = HashMap::new();
        let mut container_sizes: HashMap<String, usize> = global_container_sizes.clone();
        let mut env = Env::from_func(func, class_members);

        // Locals declared with a user-defined class type, e.g. `uint128_t a("122");`.
        // Their arithmetic goes through the class's operators, not the builtin rules.
        for (_, line) in &func.body_lines {
            let t = line.trim();
            if !t.ends_with(';') || t.contains('=') {
                continue;
            }
            let Some((ty, rest)) = t.split_once(|c: char| c.is_whitespace()) else {
                continue;
            };
            if is_builtin_cpp_type(ty) || ty.contains('*') {
                continue;
            }
            let looks_like_type = ty.chars().next().is_some_and(|c| c.is_ascii_uppercase())
                || ty.contains("::")
                || ty.ends_with("_t");
            if !looks_like_type {
                continue;
            }
            let name: String = rest
                .trim()
                .chars()
                .take_while(|c| c.is_ascii_alphanumeric() || *c == '_')
                .collect();
            if !name.is_empty() {
                env.class_typed.insert(name);
            }
        }

        // 1. Pure virtual call in constructor/destructor check
        if func.is_constructor || func.is_destructor {
            if let Some(cname) = &func.class_name {
                if let Some(pvs) = class_pure_virtuals.get(cname) {
                    for (line_num, line) in &func.body_lines {
                        let trimmed = line.trim();
                        for pv in pvs {
                            if pv.is_empty() {
                                continue;
                            }
                            // Check for call: pv(), this->pv(), Cname::pv()
                            let call1 = format!("{}(", pv);
                            let call2 = format!("->{}(", pv);
                            let call3 = format!(".{}(", pv);
                            let call4 = format!("::{}(", pv);
                            if (trimmed.contains(&call1)
                                || trimmed.contains(&call2)
                                || trimmed.contains(&call3)
                                || trimmed.contains(&call4))
                                && !trimmed.starts_with("virtual")
                            {
                                self.obligations_total += 1;
                                self.findings.push(Finding {
                                    file: self.file_path.clone(),
                                    line: *line_num,
                                    class: "cpp-pure-virtual-call".into(),
                                    verdict: "proved-defect".into(),
                                    message: format!(
                                        "Pure virtual method '{}' called from {} of class '{}'",
                                        pv,
                                        if func.is_constructor {
                                            "constructor"
                                        } else {
                                            "destructor"
                                        },
                                        cname
                                    ),
                                });
                            }
                        }
                    }
                }
            }
        }

        // 2. Scan loop constructs for iterator invalidation and loop bounds
        self.check_loop_invariants(&func.body_lines);

        // 3. Path-sensitive line-by-line sequential analysis with brace scoping & Z3 SMT
        let mut brace_depth: i32 = 0;
        let mut scope_stack: Vec<ScopeFrame> = Vec::new();
        let mut pending_cf: Option<PendingCf> = None;
        let mut just_closed_if: Option<ClosedIfState> = None;

        for (line_num, line) in &func.body_lines {
            let trimmed = line.trim();
            if trimmed.is_empty() || trimmed.starts_with("//") {
                continue;
            }

            // If previous line closed an `if` block and this line is NOT `else`, finalize that `if`.
            if !Self::starts_with_keyword(trimmed, "else") {
                if let Some(closed) = just_closed_if.take() {
                    env = Self::finalize_closed_if(closed);
                }
            }

            // Handle pending unbraced / Allman control-flow from previous line
            if let Some(pcf) = pending_cf.take() {
                if trimmed.starts_with('{') {
                    let (opens, closes) = count_braces(trimmed);
                    let target_close_depth = brace_depth;
                    match pcf {
                        PendingCf::If { cond_expr } => {
                            let pre_if_env = env.clone();
                            let mut else_snapshot = env.clone();
                            if let Some(ref ce) = cond_expr {
                                self.refine_cond(&mut env, ce, true, &container_sizes);
                                self.refine_cond(&mut else_snapshot, ce, false, &container_sizes);
                            }
                            scope_stack.push(ScopeFrame {
                                kind: ScopeKind::If {
                                    else_snapshot,
                                    pre_if_env,
                                    accumulated_then: None,
                                    exited_early: false,
                                },
                                target_close_depth,
                            });
                        }
                        PendingCf::ElseIf { cond_expr, closed_if } => {
                            let mut else_snapshot = closed_if.else_snapshot.clone();
                            let mut then_start = closed_if.else_snapshot.clone();
                            if let Some(ref ce) = cond_expr {
                                self.refine_cond(&mut then_start, ce, true, &container_sizes);
                                self.refine_cond(&mut else_snapshot, ce, false, &container_sizes);
                            }
                            env = then_start;
                            scope_stack.push(ScopeFrame {
                                kind: ScopeKind::If {
                                    else_snapshot,
                                    pre_if_env: closed_if.pre_if_env,
                                    accumulated_then: closed_if.accumulated_then,
                                    exited_early: false,
                                },
                                target_close_depth,
                            });
                        }
                        PendingCf::Else { closed_if } => {
                            env = closed_if.else_snapshot;
                            scope_stack.push(ScopeFrame {
                                kind: ScopeKind::Else {
                                    accumulated_then: closed_if.accumulated_then,
                                    pre_if_env: closed_if.pre_if_env,
                                    exited_early: false,
                                },
                                target_close_depth,
                            });
                        }
                        PendingCf::For { header } => {
                            let post_loop_env = env.clone();
                            self.apply_for_header(&header, &mut env, &container_sizes);
                            scope_stack.push(ScopeFrame {
                                kind: ScopeKind::Loop { post_loop_env },
                                target_close_depth,
                            });
                        }
                        PendingCf::While { cond_expr } => {
                            let post_loop_env = env.clone();
                            if let Some(ref ce) = cond_expr {
                                self.refine_cond(&mut env, ce, true, &container_sizes);
                            }
                            scope_stack.push(ScopeFrame {
                                kind: ScopeKind::Loop { post_loop_env },
                                target_close_depth,
                            });
                        }
                        PendingCf::Do => {
                            let post_loop_env = env.clone();
                            scope_stack.push(ScopeFrame {
                                kind: ScopeKind::Loop { post_loop_env },
                                target_close_depth,
                            });
                        }
                    }

                    brace_depth += opens;
                    if closes > 0 {
                        brace_depth -= closes;
                        let after_open = trimmed.trim_start_matches('{').trim();
                        let inner_stmt = after_open.trim_end_matches('}').trim();
                        if !inner_stmt.is_empty() {
                            if Self::is_early_exit(inner_stmt) {
                                if let Some(top) = scope_stack.last_mut() {
                                    match &mut top.kind {
                                        ScopeKind::If { exited_early, .. }
                                        | ScopeKind::Else { exited_early, .. } => {
                                            *exited_early = true;
                                        }
                                        _ => {}
                                    }
                                }
                            }
                            self.process_statement(
                                inner_stmt,
                                *line_num,
                                &mut env,
                                &mut active_iterators,
                                &mut container_sizes,
                            );
                        }
                        while let Some(top) = scope_stack.last() {
                            if top.target_close_depth >= brace_depth {
                                let popped = scope_stack.pop().unwrap();
                                match popped.kind {
                                    ScopeKind::If {
                                        else_snapshot,
                                        pre_if_env,
                                        accumulated_then,
                                        exited_early,
                                    } => {
                                        let acc = Self::merge_opt_branch(
                                            accumulated_then,
                                            if exited_early { None } else { Some(env.clone()) },
                                            &pre_if_env,
                                        );
                                        just_closed_if = Some(ClosedIfState {
                                            accumulated_then: acc,
                                            else_snapshot,
                                            pre_if_env,
                                        });
                                    }
                                    ScopeKind::Else {
                                        accumulated_then,
                                        pre_if_env,
                                        exited_early,
                                    } => {
                                        let acc = Self::merge_opt_branch(
                                            accumulated_then,
                                            if exited_early { None } else { Some(env.clone()) },
                                            &pre_if_env,
                                        );
                                        env = acc.unwrap_or(pre_if_env);
                                    }
                                    ScopeKind::Loop { post_loop_env } => {
                                        env = post_loop_env;
                                    }
                                    ScopeKind::Block => {}
                                }
                            } else {
                                break;
                            }
                        }
                    } else {
                        let after_open = trimmed.trim_start_matches('{').trim();
                        if !after_open.is_empty() {
                            if Self::is_early_exit(after_open) {
                                if let Some(top) = scope_stack.last_mut() {
                                    match &mut top.kind {
                                        ScopeKind::If { exited_early, .. }
                                        | ScopeKind::Else { exited_early, .. } => {
                                            *exited_early = true;
                                        }
                                        _ => {}
                                    }
                                }
                            }
                            self.process_statement(
                                after_open,
                                *line_num,
                                &mut env,
                                &mut active_iterators,
                                &mut container_sizes,
                            );
                        }
                    }
                    continue;
                } else {
                    // Single unbraced statement on its own line following Allman `if (...)` / `for (...)`
                    match pcf {
                        PendingCf::If { cond_expr } => {
                            let pre_if_env = env.clone();
                            let mut else_snapshot = env.clone();
                            if let Some(ref ce) = cond_expr {
                                self.refine_cond(&mut env, ce, true, &container_sizes);
                                self.refine_cond(&mut else_snapshot, ce, false, &container_sizes);
                            }
                            let exited = Self::is_early_exit(trimmed);
                            self.process_statement(
                                trimmed,
                                *line_num,
                                &mut env,
                                &mut active_iterators,
                                &mut container_sizes,
                            );
                            just_closed_if = Some(ClosedIfState {
                                accumulated_then: if exited { None } else { Some(env.clone()) },
                                else_snapshot,
                                pre_if_env,
                            });
                            env = just_closed_if.as_ref().unwrap().pre_if_env.clone();
                        }
                        PendingCf::ElseIf { cond_expr, closed_if } => {
                            let mut else_snapshot = closed_if.else_snapshot.clone();
                            let mut then_start = closed_if.else_snapshot.clone();
                            if let Some(ref ce) = cond_expr {
                                self.refine_cond(&mut then_start, ce, true, &container_sizes);
                                self.refine_cond(&mut else_snapshot, ce, false, &container_sizes);
                            }
                            env = then_start;
                            let exited = Self::is_early_exit(trimmed);
                            self.process_statement(
                                trimmed,
                                *line_num,
                                &mut env,
                                &mut active_iterators,
                                &mut container_sizes,
                            );
                            let acc = Self::merge_opt_branch(
                                closed_if.accumulated_then,
                                if exited { None } else { Some(env.clone()) },
                                &closed_if.pre_if_env,
                            );
                            just_closed_if = Some(ClosedIfState {
                                accumulated_then: acc,
                                else_snapshot,
                                pre_if_env: closed_if.pre_if_env,
                            });
                        }
                        PendingCf::Else { closed_if } => {
                            env = closed_if.else_snapshot;
                            let exited = Self::is_early_exit(trimmed);
                            self.process_statement(
                                trimmed,
                                *line_num,
                                &mut env,
                                &mut active_iterators,
                                &mut container_sizes,
                            );
                            let acc = Self::merge_opt_branch(
                                closed_if.accumulated_then,
                                if exited { None } else { Some(env.clone()) },
                                &closed_if.pre_if_env,
                            );
                            env = acc.unwrap_or(closed_if.pre_if_env);
                        }
                        PendingCf::For { header } => {
                            let post_loop_env = env.clone();
                            self.apply_for_header(&header, &mut env, &container_sizes);
                            self.process_statement(
                                trimmed,
                                *line_num,
                                &mut env,
                                &mut active_iterators,
                                &mut container_sizes,
                            );
                            env = post_loop_env;
                        }
                        PendingCf::While { cond_expr } => {
                            let post_loop_env = env.clone();
                            if let Some(ref ce) = cond_expr {
                                self.refine_cond(&mut env, ce, true, &container_sizes);
                            }
                            self.process_statement(
                                trimmed,
                                *line_num,
                                &mut env,
                                &mut active_iterators,
                                &mut container_sizes,
                            );
                            env = post_loop_env;
                        }
                        PendingCf::Do => {
                            self.process_statement(
                                trimmed,
                                *line_num,
                                &mut env,
                                &mut active_iterators,
                                &mut container_sizes,
                            );
                        }
                    }
                    continue;
                }
            }

            // 3a. Handle leading `}` (closing scopes, possibly followed by `else` / `else if`)
            if trimmed.starts_with('}') {
                let mut rest_after_close = trimmed;
                while rest_after_close.starts_with('}') {
                    brace_depth -= 1;
                    rest_after_close = rest_after_close[1..].trim_start();
                    if let Some(top) = scope_stack.last() {
                        if top.target_close_depth >= brace_depth {
                            let popped = scope_stack.pop().unwrap();
                            match popped.kind {
                                ScopeKind::If {
                                    else_snapshot,
                                    pre_if_env,
                                    accumulated_then,
                                    exited_early,
                                } => {
                                    let acc = Self::merge_opt_branch(
                                        accumulated_then,
                                        if exited_early { None } else { Some(env.clone()) },
                                        &pre_if_env,
                                    );
                                    just_closed_if = Some(ClosedIfState {
                                        accumulated_then: acc,
                                        else_snapshot,
                                        pre_if_env,
                                    });
                                }
                                ScopeKind::Else {
                                    accumulated_then,
                                    pre_if_env,
                                    exited_early,
                                } => {
                                    let acc = Self::merge_opt_branch(
                                        accumulated_then,
                                        if exited_early { None } else { Some(env.clone()) },
                                        &pre_if_env,
                                    );
                                    env = acc.unwrap_or(pre_if_env);
                                }
                                ScopeKind::Loop { post_loop_env } => {
                                    env = post_loop_env;
                                }
                                ScopeKind::Block => {}
                            }
                        }
                    }
                }

                if rest_after_close.is_empty() {
                    continue;
                }
                if Self::starts_with_keyword(rest_after_close, "while") {
                    // `} while (cond);` (do-while footer)
                    continue;
                }
                if !Self::starts_with_keyword(rest_after_close, "else") {
                    if let Some(closed) = just_closed_if.take() {
                        env = Self::finalize_closed_if(closed);
                    }
                }
                self.handle_line_after_close(
                    rest_after_close,
                    *line_num,
                    &mut brace_depth,
                    &mut scope_stack,
                    &mut pending_cf,
                    &mut just_closed_if,
                    &mut env,
                    &mut active_iterators,
                    &mut container_sizes,
                );
                continue;
            }

            // Normal line (does not start with `}`)
            self.handle_line_after_close(
                trimmed,
                *line_num,
                &mut brace_depth,
                &mut scope_stack,
                &mut pending_cf,
                &mut just_closed_if,
                &mut env,
                &mut active_iterators,
                &mut container_sizes,
            );
        }

        if let Some(closed) = just_closed_if.take() {
            let _ = Self::finalize_closed_if(closed);
        }
    }

    /// Check loop-specific invariants: range-for mutations, iterator-for mutations, off-by-one loops.
    fn check_loop_invariants(&mut self, body_lines: &[(usize, String)]) {
        let mut i = 0;
        while i < body_lines.len() {
            let (_line_num, line) = &body_lines[i];
            let trimmed = line.trim();

            // Range-based for loop: for (auto &x : vec_name)
            if trimmed.starts_with("for ") && trimmed.contains(':') && trimmed.contains('(') {
                if let Some(colon_pos) = trimmed.find(':') {
                    if let Some(close_paren) = trimmed[colon_pos..].find(')') {
                        let vec_part = trimmed[colon_pos + 1..colon_pos + close_paren].trim();
                        let vec_name: String = vec_part
                            .chars()
                            .take_while(|c| c.is_ascii_alphanumeric() || *c == '_')
                            .collect();

                        if !vec_name.is_empty() {
                            // Collect loop body
                            let (loop_body, consumed) = self.collect_loop_body(body_lines, i);
                            self.obligations_total += 1;
                            let mut mutated = false;
                            for (b_line, b_str) in &loop_body {
                                if self.is_container_mutating_call(b_str, &vec_name) {
                                    mutated = true;
                                    self.findings.push(Finding {
                                        file: self.file_path.clone(),
                                        line: *b_line,
                                        class: "cpp-iterator-invalidation".into(),
                                        verdict: "proved-defect".into(),
                                        message: format!(
                                            "Iterator invalidation: modifying container '{}' during range-based for loop",
                                            vec_name
                                        ),
                                    });
                                    break;
                                }
                            }
                            if !mutated {
                                self.obligations_proved_safe += 1;
                            }
                            i += consumed.max(1);
                            continue;
                        }
                    }
                }
            }

            // Iterator-based for loop: for (auto it = v.begin(); it != v.end(); ++it)
            if trimmed.starts_with("for ") && trimmed.contains(".begin()") && trimmed.contains(';') {
                if let Some(it_name) = self.extract_iterator_var_from_for(trimmed) {
                    if let Some(v_name) = self.extract_container_from_begin(trimmed) {
                        let (loop_body, consumed) = self.collect_loop_body(body_lines, i);
                        self.obligations_total += 1;
                        let mut mutated = false;
                        for (b_line, b_str) in &loop_body {
                            if self.is_container_mutating_call(b_str, &v_name) {
                                // Safe if iterator is reassigned: it = v.erase(it)
                                let reassign = format!("{} = ", it_name);
                                if !b_str.contains(&reassign) {
                                    mutated = true;
                                    self.findings.push(Finding {
                                        file: self.file_path.clone(),
                                        line: *b_line,
                                        class: "cpp-iterator-invalidation".into(),
                                        verdict: "proved-defect".into(),
                                        message: format!(
                                            "Iterator invalidation: mutating container '{}' during iterator loop on '{}'",
                                            v_name, it_name
                                        ),
                                    });
                                    break;
                                }
                            }
                        }
                        if !mutated {
                            self.obligations_proved_safe += 1;
                        }
                        i += consumed.max(1);
                        continue;
                    }
                }
            }

            // Loop off-by-one check: for (size_t i = 0; i <= v.size(); i++)
            if trimmed.starts_with("for ") && trimmed.contains(".size()") && trimmed.contains("<=") {
                let idx_var = self.extract_loop_index_var(trimmed);
                let vec_name = self.extract_container_from_size(trimmed);
                if let (Some(iv), Some(vn)) = (idx_var, vec_name) {
                    let (loop_body, consumed) = self.collect_loop_body(body_lines, i);
                    for (b_line, b_str) in &loop_body {
                        let index_pat = format!("{}[{}]", vn, iv);
                        if b_str.contains(&index_pat) {
                            self.obligations_total += 1;
                            self.findings.push(Finding {
                                file: self.file_path.clone(),
                                line: *b_line,
                                class: "cpp-vector-oob".into(),
                                verdict: "proved-defect".into(),
                                message: format!(
                                    "Vector out of bounds: loop condition '<=' causes index '{}' to reach size of '{}'",
                                    iv, vn
                                ),
                            });
                        }
                    }
                    i += consumed.max(1);
                    continue;
                }
            }

            i += 1;
        }
    }

    fn collect_loop_body(
        &self,
        body_lines: &[(usize, String)],
        start_idx: usize,
    ) -> (Vec<(usize, String)>, usize) {
        let mut loop_lines = Vec::new();
        let mut depth = 0;
        let mut found_open = false;
        let mut idx = start_idx;

        while idx < body_lines.len() {
            let line = &body_lines[idx].1;
            for ch in line.chars() {
                if ch == '{' {
                    depth += 1;
                    found_open = true;
                } else if ch == '}' {
                    depth -= 1;
                }
            }
            if idx > start_idx {
                loop_lines.push(body_lines[idx].clone());
            }
            if found_open && depth == 0 {
                break;
            }
            idx += 1;
        }

        let consumed = idx - start_idx;
        (loop_lines, consumed)
    }

    fn is_container_mutating_call(&self, line: &str, container: &str) -> bool {
        let mut_methods = [
            "push_back",
            "pop_back",
            "insert",
            "erase",
            "resize",
            "clear",
            "emplace_back",
            "assign",
        ];
        for m in &mut_methods {
            let pat1 = format!("{}.{}(", container, m);
            let pat2 = format!("{}->{}(", container, m);
            if line.contains(&pat1) || line.contains(&pat2) {
                return true;
            }
        }
        false
    }

    fn extract_iterator_var_from_for(&self, line: &str) -> Option<String> {
        // for (auto it = ...
        if let Some(eq) = line.find('=') {
            let before = line[..eq].trim();
            let var = before.split_whitespace().next_back()?.trim();
            Some(var.to_string())
        } else {
            None
        }
    }

    fn extract_container_from_begin(&self, line: &str) -> Option<String> {
        // v.begin()
        if let Some(pos) = line.find(".begin()") {
            let before = &line[..pos];
            let v = before
                .split(|c: char| !c.is_ascii_alphanumeric() && c != '_')
                .filter(|s| !s.is_empty())
                .next_back()?;
            Some(v.to_string())
        } else {
            None
        }
    }

    fn extract_loop_index_var(&self, line: &str) -> Option<String> {
        // for (int i = 0; ...
        let start = line.find('(')?;
        let semi1 = line.find(';')?;
        let init_part = &line[start + 1..semi1];
        let eq = init_part.find('=')?;
        let before_eq = init_part[..eq].trim();
        let var = before_eq.split_whitespace().next_back()?;
        Some(var.to_string())
    }

    fn extract_container_from_size(&self, line: &str) -> Option<String> {
        // v.size()
        let pos = line.find(".size()")?;
        let before = &line[..pos];
        let v = before
            .split(|c: char| !c.is_ascii_alphanumeric() && c != '_')
            .filter(|s| !s.is_empty())
            .next_back()?;
        Some(v.to_string())
    }

    fn starts_with_keyword(s: &str, kw: &str) -> bool {
        if let Some(rest) = s.strip_prefix(kw) {
            rest.is_empty()
                || !rest
                    .chars()
                    .next()
                    .is_some_and(|c| c.is_ascii_alphanumeric() || c == '_')
        } else {
            false
        }
    }

    fn is_early_exit(stmt: &str) -> bool {
        let s = stmt.trim();
        Self::starts_with_keyword(s, "return")
            || Self::starts_with_keyword(s, "throw")
            || Self::starts_with_keyword(s, "break")
            || Self::starts_with_keyword(s, "continue")
            || Self::starts_with_keyword(s, "goto")
            || s.starts_with("abort(")
            || s.starts_with("exit(")
            || s.starts_with("_exit(")
            || s.starts_with("std::abort(")
            || s.starts_with("std::exit(")
    }

    fn merge_opt_branch(a: Option<Env>, b: Option<Env>, pre: &Env) -> Option<Env> {
        match (a, b) {
            (Some(x), Some(y)) => Some(x.join(&y, pre)),
            (Some(x), None) => Some(x),
            (None, Some(y)) => Some(y),
            (None, None) => None,
        }
    }

    fn finalize_closed_if(closed: ClosedIfState) -> Env {
        let merged = Self::merge_opt_branch(
            closed.accumulated_then,
            Some(closed.else_snapshot),
            &closed.pre_if_env,
        );
        merged.unwrap_or(closed.pre_if_env)
    }

    fn split_for_clauses(header: &str) -> Option<(&str, &str, &str)> {
        let bytes = header.as_bytes();
        let mut p_depth = 0usize;
        let mut semi = Vec::new();
        for (i, &b) in bytes.iter().enumerate() {
            match b {
                b'(' => p_depth += 1,
                b')' if p_depth > 0 => p_depth -= 1,
                b';' if p_depth == 0 => semi.push(i),
                _ => {}
            }
        }
        if semi.len() == 2 {
            let init = header[..semi[0]].trim();
            let cond = header[semi[0] + 1..semi[1]].trim();
            let step = header[semi[1] + 1..].trim();
            Some((init, cond, step))
        } else {
            None
        }
    }

    fn apply_for_header(
        &self,
        header: &str,
        env: &mut Env,
        container_sizes: &HashMap<String, usize>,
    ) {
        let Some((init, cond, step)) = Self::split_for_clauses(header) else {
            return;
        };
        let mut loop_var: Option<String> = None;
        if let Some((lhs, rhs)) = init.split_once('=') {
            let lhs_t = lhs.trim();
            let rhs_t = rhs.trim();
            if lhs_t.contains("unsigned") || lhs_t.contains("size_t") || lhs_t.contains("uint") {
                if let Some(v) = lhs_t.split_whitespace().next_back() {
                    if v.chars().all(|c| c.is_ascii_alphanumeric() || c == '_') {
                        env.unsigned_vars.insert(v.to_string());
                    }
                }
            }
            if let Some(v) = lhs_t.split_whitespace().next_back() {
                if v.chars().all(|c| c.is_ascii_alphanumeric() || c == '_') {
                    env.local_vars.insert(v.to_string());
                    let init_iv = parse_cpp_expr(rhs_t)
                        .map(|e| {
                            env.eval_interval_with_summaries(
                                &e,
                                container_sizes,
                                &self.summaries,
                                self.current_class.as_deref(),
                            )
                        })
                        .unwrap_or_else(Interval::unknown);
                    let widens_up = step.contains("++")
                        || step.contains("+=")
                        || step.contains("+ 1")
                        || step.contains("+1");
                    let widens_down = step.contains("--")
                        || step.contains("-=")
                        || step.contains("- 1")
                        || step.contains("-1");
                    if widens_up && init_iv.has_lower() {
                        env.set_var_interval(v, Interval::new(init_iv.min, UNKNOWN_BOUND));
                    } else if widens_down && init_iv.has_upper() {
                        env.set_var_interval(v, Interval::new(-UNKNOWN_BOUND, init_iv.max));
                    } else {
                        env.set_var_interval(v, Interval::unknown());
                    }
                    loop_var = Some(v.to_string());
                }
            }
        }
        if !cond.is_empty() {
            if let Some(ce) = parse_cpp_expr(cond) {
                self.refine_cond(env, &ce, true, container_sizes);
            } else if let Some(v) = loop_var {
                if cond.contains('<') && !cond.contains("<=") && cond.contains(".size()") {
                    env.guarded_indices.insert(v);
                }
            }
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn handle_line_after_close(
        &mut self,
        trimmed: &str,
        line_num: usize,
        brace_depth: &mut i32,
        scope_stack: &mut Vec<ScopeFrame>,
        pending_cf: &mut Option<PendingCf>,
        just_closed_if: &mut Option<ClosedIfState>,
        env: &mut Env,
        active_iterators: &mut HashMap<String, (String, usize, bool)>,
        container_sizes: &mut HashMap<String, usize>,
    ) {
        // Check `else if (...)` or `else`
        if Self::starts_with_keyword(trimmed, "else") {
            let after_else = trimmed["else".len()..].trim_start();
            let closed = just_closed_if.take().unwrap_or_else(|| ClosedIfState {
                accumulated_then: None,
                else_snapshot: env.clone(),
                pre_if_env: env.clone(),
            });

            if Self::starts_with_keyword(after_else, "if") {
                if let Some((cond_str, after_paren)) = extract_paren_expr(after_else) {
                    let cond_expr = parse_cpp_expr(cond_str);
                    let rest = after_paren.trim();
                    let mut else_snapshot = closed.else_snapshot.clone();
                    let mut then_start = closed.else_snapshot.clone();
                    if let Some(ref ce) = cond_expr {
                        self.refine_cond(&mut then_start, ce, true, container_sizes);
                        self.refine_cond(&mut else_snapshot, ce, false, container_sizes);
                    }
                    let (opens, closes) = count_braces(rest);
                    if rest.is_empty() {
                        *pending_cf = Some(PendingCf::ElseIf {
                            cond_expr,
                            closed_if: closed,
                        });
                    } else if rest.starts_with('{') && opens > closes {
                        let target_close_depth = *brace_depth;
                        *brace_depth += opens - closes;
                        *env = then_start;
                        scope_stack.push(ScopeFrame {
                            kind: ScopeKind::If {
                                else_snapshot,
                                pre_if_env: closed.pre_if_env,
                                accumulated_then: closed.accumulated_then,
                                exited_early: false,
                            },
                            target_close_depth,
                        });
                        let inline = rest.trim_start_matches('{').trim();
                        if !inline.is_empty() {
                            self.exec_inline_stmt(
                                inline,
                                line_num,
                                env,
                                scope_stack,
                                active_iterators,
                                container_sizes,
                            );
                        }
                    } else if rest.starts_with('{') && opens == closes {
                        // Single-line `} else if (cond) { body }`
                        let inner = Self::extract_braced_inner(rest);
                        *env = then_start;
                        let mut exited = false;
                        for st in Self::split_inline_stmts(inner) {
                            if Self::is_early_exit(st) {
                                exited = true;
                            }
                            self.process_statement(
                                st,
                                line_num,
                                env,
                                active_iterators,
                                container_sizes,
                            );
                        }
                        let acc = Self::merge_opt_branch(
                            closed.accumulated_then,
                            if exited { None } else { Some(env.clone()) },
                            &closed.pre_if_env,
                        );
                        *just_closed_if = Some(ClosedIfState {
                            accumulated_then: acc,
                            else_snapshot,
                            pre_if_env: closed.pre_if_env,
                        });
                    } else if !rest.contains('{') && rest.ends_with(';') {
                        *env = then_start;
                        let exited = Self::is_early_exit(rest);
                        self.process_statement(
                            rest,
                            line_num,
                            env,
                            active_iterators,
                            container_sizes,
                        );
                        let acc = Self::merge_opt_branch(
                            closed.accumulated_then,
                            if exited { None } else { Some(env.clone()) },
                            &closed.pre_if_env,
                        );
                        *just_closed_if = Some(ClosedIfState {
                            accumulated_then: acc,
                            else_snapshot,
                            pre_if_env: closed.pre_if_env,
                        });
                    }
                    return;
                }
            } else {
                // Plain `else`
                let (opens, closes) = count_braces(after_else);
                if after_else.is_empty() {
                    *pending_cf = Some(PendingCf::Else { closed_if: closed });
                } else if after_else.starts_with('{') && opens > closes {
                    let target_close_depth = *brace_depth;
                    *brace_depth += opens - closes;
                    *env = closed.else_snapshot;
                    scope_stack.push(ScopeFrame {
                        kind: ScopeKind::Else {
                            accumulated_then: closed.accumulated_then,
                            pre_if_env: closed.pre_if_env,
                            exited_early: false,
                        },
                        target_close_depth,
                    });
                    let inline = after_else.trim_start_matches('{').trim();
                    if !inline.is_empty() {
                        self.exec_inline_stmt(
                            inline,
                            line_num,
                            env,
                            scope_stack,
                            active_iterators,
                            container_sizes,
                        );
                    }
                } else if after_else.starts_with('{') && opens == closes {
                    let inner = Self::extract_braced_inner(after_else);
                    *env = closed.else_snapshot;
                    let mut exited = false;
                    for st in Self::split_inline_stmts(inner) {
                        if Self::is_early_exit(st) {
                            exited = true;
                        }
                        self.process_statement(
                            st,
                            line_num,
                            env,
                            active_iterators,
                            container_sizes,
                        );
                    }
                    let acc = Self::merge_opt_branch(
                        closed.accumulated_then,
                        if exited { None } else { Some(env.clone()) },
                        &closed.pre_if_env,
                    );
                    *env = acc.unwrap_or(closed.pre_if_env);
                } else if !after_else.contains('{') && after_else.ends_with(';') {
                    *env = closed.else_snapshot;
                    let exited = Self::is_early_exit(after_else);
                    self.process_statement(
                        after_else,
                        line_num,
                        env,
                        active_iterators,
                        container_sizes,
                    );
                    let acc = Self::merge_opt_branch(
                        closed.accumulated_then,
                        if exited { None } else { Some(env.clone()) },
                        &closed.pre_if_env,
                    );
                    *env = acc.unwrap_or(closed.pre_if_env);
                }
                return;
            }
        }

        // Check `if (...)`
        if Self::starts_with_keyword(trimmed, "if") {
            if let Some((cond_str, after_paren)) = extract_paren_expr(trimmed) {
                let cond_expr = parse_cpp_expr(cond_str);
                let rest = after_paren.trim();
                let (opens, closes) = count_braces(rest);
                if rest.is_empty() {
                    *pending_cf = Some(PendingCf::If { cond_expr });
                    return;
                } else if rest.starts_with('{') && opens > closes {
                    let pre_if_env = env.clone();
                    let mut else_snapshot = env.clone();
                    if let Some(ref ce) = cond_expr {
                        self.refine_cond(env, ce, true, container_sizes);
                        self.refine_cond(&mut else_snapshot, ce, false, container_sizes);
                    }
                    let target_close_depth = *brace_depth;
                    *brace_depth += opens - closes;
                    scope_stack.push(ScopeFrame {
                        kind: ScopeKind::If {
                            else_snapshot,
                            pre_if_env,
                            accumulated_then: None,
                            exited_early: false,
                        },
                        target_close_depth,
                    });
                    let inline = rest.trim_start_matches('{').trim();
                    if !inline.is_empty() {
                        self.exec_inline_stmt(
                            inline,
                            line_num,
                            env,
                            scope_stack,
                            active_iterators,
                            container_sizes,
                        );
                    }
                    return;
                } else if rest.starts_with('{') && opens == closes {
                    // Single-line `if (cond) { body; }` (possibly followed by `else ...`)
                    let pre_if_env = env.clone();
                    let mut else_snapshot = env.clone();
                    if let Some(ref ce) = cond_expr {
                        self.refine_cond(env, ce, true, container_sizes);
                        self.refine_cond(&mut else_snapshot, ce, false, container_sizes);
                    }
                    let inner = Self::extract_braced_inner(rest);
                    let mut exited = false;
                    for st in Self::split_inline_stmts(inner) {
                        if Self::is_early_exit(st) {
                            exited = true;
                        }
                        self.process_statement(
                            st,
                            line_num,
                            env,
                            active_iterators,
                            container_sizes,
                        );
                    }
                    let acc = if exited { None } else { Some(env.clone()) };
                    let closed = ClosedIfState {
                        accumulated_then: acc,
                        else_snapshot,
                        pre_if_env,
                    };
                    if let Some(close_pos) = rest.rfind('}') {
                        let tail = rest[close_pos + 1..].trim();
                        if Self::starts_with_keyword(tail, "else") {
                            *just_closed_if = Some(closed);
                            self.handle_line_after_close(
                                tail,
                                line_num,
                                brace_depth,
                                scope_stack,
                                pending_cf,
                                just_closed_if,
                                env,
                                active_iterators,
                                container_sizes,
                            );
                            return;
                        }
                    }
                    *just_closed_if = Some(closed);
                    *env = Self::finalize_closed_if(just_closed_if.take().unwrap());
                    return;
                } else if !rest.contains('{') && rest.ends_with(';') {
                    // Single-line unbraced `if (cond) stmt;`
                    let pre_if_env = env.clone();
                    let mut else_snapshot = env.clone();
                    if let Some(ref ce) = cond_expr {
                        self.refine_cond(env, ce, true, container_sizes);
                        self.refine_cond(&mut else_snapshot, ce, false, container_sizes);
                    }
                    let exited = Self::is_early_exit(rest);
                    self.process_statement(
                        rest,
                        line_num,
                        env,
                        active_iterators,
                        container_sizes,
                    );
                    let closed = ClosedIfState {
                        accumulated_then: if exited { None } else { Some(env.clone()) },
                        else_snapshot,
                        pre_if_env,
                    };
                    *just_closed_if = Some(closed);
                    return;
                }
            }
        }

        // Check `for (...)`
        if Self::starts_with_keyword(trimmed, "for") {
            if let Some((header, after_paren)) = extract_paren_expr(trimmed) {
                let rest = after_paren.trim();
                let (opens, closes) = count_braces(rest);
                if rest.is_empty() {
                    *pending_cf = Some(PendingCf::For {
                        header: header.to_string(),
                    });
                    return;
                } else if rest.starts_with('{') && opens > closes {
                    let post_loop_env = env.clone();
                    self.apply_for_header(header, env, container_sizes);
                    let target_close_depth = *brace_depth;
                    *brace_depth += opens - closes;
                    scope_stack.push(ScopeFrame {
                        kind: ScopeKind::Loop { post_loop_env },
                        target_close_depth,
                    });
                    let inline = rest.trim_start_matches('{').trim();
                    if !inline.is_empty() {
                        self.exec_inline_stmt(
                            inline,
                            line_num,
                            env,
                            scope_stack,
                            active_iterators,
                            container_sizes,
                        );
                    }
                    return;
                } else if rest.starts_with('{') && opens == closes {
                    let post_loop_env = env.clone();
                    self.apply_for_header(header, env, container_sizes);
                    let inner = Self::extract_braced_inner(rest);
                    for st in Self::split_inline_stmts(inner) {
                        self.process_statement(
                            st,
                            line_num,
                            env,
                            active_iterators,
                            container_sizes,
                        );
                    }
                    *env = post_loop_env;
                    return;
                } else if !rest.contains('{') && rest.ends_with(';') {
                    let post_loop_env = env.clone();
                    self.apply_for_header(header, env, container_sizes);
                    self.process_statement(
                        rest,
                        line_num,
                        env,
                        active_iterators,
                        container_sizes,
                    );
                    *env = post_loop_env;
                    return;
                }
            }
        }

        // Check `while (...)`
        if Self::starts_with_keyword(trimmed, "while") {
            if let Some((cond_str, after_paren)) = extract_paren_expr(trimmed) {
                let cond_expr = parse_cpp_expr(cond_str);
                let rest = after_paren.trim();
                let (opens, closes) = count_braces(rest);
                if rest.is_empty() {
                    *pending_cf = Some(PendingCf::While { cond_expr });
                    return;
                } else if rest.starts_with('{') && opens > closes {
                    let post_loop_env = env.clone();
                    if let Some(ref ce) = cond_expr {
                        self.refine_cond(env, ce, true, container_sizes);
                    }
                    let target_close_depth = *brace_depth;
                    *brace_depth += opens - closes;
                    scope_stack.push(ScopeFrame {
                        kind: ScopeKind::Loop { post_loop_env },
                        target_close_depth,
                    });
                    let inline = rest.trim_start_matches('{').trim();
                    if !inline.is_empty() {
                        self.exec_inline_stmt(
                            inline,
                            line_num,
                            env,
                            scope_stack,
                            active_iterators,
                            container_sizes,
                        );
                    }
                    return;
                } else if rest.starts_with('{') && opens == closes {
                    let post_loop_env = env.clone();
                    if let Some(ref ce) = cond_expr {
                        self.refine_cond(env, ce, true, container_sizes);
                    }
                    let inner = Self::extract_braced_inner(rest);
                    for st in Self::split_inline_stmts(inner) {
                        self.process_statement(
                            st,
                            line_num,
                            env,
                            active_iterators,
                            container_sizes,
                        );
                    }
                    *env = post_loop_env;
                    return;
                }
            }
        }

        // Check `do` loop opener
        if Self::starts_with_keyword(trimmed, "do") {
            let after_do = trimmed["do".len()..].trim();
            if after_do.is_empty() {
                *pending_cf = Some(PendingCf::Do);
                return;
            } else if after_do.starts_with('{') {
                let post_loop_env = env.clone();
                let (opens, closes) = count_braces(after_do);
                if opens > closes {
                    let target_close_depth = *brace_depth;
                    *brace_depth += opens - closes;
                    scope_stack.push(ScopeFrame {
                        kind: ScopeKind::Loop { post_loop_env },
                        target_close_depth,
                    });
                    return;
                }
            }
        }

        // Ordinary statement or standalone `{` block
        let (opens, closes) = count_braces(trimmed);
        if trimmed == "{" {
            if *brace_depth > 0 {
                scope_stack.push(ScopeFrame {
                    kind: ScopeKind::Block,
                    target_close_depth: *brace_depth,
                });
            }
            *brace_depth += 1;
            return;
        }

        // Track net brace balance for inline blocks / brace-initialized vectors / function headers
        if opens > closes && trimmed.ends_with('{') && !trimmed.contains('=') {
            if *brace_depth > 0 {
                scope_stack.push(ScopeFrame {
                    kind: ScopeKind::Block,
                    target_close_depth: *brace_depth,
                });
            }
            *brace_depth += opens - closes;
            let without_brace = trimmed.trim_end_matches('{').trim();
            if !without_brace.is_empty() {
                self.process_statement(
                    without_brace,
                    line_num,
                    env,
                    active_iterators,
                    container_sizes,
                );
            }
            return;
        }

        *brace_depth += opens - closes;

        if Self::is_early_exit(trimmed) {
            if let Some(top) = scope_stack.last_mut() {
                match &mut top.kind {
                    ScopeKind::If { exited_early, .. } | ScopeKind::Else { exited_early, .. } => {
                        *exited_early = true;
                    }
                    _ => {}
                }
            }
        }

        self.process_statement(
            trimmed,
            line_num,
            env,
            active_iterators,
            container_sizes,
        );
    }

    fn exec_inline_stmt(
        &mut self,
        inline: &str,
        line_num: usize,
        env: &mut Env,
        scope_stack: &mut [ScopeFrame],
        active_iterators: &mut HashMap<String, (String, usize, bool)>,
        container_sizes: &mut HashMap<String, usize>,
    ) {
        for st in Self::split_inline_stmts(inline) {
            if Self::is_early_exit(st) {
                if let Some(top) = scope_stack.last_mut() {
                    match &mut top.kind {
                        ScopeKind::If { exited_early, .. } | ScopeKind::Else { exited_early, .. } => {
                            *exited_early = true;
                        }
                        _ => {}
                    }
                }
            }
            self.process_statement(
                st,
                line_num,
                env,
                active_iterators,
                container_sizes,
            );
        }
    }

    fn extract_braced_inner(s: &str) -> &str {
        if let Some(open) = s.find('{') {
            if let Some(close) = s[open + 1..].rfind('}') {
                return s[open + 1..open + 1 + close].trim();
            }
        }
        s.trim()
    }

    fn split_inline_stmts(s: &str) -> Vec<&str> {
        s.split(';')
            .map(|p| p.trim())
            .filter(|p| !p.is_empty())
            .collect()
    }

    fn process_statement(
        &mut self,
        stmt: &str,
        line_num: usize,
        env: &mut Env,
        active_iterators: &mut HashMap<String, (String, usize, bool)>,
        container_sizes: &mut HashMap<String, usize>,
    ) {
        self.track_container_decls(stmt, container_sizes);
        self.track_iterators(stmt, line_num, active_iterators);
        self.check_delete_operations(stmt, line_num, env);
        self.check_pointer_dereferences(stmt, line_num, env, active_iterators);
        self.check_virtual_calls_on_deleted(stmt, line_num, env);
        self.check_vector_bounds(stmt, line_num, container_sizes, env);
        self.check_division_by_zero(stmt, line_num, env, container_sizes);
        self.track_assignments_and_decls(stmt, env, container_sizes);
    }

    fn vir_uses_bitwise(expr: &VirExpr) -> bool {
        match expr {
            VirExpr::Binary(op, l, r) => {
                matches!(
                    op,
                    VirBinaryOp::BitAnd
                        | VirBinaryOp::BitOr
                        | VirBinaryOp::BitXor
                        | VirBinaryOp::Shl
                        | VirBinaryOp::Shr
                ) || Self::vir_uses_bitwise(l)
                    || Self::vir_uses_bitwise(r)
            }
            VirExpr::Unary(_, inner) => Self::vir_uses_bitwise(inner),
            _ => false,
        }
    }

    fn extract_var_offset(expr: &CppExpr) -> Option<(String, i64)> {
        if let Some(path) = cpp_expr_canonical_name(expr) {
            return Some((path, 0));
        }
        match expr {
            CppExpr::Binary(CppBinaryOp::Add, l, r) => match (
                cpp_expr_canonical_name(l),
                r.as_ref(),
                l.as_ref(),
                cpp_expr_canonical_name(r),
            ) {
                (Some(name), CppExpr::IntLit(k), _, _)
                | (_, _, CppExpr::IntLit(k), Some(name)) => Some((name, *k)),
                _ => None,
            },
            CppExpr::Binary(CppBinaryOp::Sub, l, r) => {
                if let (Some(name), CppExpr::IntLit(k)) = (cpp_expr_canonical_name(l), r.as_ref()) {
                    Some((name, -*k))
                } else {
                    None
                }
            }
            _ => None,
        }
    }

    fn collect_expr_vars(expr: &CppExpr, out: &mut HashSet<String>) {
        if let Some(path) = cpp_expr_canonical_name(expr) {
            out.insert(path);
            return;
        }
        match expr {
            CppExpr::Unary(_, inner) => Self::collect_expr_vars(inner, out),
            CppExpr::Binary(_, l, r) => {
                Self::collect_expr_vars(l, out);
                Self::collect_expr_vars(r, out);
            }
            _ => {}
        }
    }

    fn cond_to_vir(
        expr: &CppExpr,
        is_true: bool,
        container_sizes: &HashMap<String, usize>,
    ) -> Option<(HashSet<String>, VirExpr)> {
        match expr {
            CppExpr::Unary(CppUnaryOp::Not, inner) => {
                Self::cond_to_vir(inner, !is_true, container_sizes)
            }
            CppExpr::Binary(op, l, r) if matches!(op, CppBinaryOp::And | CppBinaryOp::Or) => {
                let effective_op = match (op, is_true) {
                    (CppBinaryOp::And, true) | (CppBinaryOp::Or, false) => VirBinaryOp::And,
                    (CppBinaryOp::Or, true) | (CppBinaryOp::And, false) => VirBinaryOp::Or,
                    _ => unreachable!(),
                };
                let (mut lv, lvir) = Self::cond_to_vir(l, is_true, container_sizes)?;
                let (rv, rvir) = Self::cond_to_vir(r, is_true, container_sizes)?;
                lv.extend(rv);
                Some((
                    lv,
                    VirExpr::Binary(effective_op, Box::new(lvir), Box::new(rvir)),
                ))
            }
            CppExpr::Binary(op, l, r)
                if matches!(
                    op,
                    CppBinaryOp::Eq
                        | CppBinaryOp::Ne
                        | CppBinaryOp::Lt
                        | CppBinaryOp::Le
                        | CppBinaryOp::Gt
                        | CppBinaryOp::Ge
                ) =>
            {
                let vop = match (op, is_true) {
                    (CppBinaryOp::Eq, true) | (CppBinaryOp::Ne, false) => VirBinaryOp::Eq,
                    (CppBinaryOp::Ne, true) | (CppBinaryOp::Eq, false) => VirBinaryOp::Ne,
                    (CppBinaryOp::Lt, true) | (CppBinaryOp::Ge, false) => VirBinaryOp::Lt,
                    (CppBinaryOp::Ge, true) | (CppBinaryOp::Lt, false) => VirBinaryOp::Ge,
                    (CppBinaryOp::Le, true) | (CppBinaryOp::Gt, false) => VirBinaryOp::Le,
                    (CppBinaryOp::Gt, true) | (CppBinaryOp::Le, false) => VirBinaryOp::Gt,
                    _ => return None,
                };
                let lvir = cpp_expr_to_vir(l, container_sizes);
                let rvir = cpp_expr_to_vir(r, container_sizes);
                if matches!(lvir, VirExpr::Call { .. }) || matches!(rvir, VirExpr::Call { .. }) {
                    return None;
                }
                let mut vars = HashSet::new();
                Self::collect_expr_vars(l, &mut vars);
                Self::collect_expr_vars(r, &mut vars);
                if vars.is_empty() {
                    return None;
                }
                Some((vars, VirExpr::Binary(vop, Box::new(lvir), Box::new(rvir))))
            }
            _ => None,
        }
    }

    fn apply_call_guard_constraints(
        &self,
        env: &mut Env,
        callee: &str,
        args: &[CppExpr],
        is_true: bool,
    ) {
        if !is_true {
            return;
        }
        let Some(summary) =
            Env::lookup_summary(&self.summaries, callee, self.current_class.as_deref())
        else {
            return;
        };
        for &(param_idx, ref iv, nz) in &summary.guard_constraints {
            if let Some(arg_expr) = args.get(param_idx) {
                if let Some(raw_path) = cpp_expr_canonical_name(arg_expr) {
                    let norm_path = env.normalize_path(&raw_path);
                    let lo = (iv.min > i64::MIN as i128).then_some(iv.min as i64);
                    let hi = (iv.max < i64::MAX as i128).then_some(iv.max as i64);
                    if lo.is_some() || hi.is_some() {
                        env.refine_var(&norm_path, lo, hi);
                    }
                    if nz {
                        env.mark_non_zero(&norm_path);
                        env.mark_guarded_ptr(&norm_path);
                    }
                }
            }
        }
    }

    fn refine_cond(
        &self,
        env: &mut Env,
        expr: &CppExpr,
        is_true: bool,
        container_sizes: &HashMap<String, usize>,
    ) {
        // A guard such as `while (n / i >= 1)` or `if (a % b == 0)` was
        // evaluated before the branch is taken, so its divisor was non-zero on
        // every well-defined path into the branch.
        let mut cond_divisors = Vec::new();
        collect_cond_divisors(expr, &mut cond_divisors);
        for d in cond_divisors {
            env.mark_non_zero(&d);
        }
        match expr {
            CppExpr::Unary(CppUnaryOp::Not, inner) => {
                self.refine_cond(env, inner, !is_true, container_sizes);
            }
            CppExpr::Binary(CppBinaryOp::And, lhs, rhs) => {
                if is_true {
                    self.refine_cond(env, lhs, true, container_sizes);
                    self.refine_cond(env, rhs, true, container_sizes);
                } else {
                    let disj = CppExpr::Binary(
                        CppBinaryOp::Or,
                        Box::new(CppExpr::Unary(CppUnaryOp::Not, lhs.clone())),
                        Box::new(CppExpr::Unary(CppUnaryOp::Not, rhs.clone())),
                    );
                    self.refine_cond(env, &disj, true, container_sizes);
                }
            }
            CppExpr::Binary(CppBinaryOp::Or, lhs, rhs) => {
                if !is_true {
                    self.refine_cond(env, lhs, false, container_sizes);
                    self.refine_cond(env, rhs, false, container_sizes);
                } else {
                    let mut left_env = env.clone();
                    let mut right_env = env.clone();
                    self.refine_cond(&mut left_env, lhs, true, container_sizes);
                    self.refine_cond(&mut right_env, rhs, true, container_sizes);
                    let mut joined = left_env.join(&right_env, env);
                    if let Some(pair) = Self::cond_to_vir(expr, true, container_sizes) {
                        joined.path_assumptions.push(pair);
                    }
                    *env = joined;
                }
            }
            CppExpr::Call { callee, args } => {
                self.apply_call_guard_constraints(env, callee, args, is_true);
            }
            CppExpr::MethodCall { method, args, .. } => {
                self.apply_call_guard_constraints(env, method, args, is_true);
            }
            CppExpr::Var(_) | CppExpr::Member { .. } => {
                if let Some(path) = cpp_expr_canonical_name(expr) {
                    if is_true {
                        env.mark_non_zero(&path);
                        env.mark_guarded_ptr(&path);
                    } else {
                        env.refine_var(&path, Some(0), Some(0));
                        env.mark_null_if_ptr(&path);
                    }
                }
            }
            CppExpr::Binary(op, lhs, rhs) => {
                // Handle `helper(x) != 0` / `helper(x) == true` / `helper(x) == 1`
                if matches!(op, CppBinaryOp::Eq | CppBinaryOp::Ne) {
                    let mut check_call = |call_side: &CppExpr, val_side: &CppExpr, eq: bool| {
                        let truthy = match val_side {
                            CppExpr::BoolLit(b) => Some(*b == eq),
                            CppExpr::IntLit(0) | CppExpr::NullLit => Some(!eq),
                            CppExpr::IntLit(v) if *v != 0 && eq => Some(true),
                            _ => None,
                        };
                        if let Some(eff_true) = truthy {
                            let final_true = if is_true { eff_true } else { !eff_true };
                            match call_side {
                                CppExpr::Call { callee, args } => {
                                    self.apply_call_guard_constraints(env, callee, args, final_true);
                                }
                                CppExpr::MethodCall { method, args, .. } => {
                                    self.apply_call_guard_constraints(env, method, args, final_true);
                                }
                                _ => {}
                            }
                        }
                    };
                    let is_eq = *op == CppBinaryOp::Eq;
                    check_call(lhs, rhs, is_eq);
                    check_call(rhs, lhs, is_eq);
                }

                let eff_op = if is_true {
                    *op
                } else {
                    match op {
                        CppBinaryOp::Eq => CppBinaryOp::Ne,
                        CppBinaryOp::Ne => CppBinaryOp::Eq,
                        CppBinaryOp::Lt => CppBinaryOp::Ge,
                        CppBinaryOp::Ge => CppBinaryOp::Lt,
                        CppBinaryOp::Le => CppBinaryOp::Gt,
                        CppBinaryOp::Gt => CppBinaryOp::Le,
                        _ => return,
                    }
                };

                if let Some((raw_deps, vir)) = Self::cond_to_vir(expr, is_true, container_sizes) {
                    let norm_deps: HashSet<String> =
                        raw_deps.into_iter().map(|d| env.normalize_path(&d)).collect();
                    env.path_assumptions.push((norm_deps, vir));
                }

                match eff_op {
                    CppBinaryOp::Eq => {
                        let r_iv = env.eval_interval_with_summaries(
                            rhs,
                            container_sizes,
                            &self.summaries,
                            self.current_class.as_deref(),
                        );
                        let l_iv = env.eval_interval_with_summaries(
                            lhs,
                            container_sizes,
                            &self.summaries,
                            self.current_class.as_deref(),
                        );
                        if let Some((var, off)) = Self::extract_var_offset(lhs) {
                            if r_iv.has_lower() || r_iv.has_upper() {
                                let lo = r_iv.has_lower().then(|| r_iv.min.saturating_sub(off));
                                let hi = r_iv.has_upper().then(|| r_iv.max.saturating_sub(off));
                                env.refine_var(&var, lo, hi);
                            }
                            if matches!(rhs.as_ref(), CppExpr::NullLit)
                                || (off == 0 && r_iv.is_constant() && r_iv.min == 0)
                            {
                                env.remove_non_zero(&var);
                                env.mark_null_if_ptr(&var);
                            }
                        }
                        if let Some((var, off)) = Self::extract_var_offset(rhs) {
                            if l_iv.has_lower() || l_iv.has_upper() {
                                let lo = l_iv.has_lower().then(|| l_iv.min.saturating_sub(off));
                                let hi = l_iv.has_upper().then(|| l_iv.max.saturating_sub(off));
                                env.refine_var(&var, lo, hi);
                            }
                            if matches!(lhs.as_ref(), CppExpr::NullLit)
                                || (off == 0 && l_iv.is_constant() && l_iv.min == 0)
                            {
                                env.remove_non_zero(&var);
                                env.mark_null_if_ptr(&var);
                            }
                        }
                    }
                    CppBinaryOp::Ne => {
                        let r_iv = env.eval_interval_with_summaries(
                            rhs,
                            container_sizes,
                            &self.summaries,
                            self.current_class.as_deref(),
                        );
                        let l_iv = env.eval_interval_with_summaries(
                            lhs,
                            container_sizes,
                            &self.summaries,
                            self.current_class.as_deref(),
                        );
                        if let Some(var) = cpp_expr_canonical_name(lhs) {
                            if matches!(rhs.as_ref(), CppExpr::NullLit)
                                || (r_iv.is_constant() && r_iv.min == 0)
                            {
                                env.mark_non_zero(&var);
                                env.mark_guarded_ptr(&var);
                            }
                        }
                        if let Some(var) = cpp_expr_canonical_name(rhs) {
                            if matches!(lhs.as_ref(), CppExpr::NullLit)
                                || (l_iv.is_constant() && l_iv.min == 0)
                            {
                                env.mark_non_zero(&var);
                                env.mark_guarded_ptr(&var);
                            }
                        }
                    }
                    CppBinaryOp::Lt | CppBinaryOp::Le | CppBinaryOp::Gt | CppBinaryOp::Ge => {
                        let (strict, small, large) = match eff_op {
                            CppBinaryOp::Lt => (true, lhs.as_ref(), rhs.as_ref()),
                            CppBinaryOp::Le => (false, lhs.as_ref(), rhs.as_ref()),
                            CppBinaryOp::Gt => (true, rhs.as_ref(), lhs.as_ref()),
                            CppBinaryOp::Ge => (false, rhs.as_ref(), lhs.as_ref()),
                            _ => unreachable!(),
                        };

                        // Check upper bound on `small`: small <(=) large
                        if let Some((var, off)) = Self::extract_var_offset(small) {
                            let large_iv = env.eval_interval_with_summaries(
                                large,
                                container_sizes,
                                &self.summaries,
                                self.current_class.as_deref(),
                            );
                            if large_iv.has_upper() {
                                let delta = if strict { 1 } else { 0 };
                                let hi = large_iv.max.saturating_sub(delta).saturating_sub(off);
                                env.refine_var(&var, None, Some(hi));
                            } else if strict {
                                if let CppExpr::SizeCall(vname) = large {
                                    if !container_sizes.contains_key(vname) {
                                        env.guarded_indices.insert(env.normalize_path(&var));
                                        env.guarded_indices.insert(var.clone());
                                    }
                                }
                            }
                        }

                        // Check lower bound on `large`: small <(=) large
                        if let Some((var, off)) = Self::extract_var_offset(large) {
                            let small_iv = env.eval_interval_with_summaries(
                                small,
                                container_sizes,
                                &self.summaries,
                                self.current_class.as_deref(),
                            );
                            if small_iv.has_lower() {
                                let delta = if strict { 1 } else { 0 };
                                let lo = small_iv.min.saturating_add(delta).saturating_sub(off);
                                env.refine_var(&var, Some(lo), None);
                            }
                        }
                    }
                    _ => {}
                }
            }
            _ => {}
        }
    }

    fn verify_with_vir_smt(
        target_vars: &[String],
        env: &Env,
        violation: &VirExpr,
        timeout_ms: u64,
    ) -> SolverVerdict {
        let mut all_vars: Vec<String> = Vec::new();
        for v in target_vars {
            let norm = env.normalize_path(v);
            if !all_vars.contains(&norm) {
                all_vars.push(norm);
            }
        }

        let mut selected_assumptions: Vec<VirExpr> = Vec::new();
        // Fixed-point 2-pass expansion to include transitive relational constraints
        let mut added_indices: HashSet<usize> = HashSet::new();
        for _ in 0..2 {
            let cur_set: HashSet<String> = all_vars.iter().cloned().collect();
            for (idx, (deps, vir)) in env.path_assumptions.iter().enumerate() {
                if !added_indices.contains(&idx)
                    && deps
                        .iter()
                        .any(|d| cur_set.contains(&env.normalize_path(d)) || cur_set.contains(d))
                {
                    added_indices.insert(idx);
                    selected_assumptions.push(vir.clone());
                    for d in deps {
                        let nd = env.normalize_path(d);
                        if !all_vars.contains(&nd) {
                            all_vars.push(nd);
                        }
                    }
                }
            }
        }

        let mut assumptions: Vec<VirExpr> = Vec::new();
        for v in &all_vars {
            let clean = sanitize_cpp_ident(v);
            let iv = env.get_interval(v);
            if iv.has_lower() {
                assumptions.push(VirExpr::Binary(
                    VirBinaryOp::Ge,
                    Box::new(VirExpr::Var(clean.clone())),
                    Box::new(VirExpr::ConstInt(iv.min as i128, 64)),
                ));
            }
            if iv.has_upper() {
                assumptions.push(VirExpr::Binary(
                    VirBinaryOp::Le,
                    Box::new(VirExpr::Var(clean.clone())),
                    Box::new(VirExpr::ConstInt(iv.max as i128, 64)),
                ));
            }
            if env.unsigned_vars.contains(v) && iv.min < 0 {
                assumptions.push(VirExpr::Binary(
                    VirBinaryOp::Ge,
                    Box::new(VirExpr::Var(clean.clone())),
                    Box::new(VirExpr::ConstInt(0, 64)),
                ));
            }
            if env.is_non_zero(v) && iv.contains_zero() {
                assumptions.push(VirExpr::Binary(
                    VirBinaryOp::Ne,
                    Box::new(VirExpr::Var(clean)),
                    Box::new(VirExpr::ConstInt(0, 64)),
                ));
            }
        }
        assumptions.extend(selected_assumptions);

        let sanitized_vars: Vec<String> = all_vars.iter().map(|v| sanitize_cpp_ident(v)).collect();
        discharge_vir_obligation(&assumptions, violation, &sanitized_vars, timeout_ms)
    }

    fn track_container_decls(
        &self,
        line: &str,
        container_sizes: &mut HashMap<String, usize>,
    ) {
        if line.contains("vector<") || line.contains("std::vector<") {
            if let Some(gt) = line.find('>') {
                let after = line[gt + 1..].trim();
                let name: String = after
                    .chars()
                    .take_while(|c| c.is_ascii_alphanumeric() || *c == '_')
                    .collect();
                if !name.is_empty() {
                    let rest = after[name.len()..].trim();
                    if rest.starts_with('(') {
                        if let Some(close) = rest.find(')') {
                            if let Ok(sz) = rest[1..close].trim().parse::<usize>() {
                                container_sizes.insert(name.clone(), sz);
                            }
                        }
                    } else if rest.starts_with('{') {
                        if let Some(close) = rest.find('}') {
                            let count = rest[1..close]
                                .split(',')
                                .filter(|s| !s.trim().is_empty())
                                .count();
                            container_sizes.insert(name.clone(), count);
                        }
                    } else if rest.starts_with('=') && rest.contains('{') {
                        if let Some(open) = rest.find('{') {
                            if let Some(close) = rest.find('}') {
                                let count = rest[open + 1..close]
                                    .split(',')
                                    .filter(|s| !s.trim().is_empty())
                                    .count();
                                container_sizes.insert(name.clone(), count);
                            }
                        }
                    } else if rest.starts_with(';') {
                        container_sizes.insert(name, 0);
                    }
                }
            }
        }
        // C2: Update/invalidate tracked vector sizes on mutating std::vector methods
        let trailing_ident = |prefix: &str| -> String {
            prefix
                .trim()
                .chars()
                .rev()
                .take_while(|c| c.is_ascii_alphanumeric() || *c == '_')
                .collect::<String>()
                .chars()
                .rev()
                .collect()
        };
        for mut_op in [".push_back(", ".emplace_back(", ".pop_back(", ".insert(", ".assign("] {
            if let Some(pos) = line.find(mut_op) {
                let vname = trailing_ident(&line[..pos]);
                if !vname.is_empty() {
                    if mut_op == ".push_back(" || mut_op == ".emplace_back(" {
                        if let Some(cur) = container_sizes.get_mut(&vname) {
                            *cur = cur.saturating_add(1);
                        }
                    } else {
                        container_sizes.remove(&vname);
                    }
                }
            }
        }
        if let Some(pos) = line.find(".resize(") {
            let vname = trailing_ident(&line[..pos]);
            if !vname.is_empty() {
                let after = &line[pos + 8..];
                if let Some(close) = after.find([',', ')']) {
                    if let Ok(sz) = after[..close].trim().parse::<usize>() {
                        container_sizes.insert(vname, sz);
                    } else {
                        container_sizes.remove(&vname);
                    }
                } else {
                    container_sizes.remove(&vname);
                }
            }
        }
        if let Some(pos) = line.find(".clear(") {
            let vname = trailing_ident(&line[..pos]);
            if !vname.is_empty() {
                container_sizes.insert(vname, 0);
            }
        }
    }

    fn track_iterators(
        &mut self,
        line: &str,
        line_num: usize,
        active_iterators: &mut HashMap<String, (String, usize, bool)>,
    ) {
        // Iterator declaration: auto it = v.begin();
        if (line.contains("auto ") || line.contains("iterator "))
            && line.contains(".begin()")
            && line.contains('=')
        {
            if let Some(eq) = line.find('=') {
                let before = line[..eq].trim();
                let it_name = before.split_whitespace().next_back().unwrap_or("");
                let after = line[eq + 1..].trim();
                if let Some(dot) = after.find(".begin()") {
                    let v_name = after[..dot].trim();
                    if !it_name.is_empty() && !v_name.is_empty() {
                        active_iterators.insert(
                            it_name.to_string(),
                            (v_name.to_string(), line_num, false),
                        );
                    }
                }
            }
        }

        // Container mutation invalidates iterators
        for (it, (v, _, is_inv)) in active_iterators.iter_mut() {
            if self.is_container_mutating_call(line, v) {
                let reassign = format!("{} = ", it);
                if !line.contains(&reassign) {
                    *is_inv = true;
                }
            }
        }

        // Sequential iterator use: *it, it->, ++it
        for (it, (v, _, is_inv)) in active_iterators.iter() {
            let use1 = format!("*{}", it);
            let use2 = format!("{}->", it);
            let use3 = format!("++{}", it);
            let use4 = format!("{}++", it);

            if line.contains(&use1)
                || line.contains(&use2)
                || line.contains(&use3)
                || line.contains(&use4)
            {
                self.obligations_total += 1;
                if *is_inv {
                    self.findings.push(Finding {
                        file: self.file_path.clone(),
                        line: line_num,
                        class: "cpp-iterator-invalidation".into(),
                        verdict: "proved-defect".into(),
                        message: format!(
                            "Iterator invalidation: iterator '{}' on '{}' used after container mutation",
                            it, v
                        ),
                    });
                } else {
                    self.obligations_proved_safe += 1;
                }
            }
        }
    }

    fn check_delete_operations(&mut self, line: &str, line_num: usize, env: &mut Env) {
        if line.starts_with("delete ")
            || line.starts_with("delete[] ")
            || line.starts_with("delete(")
            || line.contains(" delete ")
            || line.contains(" delete[] ")
        {
            let rest = if let Some(pos) = line.find("delete[]") {
                &line[pos + 8..]
            } else if let Some(pos) = line.find("delete") {
                &line[pos + 6..]
            } else {
                return;
            };
            let expr_str = rest
                .trim()
                .trim_end_matches(';')
                .trim()
                .trim_start_matches('(')
                .trim_end_matches(')')
                .trim();
            if expr_str.is_empty() {
                return;
            }
            let target = parse_cpp_expr(expr_str)
                .and_then(|e| cpp_expr_canonical_name(&e))
                .unwrap_or_else(|| {
                    expr_str
                        .chars()
                        .take_while(|c| {
                            c.is_ascii_alphanumeric() || *c == '_' || *c == '.' || *c == '-' || *c == '>'
                        })
                        .collect()
                });

            if !target.is_empty() {
                self.obligations_total += 1;
                let current_state = env.get_ptr_state(&target).unwrap_or(PtrState::Unknown);

                if current_state.may_be_deleted() {
                    self.findings.push(Finding {
                        file: self.file_path.clone(),
                        line: line_num,
                        class: "cpp-double-delete".into(),
                        verdict: "proved-defect".into(),
                        message: format!(
                            "Double delete: pointer '{}' deleted twice without intervening nulling",
                            expr_str
                        ),
                    });
                } else {
                    self.obligations_proved_safe += 1;
                    env.delete_ptr(&target);
                }
            }
        }
    }

    fn is_unary_star_at(haystack: &str, star_idx: usize) -> bool {
        let before = haystack[..star_idx].trim_end();
        if before.is_empty() {
            return true;
        }
        let last_ch = before.chars().next_back().unwrap();
        if !last_ch.is_ascii_alphanumeric() && last_ch != '_' && last_ch != ')' && last_ch != ']' {
            return true;
        }
        let last_word: String = before
            .chars()
            .rev()
            .take_while(|c| c.is_ascii_alphanumeric() || *c == '_')
            .collect::<String>()
            .chars()
            .rev()
            .collect();
        matches!(
            last_word.as_str(),
            "return" | "throw" | "case" | "delete" | "sizeof" | "co_return"
        )
    }

    fn find_surface_deref(stmt: &str, surface: &str) -> bool {
        let is_word_end = |s: &str, end: usize| -> bool {
            end >= s.len()
                || !s[end..]
                    .chars()
                    .next()
                    .is_some_and(|c| c.is_ascii_alphanumeric() || c == '_' || c == '.' || c == '-')
        };
        let is_word_start = |s: &str, start: usize| -> bool {
            start == 0
                || !s[..start]
                    .chars()
                    .next_back()
                    .is_some_and(|c| c.is_ascii_alphanumeric() || c == '_' || c == '.' || c == '>')
        };

        // 1. `*surface` or `*(surface)`
        for pat in [format!("*{}", surface), format!("*({})", surface)] {
            let mut from = 0usize;
            while let Some(rel) = stmt[from..].find(&pat) {
                let idx = from + rel;
                let end = idx + pat.len();
                if is_word_end(stmt, end) && Self::is_unary_star_at(stmt, idx) {
                    return true;
                }
                from = idx + 1;
            }
        }

        // 2. `surface->`
        let arrow_pat = format!("{}->", surface);
        let mut from = 0usize;
        while let Some(rel) = stmt[from..].find(&arrow_pat) {
            let idx = from + rel;
            if is_word_start(stmt, idx) {
                return true;
            }
            from = idx + 1;
        }

        // 3. `surface[` (excluding array declarations like `int p[10]`)
        let bracket_pat = format!("{}[", surface);
        let mut from = 0usize;
        while let Some(rel) = stmt[from..].find(&bracket_pat) {
            let idx = from + rel;
            if is_word_start(stmt, idx) {
                let before = stmt[..idx].trim_end();
                let is_array_decl = !before.is_empty()
                    && before
                        .chars()
                        .next_back()
                        .is_some_and(|c| c.is_ascii_alphanumeric() || c == '_' || c == '*');
                if !is_array_decl {
                    return true;
                }
            }
            from = idx + 1;
        }

        false
    }

    fn check_pointer_dereferences(
        &mut self,
        line: &str,
        line_num: usize,
        env: &Env,
        active_iterators: &HashMap<String, (String, usize, bool)>,
    ) {
        if line.starts_with("delete") || line.contains(" = new ") {
            return;
        }

        let tracked = env.all_tracked_pointers();
        for (canonical_key, state) in tracked {
            if active_iterators.contains_key(&canonical_key) {
                continue;
            }

            let mut surfaces = vec![canonical_key.clone()];
            if canonical_key.contains('.') {
                surfaces.push(canonical_key.replace('.', "->"));
                if let Some(member) = canonical_key.strip_prefix("this.") {
                    if env.class_members.contains(member) && !env.local_vars.contains(member) {
                        surfaces.push(member.to_string());
                    }
                }
            }

            let matched_surface = surfaces
                .iter()
                .find(|surf| Self::find_surface_deref(line, surf));

            if let Some(surf) = matched_surface {
                if state.may_be_deleted() {
                    self.obligations_total += 1;
                    self.findings.push(Finding {
                        file: self.file_path.clone(),
                        line: line_num,
                        class: "cpp-use-after-delete".into(),
                        verdict: "proved-defect".into(),
                        message: format!(
                            "Use after delete: pointer '{}' dereferenced after delete",
                            surf
                        ),
                    });
                    continue;
                }

                if env.is_guarded_ptr(&canonical_key) {
                    continue;
                }

                self.obligations_total += 1;
                if state.may_be_null() {
                    self.findings.push(Finding {
                        file: self.file_path.clone(),
                        line: line_num,
                        class: "cpp-null-deref".into(),
                        verdict: "proved-defect".into(),
                        message: format!("Null pointer dereference: pointer '{}' is null", surf),
                    });
                } else {
                    self.obligations_proved_safe += 1;
                }
            }
        }
    }

    fn check_virtual_calls_on_deleted(&mut self, line: &str, line_num: usize, env: &Env) {
        if let Some(pos) = line.find("->") {
            let before = &line[..pos];
            let var = before
                .split(|c: char| !c.is_ascii_alphanumeric() && c != '_')
                .filter(|s| !s.is_empty())
                .next_back();
            if let Some(v) = var {
                if let Some(state) = env.get_ptr_state(v) {
                    if state.may_be_deleted() {
                        self.obligations_total += 1;
                        self.findings.push(Finding {
                            file: self.file_path.clone(),
                            line: line_num,
                            class: "cpp-pure-virtual-call".into(),
                            verdict: "proved-defect".into(),
                            message: format!(
                                "Virtual call through deleted object pointer '{}'",
                                v
                            ),
                        });
                    }
                }
            }
        }
    }

    fn extract_lhs_target(lhs_raw: &str) -> Option<(String, bool, bool)> {
        let lhs = lhs_raw.trim();
        if lhs.is_empty() || lhs.contains('[') {
            return None;
        }
        // Unary dereference assignment `*p = ...` or `*(p) = ...` writes to pointee, not `p`
        if lhs.starts_with('*') {
            return None;
        }
        if let Some(expr) = parse_cpp_expr(lhs) {
            if let Some(path) = cpp_expr_canonical_name(&expr) {
                return Some((path, false, false));
            }
        }
        // Declaration like `int *p`, `Node* p`, `unsigned int x`, `const auto &y`
        let is_ptr_decl = lhs.contains('*');
        let is_unsigned =
            lhs.contains("unsigned") || lhs.contains("size_t") || lhs.contains("uint");
        let last_tok = lhs
            .split_whitespace()
            .next_back()?
            .trim_start_matches('*')
            .trim_start_matches('&');
        if !last_tok.is_empty()
            && last_tok
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || c == '_')
        {
            Some((last_tok.to_string(), is_ptr_decl, is_unsigned))
        } else {
            None
        }
    }

    fn track_assignments_and_decls(
        &self,
        line: &str,
        env: &mut Env,
        container_sizes: &mut HashMap<String, usize>,
    ) {
        let s = line.trim().trim_end_matches(';').trim();
        if s.is_empty() || s.starts_with('#') || s.starts_with("//") || s.starts_with("return") {
            return;
        }

        // Handle ++x / x++ / --x / x-- (including obj.len++ / this->len++)
        if let Some(raw_target) = s
            .strip_prefix("++")
            .or_else(|| s.strip_suffix("++"))
            .map(str::trim)
        {
            if let Some(expr) = parse_cpp_expr(raw_target) {
                if let Some(path) = cpp_expr_canonical_name(&expr) {
                    let next_iv = env.get_interval(&path).add(&Interval::point(1));
                    env.set_var_interval(&path, next_iv);
                    return;
                }
            }
        }
        if let Some(raw_target) = s
            .strip_prefix("--")
            .or_else(|| s.strip_suffix("--"))
            .map(str::trim)
        {
            if let Some(expr) = parse_cpp_expr(raw_target) {
                if let Some(path) = cpp_expr_canonical_name(&expr) {
                    let next_iv = env.get_interval(&path).sub(&Interval::point(1));
                    env.set_var_interval(&path, next_iv);
                    return;
                }
            }
        }

        // Handle compound assignments: +=, -=, *=, &=, |=, ^=, <<=, >>=
        for (op_str, bin_op) in [
            ("<<=", CppBinaryOp::Shl),
            (">>=", CppBinaryOp::Shr),
            ("+=", CppBinaryOp::Add),
            ("-=", CppBinaryOp::Sub),
            ("*=", CppBinaryOp::Mul),
            ("&=", CppBinaryOp::BitAnd),
            ("|=", CppBinaryOp::BitOr),
            ("^=", CppBinaryOp::BitXor),
        ] {
            if let Some((lhs_raw, rhs_raw)) = s.split_once(op_str) {
                if let Some(lhs_expr) = parse_cpp_expr(lhs_raw.trim()) {
                    if let Some(path) = cpp_expr_canonical_name(&lhs_expr) {
                        if let Some(rhs_expr) = parse_cpp_expr(rhs_raw.trim()) {
                            let synth = CppExpr::Binary(
                                bin_op,
                                Box::new(lhs_expr),
                                Box::new(rhs_expr),
                            );
                            let next_iv = env.eval_interval_with_summaries(
                                &synth,
                                container_sizes,
                                &self.summaries,
                                self.current_class.as_deref(),
                            );
                            let nz = env.is_expr_nonzero(
                                &synth,
                                container_sizes,
                                &self.summaries,
                                self.current_class.as_deref(),
                            );
                            env.set_var_interval(&path, next_iv);
                            if nz {
                                env.mark_non_zero(&path);
                            }
                        } else {
                            env.set_var_interval(&path, Interval::unknown());
                        }
                        return;
                    }
                }
            }
        }

        // Weak update on indexed field assignment `arr[i].field = rhs`
        if let Some((lhs_raw, rhs_raw)) = s.split_once('=') {
            if !s.contains("==")
                && !s.contains("!=")
                && !s.contains("<=")
                && !s.contains(">=")
                && lhs_raw.contains('[')
                && lhs_raw.contains('.')
            {
                let lhs_t = lhs_raw.trim();
                if let Some(bracket) = lhs_t.find('[') {
                    if let Some(dot) = lhs_t.rfind('.') {
                        if dot > bracket {
                            let base = lhs_t[..bracket].trim();
                            let field = lhs_t[dot + 1..].trim();
                            if !base.is_empty() && !field.is_empty() {
                                let key = format!("{}.{}", base, field);
                                let rhs_iv = parse_cpp_expr(rhs_raw.trim())
                                    .map(|e| {
                                        env.eval_interval_with_summaries(
                                            &e,
                                            container_sizes,
                                            &self.summaries,
                                            self.current_class.as_deref(),
                                        )
                                    })
                                    .unwrap_or_else(Interval::unknown);
                                env.weak_update_var_interval(&key, rhs_iv);
                                return;
                            }
                        }
                    }
                }
            }
        }

        // Standard assignment / declaration: `lhs = rhs`
        if s.contains('=')
            && !s.contains("==")
            && !s.contains("!=")
            && !s.contains("<=")
            && !s.contains(">=")
        {
            if let Some((lhs_raw, rhs_raw)) = s.split_once('=') {
                let Some((target_raw, is_ptr_decl, is_unsigned)) =
                    Self::extract_lhs_target(lhs_raw)
                else {
                    return;
                };
                if !target_raw.contains('.') && (is_ptr_decl || lhs_raw.trim().contains(' ')) {
                    env.local_vars.insert(target_raw.clone());
                }
                let target = env.normalize_path(&target_raw);
                if is_unsigned {
                    env.unsigned_vars.insert(target.clone());
                }
                // `v = f(...)` or `v = other` replaces the whole contents, so a
                // size remembered from the declaration (usually 0) is no longer
                // a bound at any later index expression.
                if container_sizes.contains_key(&target_raw) {
                    let rhs_trimmed = rhs_raw.trim();
                    let rhs_is_call = rhs_trimmed.contains('(')
                        && !rhs_trimmed.starts_with('{');
                    let rhs_is_name = !rhs_trimmed.is_empty()
                        && rhs_trimmed
                            .chars()
                            .all(|c| c.is_ascii_alphanumeric() || c == '_');
                    if rhs_is_call || rhs_is_name {
                        container_sizes.remove(&target_raw);
                        container_sizes.remove(&target);
                    }
                }

                let mut rhs = rhs_raw.trim();
                // Support chained assignment `p = q = new int;`
                if rhs.contains('=')
                    && !rhs.contains("==")
                    && !rhs.contains("!=")
                    && !rhs.contains("<=")
                    && !rhs.contains(">=")
                {
                    self.track_assignments_and_decls(rhs, env, container_sizes);
                    if let Some((mid_lhs, _)) = rhs.split_once('=') {
                        rhs = mid_lhs.trim();
                    }
                }

                // 1. Pointer allocation / null / aliasing / address-of tracking
                if rhs == "nullptr" || rhs == "NULL" {
                    env.set_ptr_state(&target, PtrState::Null);
                    env.set_var_interval(&target, Interval::point(0));
                    return;
                }
                if rhs.starts_with("new ") || rhs.starts_with("new\t") || rhs.contains(" new ") {
                    let region_id = env.alloc_region();
                    let extent = if let Some(b_open) = rhs.find('[') {
                        extract_balanced_delim(&rhs[b_open + 1..], b'[', b']')
                            .and_then(parse_cpp_expr)
                            .and_then(|e| {
                                let iv = env.eval_interval_with_summaries(
                                    &e,
                                    container_sizes,
                                    &self.summaries,
                                    self.current_class.as_deref(),
                                );
                                iv.is_constant().then_some(iv.min)
                            })
                    } else {
                        None
                    };
                    env.set_ptr_state(&target, PtrState::Allocated { region_id, extent });
                    return;
                }

                let parsed_rhs = parse_cpp_expr(rhs);
                if let Some(ref rhs_expr) = parsed_rhs {
                    match rhs_expr {
                        CppExpr::NullLit => {
                            env.set_ptr_state(&target, PtrState::Null);
                            env.set_var_interval(&target, Interval::point(0));
                            return;
                        }
                        CppExpr::Unary(CppUnaryOp::AddrOf, _) => {
                            env.set_ptr_state(&target, PtrState::NonNull);
                            return;
                        }
                        _ => {}
                    }
                    if let Some(src_raw) = cpp_expr_canonical_name(rhs_expr) {
                        let src_norm = env.normalize_path(&src_raw);
                        if let Some(src_ptr) = env.get_ptr_state(&src_norm) {
                            env.set_ptr_state(&target, src_ptr);
                        } else if env.is_guarded_ptr(&src_norm) {
                            // The source was checked non-null by an enclosing
                            // condition, so the copy is non-null too.
                            env.set_ptr_state(&target, PtrState::NonNull);
                        } else if is_ptr_decl || env.get_ptr_state(&target).is_some() {
                            let region_id = env.alloc_region();
                            let shared = PtrState::Allocated {
                                region_id,
                                extent: None,
                            };
                            env.set_ptr_state(&src_norm, shared.clone());
                            env.set_ptr_state(&target, shared);
                        }
                    } else if is_ptr_decl {
                        if env.is_expr_nonzero(
                            rhs_expr,
                            container_sizes,
                            &self.summaries,
                            self.current_class.as_deref(),
                        ) {
                            env.set_ptr_state(&target, PtrState::NonNull);
                        } else {
                            env.set_ptr_state(&target, PtrState::Unknown);
                        }
                    } else if env.get_ptr_state(&target).is_some() {
                        // Reassignment from an expression we cannot name (a call
                        // result, a member read, an index). The previous state -
                        // typically the `= nullptr` initialiser - says nothing
                        // about the new value, so it must not survive as a
                        // "definitely null" claim.
                        env.set_ptr_state(&target, PtrState::Unknown);
                    }

                    // 2. Integer / field interval & Z3 relational equality tracking
                    let iv = env.eval_interval_with_summaries(
                        rhs_expr,
                        container_sizes,
                        &self.summaries,
                        self.current_class.as_deref(),
                    );
                    let nz = env.is_expr_nonzero(
                        rhs_expr,
                        container_sizes,
                        &self.summaries,
                        self.current_class.as_deref(),
                    );
                    env.set_var_interval(&target, iv);
                    if nz {
                        env.mark_non_zero(&target);
                    }
                    if let Some((rhs_vir, vars)) =
                        cpp_expr_to_vir_and_vars(rhs_expr, container_sizes)
                    {
                        let norm_vars: Vec<String> =
                            vars.into_iter().map(|v| env.normalize_path(&v)).collect();
                        if !norm_vars.iter().any(|v| v == &target) {
                            let mut deps: HashSet<String> = norm_vars.into_iter().collect();
                            deps.insert(target.clone());
                            let eq = VirExpr::Binary(
                                VirBinaryOp::Eq,
                                Box::new(VirExpr::Var(sanitize_cpp_ident(&target))),
                                Box::new(rhs_vir),
                            );
                            env.path_assumptions.push((deps, eq));
                        }
                    }
                } else {
                    if is_ptr_decl {
                        env.set_ptr_state(&target, PtrState::Unknown);
                    } else if env.get_ptr_state(&target).is_some() {
                        // The right-hand side did not parse (an index expression
                        // such as `head[i]`, a cast, ...). It is not `nullptr`,
                        // so a stale "definitely null" state must not survive.
                        env.set_ptr_state(&target, PtrState::Unknown);
                    }
                    env.set_var_interval(&target, Interval::unknown());
                }
            }
        }
    }

    fn check_vector_bounds(
        &mut self,
        line: &str,
        line_num: usize,
        container_sizes: &HashMap<String, usize>,
        env: &Env,
    ) {
        for (vname, &size) in container_sizes {
            let pat_bracket = format!("{}[", vname);
            let pat_at = format!("{}.at(", vname);

            if let Some(pos) = Self::find_ident_pattern(line, &pat_bracket) {
                let after = &line[pos + pat_bracket.len()..];
                if let Some(idx_raw) = extract_balanced_delim(after, b'[', b']') {
                    let idx_str = idx_raw.trim();
                    self.eval_vector_index(vname, idx_str, size, line_num, env, container_sizes);
                }
            } else if let Some(pos) = Self::find_ident_pattern(line, &pat_at) {
                let after = &line[pos + pat_at.len()..];
                if let Some(idx_raw) = extract_balanced_delim(after, b'(', b')') {
                    let idx_str = idx_raw.trim();
                    self.eval_vector_index(vname, idx_str, size, line_num, env, container_sizes);
                }
            }
        }
    }

    fn find_ident_pattern(haystack: &str, pattern: &str) -> Option<usize> {
        let mut search_from = 0usize;
        while let Some(rel) = haystack[search_from..].find(pattern) {
            let idx = search_from + rel;
            let boundary_ok = idx == 0
                || !haystack[..idx]
                    .chars()
                    .next_back()
                    .is_some_and(|c| c.is_ascii_alphanumeric() || c == '_');
            if boundary_ok {
                return Some(idx);
            }
            search_from = idx + 1;
        }
        None
    }

    fn eval_vector_index(
        &mut self,
        vname: &str,
        idx_str: &str,
        size: usize,
        line_num: usize,
        env: &Env,
        container_sizes: &HashMap<String, usize>,
    ) {
        self.obligations_total += 1;

        let parsed_expr = parse_cpp_expr(idx_str);
        let iv_opt = parsed_expr
            .as_ref()
            .map(|e| {
                env.eval_interval_with_summaries(
                    e,
                    container_sizes,
                    &self.summaries,
                    self.current_class.as_deref(),
                )
            })
            .or_else(|| idx_str.parse::<i64>().ok().map(Interval::point));

        // 1. Constant index fast path (literal or constant-folded variable)
        if let Some(ref iv) = iv_opt {
            if iv.is_constant() {
                let idx_val = iv.min;
                if idx_val < 0 {
                    self.findings.push(Finding {
                        file: self.file_path.clone(),
                        line: line_num,
                        class: "cpp-vector-oob".into(),
                        verdict: "proved-defect".into(),
                        message: format!(
                            "Vector out of bounds: negative index '{}' on vector '{}'",
                            idx_str, vname
                        ),
                    });
                    return;
                } else if idx_val as usize >= size {
                    self.findings.push(Finding {
                        file: self.file_path.clone(),
                        line: line_num,
                        class: "cpp-vector-oob".into(),
                        verdict: "proved-defect".into(),
                        message: format!(
                            "Vector out of bounds: constant index {} >= size {} on vector '{}'",
                            idx_val, size, vname
                        ),
                    });
                    return;
                } else {
                    self.obligations_proved_safe += 1;
                    return;
                }
            }
        }

        // 2. Z3 SMT verification (auto-dispatches to QF_BV when bitwise operators are used)
        if let Some(ref expr) = parsed_expr {
            if let Some((vir_idx, vars)) = cpp_expr_to_vir_and_vars(expr, container_sizes) {
                // A solver counter-example is only evidence about this program
                // when the index domain is measured: with a free index
                // variable Z3 can always choose `i = size`, which says nothing
                // about any reachable index.
                let index_measured = !vars.is_empty()
                    && vars.iter().all(|v| env.get_interval(v).is_bounded());
                let has_bound = index_measured || Self::vir_uses_bitwise(&vir_idx);
                if has_bound {
                    let lo_viol = VirExpr::Binary(
                        VirBinaryOp::Lt,
                        Box::new(vir_idx.clone()),
                        Box::new(VirExpr::ConstInt(0, 64)),
                    );
                    let hi_viol = VirExpr::Binary(
                        VirBinaryOp::Ge,
                        Box::new(vir_idx),
                        Box::new(VirExpr::ConstInt(size as i128, 64)),
                    );
                    let violation =
                        VirExpr::Binary(VirBinaryOp::Or, Box::new(lo_viol), Box::new(hi_viol));

                    match Self::verify_with_vir_smt(&vars, env, &violation, 1500) {
                        SolverVerdict::Pass => {
                            self.obligations_proved_safe += 1;
                            return;
                        }
                        SolverVerdict::Fail { model } => {
                            let witness = format_z3_witness(&vars, &model);
                            self.findings.push(Finding {
                                file: self.file_path.clone(),
                                line: line_num,
                                class: "cpp-vector-oob".into(),
                                verdict: "proved-defect".into(),
                                message: format!(
                                    "Vector out of bounds: index '{}' may violate bounds [0, {}) on vector '{}' [Z3 witness: {}]",
                                    idx_str, size, vname, witness
                                ),
                            });
                            return;
                        }
                        SolverVerdict::Warn { .. } => {}
                    }
                }
            }
        }

        // 3. Symbolic / interval fallback for unconstrained or solver-warned cases
        if let Some(ref iv) = iv_opt {
            if iv.has_lower() && iv.has_upper() && iv.min >= 0 && (iv.max as usize) < size {
                self.obligations_proved_safe += 1;
                return;
            }
        }
        let norm_idx = env.normalize_path(idx_str);
        if env.guarded_indices.contains(idx_str) || env.guarded_indices.contains(&norm_idx) {
            self.obligations_proved_safe += 1;
        } else {
            self.findings.push(Finding {
                file: self.file_path.clone(),
                line: line_num,
                class: "cpp-vector-oob".into(),
                verdict: "possible-defect".into(),
                message: format!(
                    "Potential vector out of bounds: index '{}' without bounds check against '{}'",
                    idx_str, vname
                ),
            });
        }
    }

    fn check_division_by_zero(
        &mut self,
        line: &str,
        line_num: usize,
        env: &Env,
        container_sizes: &HashMap<String, usize>,
    ) {
        let divisors = extract_divisors_from_line(line);
        for divisor_raw in divisors {
            self.obligations_total += 1;
            // `static_cast<double>(x)` / `double(x)` divide by the value of the
            // operand; the type name is not a variable.
            let divisor = cpp_divisor_strip_casts(&divisor_raw);

            if divisor == "0" {
                self.findings.push(Finding {
                    file: self.file_path.clone(),
                    line: line_num,
                    class: "cpp-div-by-zero".into(),
                    verdict: "proved-defect".into(),
                    message: "Division by zero: divisor is literal 0".into(),
                });
                continue;
            }

            // `sizeof` of a complete type is at least 1 and a non-zero float/integer
            // literal is never zero; a product only when every factor is proven non-zero.
            if cpp_divisor_never_zero(&divisor) {
                self.obligations_proved_safe += 1;
                continue;
            }

            // A file-wide `const`/`constexpr`/`#define` integer with a literal
            // initialiser cannot change, so it either proves the divisor or is
            // itself the zero divisor. A local of the same name shadows it.
            if !env.local_vars.contains(divisor.trim()) {
                if let Some(&value) = self.file_consts.get(divisor.trim()) {
                    if value == 0 {
                        self.findings.push(Finding {
                            file: self.file_path.clone(),
                            line: line_num,
                            class: "cpp-div-by-zero".into(),
                            verdict: "proved-defect".into(),
                            message: format!(
                                "Division by zero: divisor '{}' is the constant 0",
                                divisor
                            ),
                        });
                    } else {
                        self.obligations_proved_safe += 1;
                    }
                    continue;
                }
            }

            let parsed_expr = parse_cpp_expr(&divisor);
            let iv_opt = parsed_expr
                .as_ref()
                .map(|e| {
                    env.eval_interval_with_summaries(
                        e,
                        container_sizes,
                        &self.summaries,
                        self.current_class.as_deref(),
                    )
                })
                .or_else(|| divisor.parse::<i64>().ok().map(Interval::point));

            if let Some(ref iv) = iv_opt {
                if iv.is_constant() {
                    if iv.min == 0 {
                        self.findings.push(Finding {
                            file: self.file_path.clone(),
                            line: line_num,
                            class: "cpp-div-by-zero".into(),
                            verdict: "proved-defect".into(),
                            message: format!(
                                "Division by zero: divisor variable '{}' is 0",
                                divisor
                            ),
                        });
                    } else {
                        self.obligations_proved_safe += 1;
                    }
                    continue;
                }
            }

            if let Some(ref expr) = parsed_expr {
                if env.is_expr_nonzero(
                    expr,
                    container_sizes,
                    &self.summaries,
                    self.current_class.as_deref(),
                ) {
                    self.obligations_proved_safe += 1;
                    continue;
                }
            }

            // Z3 SMT discharge (auto-dispatches to QF_BV when bitwise operators are used)
            if let Some(ref expr) = parsed_expr {
                if let Some((vir_div, vars)) = cpp_expr_to_vir_and_vars(expr, container_sizes) {
                    let has_bound = vars
                        .iter()
                        .any(|v| env.get_interval(v).is_bounded() || env.is_non_zero(v))
                        || Self::vir_uses_bitwise(&vir_div)
                        || env.has_path_assumption_for(&vars);
                    if has_bound {
                        let violation = VirExpr::Binary(
                            VirBinaryOp::Eq,
                            Box::new(vir_div),
                            Box::new(VirExpr::ConstInt(0, 64)),
                        );
                        match Self::verify_with_vir_smt(&vars, env, &violation, 1500) {
                            SolverVerdict::Pass => {
                                self.obligations_proved_safe += 1;
                                continue;
                            }
                            SolverVerdict::Fail { model } => {
                                let witness = format_z3_witness(&vars, &model);
                                self.findings.push(Finding {
                                    file: self.file_path.clone(),
                                    line: line_num,
                                    class: "cpp-div-by-zero".into(),
                                    verdict: "proved-defect".into(),
                                    message: format!(
                                        "Division by zero: divisor '{}' can evaluate to 0 [Z3 witness: {}]",
                                        divisor, witness
                                    ),
                                });
                                continue;
                            }
                            SolverVerdict::Warn { .. } => {}
                        }
                    }
                }
            }

            if let Some(ref iv) = iv_opt {
                if iv.is_strictly_positive() || iv.is_strictly_negative() {
                    self.obligations_proved_safe += 1;
                    continue;
                }
            }

            // `a / b` where `a` or `b` is an object of a user-defined class calls that
            // class's `operator/`; the builtin division-by-zero rule does not apply, and
            // the class decides for itself (uint128_t, for instance, returns 0).
            if env.class_typed.contains(divisor.trim()) {
                self.obligations_proved_safe += 1;
                continue;
            }

            if env.is_non_zero(&divisor)
                || matches!(
                    divisor.as_str(),
                    "CLOCKS_PER_SEC" | "RAND_MAX" | "M_PI" | "M_E" | "INT_MAX" | "UINT_MAX" | "SIZE_MAX"
                )
            {
                self.obligations_proved_safe += 1;
            } else {
                self.findings.push(Finding {
                    file: self.file_path.clone(),
                    line: line_num,
                    class: "cpp-div-by-zero".into(),
                    verdict: "possible-defect".into(),
                    message: format!(
                        "Potential division by zero: divisor '{}' is unconstrained and may evaluate to 0",
                        divisor
                    ),
                });
            }
        }
    }
}
