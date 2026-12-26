//! C-RMM Invariant Verification Engine.
//!
//! Verifies 6 critical defect classes:
//! 1. `c-buffer-overflow`: Spatial bounds (0 <= offset && offset + size <= extent)
//! 2. `c-use-after-free`: Temporal validity of pointer region
//! 3. `c-double-free`: Free on already freed region
//! 4. `c-null-deref`: Dereference of NULL / 0 pointer
//! 5. `c-div-by-zero`: Division by variable that can be zero
//! 6. `c-signed-overflow`: Signed arithmetic bounds

use crate::c::ast::*;
use crate::langaudit::Finding;
use crate::python::solver::{sanitize_ident, SolverVerdict};
use crate::vir::ast::{VirBinaryOp, VirExpr, VirUnaryOp};
use std::collections::{HashMap, HashSet};

const INT32_MIN: i64 = -2147483648;
const INT32_MAX: i64 = 2147483647;

#[derive(Debug, Clone, PartialEq)]
pub struct Interval {
    pub min: i64,
    pub max: i64,
}

const INTERVAL_MIN: i64 = -1_000_000_000;
const INTERVAL_MAX: i64 = 1_000_000_000;

impl Interval {
    pub fn point(val: i64) -> Self {
        Self { min: val, max: val }
    }

    pub fn new(min: i64, max: i64) -> Self {
        Self { min, max }
    }

    pub fn unknown() -> Self {
        Self {
            min: INTERVAL_MIN,
            max: INTERVAL_MAX,
        }
    }

    pub fn is_constant(&self) -> bool {
        self.min == self.max
    }

    /// An interval that still spans the whole sentinel range carries no information: the bounds
    /// are the `INTERVAL_MIN`/`INTERVAL_MAX` placeholders, not measured values.
    pub fn is_unknown(&self) -> bool {
        self.min <= INTERVAL_MIN && self.max >= INTERVAL_MAX
    }

    /// A real lower bound, not the placeholder. Saturating arithmetic moves the placeholder by at
    /// most a few steps (`i - 1` on an unbounded `i` gives `INTERVAL_MIN - 1`), so values right at
    /// the edge of the sentinel range are still "unknown", never a measured index.
    pub fn min_known(&self) -> bool {
        self.min > INTERVAL_MIN + 2
    }

    pub fn max_known(&self) -> bool {
        self.max < INTERVAL_MAX - 2
    }

    pub fn add(&self, other: &Self) -> Self {
        Self {
            min: self.min.saturating_add(other.min),
            max: self.max.saturating_add(other.max),
        }
    }

    pub fn sub(&self, other: &Self) -> Self {
        Self {
            min: self.min.saturating_sub(other.max),
            max: self.max.saturating_sub(other.min),
        }
    }

    pub fn mul(&self, other: &Self) -> Self {
        let p1 = self.min.saturating_mul(other.min);
        let p2 = self.min.saturating_mul(other.max);
        let p3 = self.max.saturating_mul(other.min);
        let p4 = self.max.saturating_mul(other.max);
        let min = p1.min(p2).min(p3).min(p4);
        let max = p1.max(p2).max(p3).max(p4);
        Self { min, max }
    }

    pub fn contains_zero(&self) -> bool {
        self.min <= 0 && self.max >= 0
    }

    pub fn is_strictly_positive(&self) -> bool {
        self.min > 0
    }

    pub fn is_strictly_negative(&self) -> bool {
        self.max < 0
    }

    pub fn union(&self, other: &Self) -> Self {
        Self {
            min: self.min.min(other.min),
            max: self.max.max(other.max),
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub enum PtrState {
    Null,
    NonNull,
    Allocated {
        region_id: u64,
        extent: Option<usize>,
    },
    Freed {
        region_id: u64,
    },
    StackBuffer {
        extent: usize,
    },
    Multi(Vec<PtrState>),
    Unknown,
}

impl PtrState {
    pub fn join(a: &PtrState, b: &PtrState) -> PtrState {
        if a == b {
            return a.clone();
        }
        if matches!(a, PtrState::Unknown) || matches!(b, PtrState::Unknown) {
            return PtrState::Unknown;
        }
        let mut items = Vec::new();
        let mut push_flat = |st: &PtrState| match st {
            PtrState::Multi(inner) => {
                for x in inner {
                    if !items.contains(x) && items.len() < 8 {
                        items.push(x.clone());
                    }
                }
            }
            other => {
                if !items.contains(other) && items.len() < 8 {
                    items.push(other.clone());
                }
            }
        };
        push_flat(a);
        push_flat(b);
        if items.len() == 1 {
            items.into_iter().next().unwrap()
        } else {
            PtrState::Multi(items)
        }
    }
}

#[derive(Debug, Clone)]
pub struct Env {
    pub intervals: HashMap<String, Interval>,
    pub pointers: HashMap<String, PtrState>,
    pub pointer_offsets: HashMap<String, Interval>,
    pub field_intervals: HashMap<(u64, String), Interval>,
    pub field_pointers: HashMap<(u64, String), PtrState>,
    pub non_zero: HashSet<String>,
    /// Variables whose static type is an unsigned integer type: they can never be negative.
    pub unsigned_vars: HashSet<String>,
    pub freed_regions: Vec<u64>,
    pub next_region_id: u64,
}

impl Env {
    pub fn new() -> Self {
        Self {
            intervals: HashMap::new(),
            pointers: HashMap::new(),
            pointer_offsets: HashMap::new(),
            field_intervals: HashMap::new(),
            field_pointers: HashMap::new(),
            non_zero: HashSet::new(),
            unsigned_vars: HashSet::new(),
            freed_regions: Vec::new(),
            next_region_id: 1,
        }
    }

    pub fn alloc_region(&mut self) -> u64 {
        let id = self.next_region_id;
        self.next_region_id += 1;
        id
    }

    pub fn get_interval(&self, name: &str) -> Interval {
        self.intervals.get(name).cloned().unwrap_or_else(Interval::unknown)
    }

    pub fn set_interval(&mut self, name: &str, iv: Interval) {
        if iv.contains_zero() {
            self.non_zero.remove(name);
        } else {
            self.non_zero.insert(name.to_string());
        }
        self.intervals.insert(name.to_string(), iv);
    }

    pub fn get_pointer(&self, name: &str) -> PtrState {
        self.pointers.get(name).cloned().unwrap_or(PtrState::Unknown)
    }

    pub fn set_pointer(&mut self, name: &str, st: PtrState) {
        self.pointers.insert(name.to_string(), st);
    }

    pub fn get_pointer_offset(&self, name: &str) -> Interval {
        self.pointer_offsets
            .get(name)
            .cloned()
            .unwrap_or_else(|| Interval::point(0))
    }

    pub fn set_pointer_offset(&mut self, name: &str, offset: Interval) {
        self.pointer_offsets.insert(name.to_string(), offset);
    }

    pub fn is_state_freed(&self, st: &PtrState) -> bool {
        match st {
            PtrState::Freed { .. } => true,
            PtrState::Allocated { region_id, .. } => self.freed_regions.contains(region_id),
            PtrState::Multi(items) => items.iter().any(|it| self.is_state_freed(it)),
            _ => false,
        }
    }

    pub fn is_state_definitely_null(&self, st: &PtrState) -> bool {
        match st {
            PtrState::Null => true,
            PtrState::Multi(items) => {
                !items.is_empty() && items.iter().all(|it| self.is_state_definitely_null(it))
            }
            _ => false,
        }
    }

    /// True when the pointer is NULL on some paths but not on all of them.
    pub fn is_state_maybe_null(&self, st: &PtrState) -> bool {
        match st {
            PtrState::Multi(items) => {
                items.iter().any(|it| self.is_state_definitely_null(it) || self.is_state_maybe_null(it))
                    && !self.is_state_definitely_null(st)
            }
            _ => false,
        }
    }

    pub fn state_extent(&self, st: &PtrState) -> Option<usize> {
        match st {
            PtrState::StackBuffer { extent } => Some(*extent),
            PtrState::Allocated { extent, .. } => *extent,
            PtrState::Multi(items) if !items.is_empty() => {
                let mut min_ext = None;
                for it in items {
                    let ext = self.state_extent(it)?;
                    min_ext = Some(min_ext.map_or(ext, |m: usize| m.min(ext)));
                }
                min_ext
            }
            _ => None,
        }
    }

    pub fn region_ids(&self, st: &PtrState) -> Vec<u64> {
        let mut ids = Vec::new();
        match st {
            PtrState::Allocated { region_id, .. } | PtrState::Freed { region_id } => {
                ids.push(*region_id);
            }
            PtrState::Multi(items) => {
                for it in items {
                    for id in self.region_ids(it) {
                        if !ids.contains(&id) {
                            ids.push(id);
                        }
                    }
                }
            }
            _ => {}
        }
        ids
    }

    pub fn free_pointer(&mut self, name: &str) -> Option<u64> {
        let st = self.get_pointer(name);
        match st {
            PtrState::Allocated { region_id, .. } => {
                if !self.freed_regions.contains(&region_id) {
                    self.freed_regions.push(region_id);
                }
                self.set_pointer(name, PtrState::Freed { region_id });
                Some(region_id)
            }
            PtrState::Freed { region_id } => Some(region_id),
            PtrState::Multi(items) => {
                let mut first = None;
                for it in items {
                    if let PtrState::Allocated { region_id, .. } | PtrState::Freed { region_id } =
                        it
                    {
                        if !self.freed_regions.contains(&region_id) {
                            self.freed_regions.push(region_id);
                        }
                        if first.is_none() {
                            first = Some(region_id);
                        }
                    }
                }
                if let Some(id) = first {
                    self.set_pointer(name, PtrState::Freed { region_id: id });
                    Some(id)
                } else {
                    let id = self.alloc_region();
                    self.freed_regions.push(id);
                    self.set_pointer(name, PtrState::Freed { region_id: id });
                    Some(id)
                }
            }
            _ => {
                let id = self.alloc_region();
                self.freed_regions.push(id);
                self.set_pointer(name, PtrState::Freed { region_id: id });
                Some(id)
            }
        }
    }

    pub fn merge(&mut self, other: &Env) {
        for r in &other.freed_regions {
            if !self.freed_regions.contains(r) {
                self.freed_regions.push(*r);
            }
        }

        for k in &other.unsigned_vars {
            self.unsigned_vars.insert(k.clone());
        }

        for (k, v) in &other.intervals {
            if let Some(my_v) = self.intervals.get_mut(k) {
                *my_v = my_v.union(v);
            } else {
                self.intervals.insert(k.clone(), v.clone());
            }
        }

        for (k, v) in &other.pointers {
            if let Some(my_v) = self.pointers.get_mut(k) {
                if my_v != v {
                    if matches!(my_v, PtrState::Freed { .. }) || matches!(v, PtrState::Freed { .. }) {
                        if !matches!(my_v, PtrState::Freed { .. }) {
                            *my_v = v.clone();
                        }
                    } else if matches!(my_v, PtrState::Null) || matches!(v, PtrState::Null) {
                        *my_v = PtrState::Unknown;
                    } else if let (
                        PtrState::Allocated {
                            region_id: a, ..
                        },
                        PtrState::Allocated {
                            region_id: b, ..
                        },
                    ) = (my_v.clone(), v.clone())
                    {
                        // Two different objects: a state whose region was already freed is
                        // a stale pre-branch copy, not evidence that the pointer is dangling.
                        let a_freed = self.freed_regions.contains(&a);
                        let b_freed = self.freed_regions.contains(&b);
                        if a != b && a_freed != b_freed {
                            *my_v = if a_freed { v.clone() } else { my_v.clone() };
                        } else {
                            *my_v = PtrState::join(my_v, v);
                        }
                    } else {
                        *my_v = PtrState::join(my_v, v);
                    }
                }
            } else {
                self.pointers.insert(k.clone(), v.clone());
            }
        }

        for (k, v) in &other.pointer_offsets {
            if let Some(my_v) = self.pointer_offsets.get_mut(k) {
                *my_v = my_v.union(v);
            } else {
                self.pointer_offsets
                    .insert(k.clone(), Interval::point(0).union(v));
            }
        }
        for (k, my_v) in self.pointer_offsets.iter_mut() {
            if !other.pointer_offsets.contains_key(k) {
                *my_v = my_v.union(&Interval::point(0));
            }
        }

        for (k, v) in &other.field_intervals {
            if let Some(my_v) = self.field_intervals.get_mut(k) {
                *my_v = my_v.union(v);
            } else {
                self.field_intervals.insert(k.clone(), v.clone());
            }
        }

        for (k, v) in &other.field_pointers {
            if let Some(my_v) = self.field_pointers.get_mut(k) {
                *my_v = PtrState::join(my_v, v);
            } else {
                self.field_pointers.insert(k.clone(), v.clone());
            }
        }

        self.non_zero.retain(|k| other.non_zero.contains(k));

        for r in &other.freed_regions {
            if !self.freed_regions.contains(r) {
                self.freed_regions.push(*r);
            }
        }
    }
}

pub struct Analyzer {
    pub file_path: String,
    pub obligations_total: usize,
    pub obligations_proved_safe: usize,
    pub findings: Vec<Finding>,
    pub summaries: crate::vir::interproc::ProgramSummaries,
    /// Integer object-like macros (`#define N 100`). The preprocessor is not expanded, so the
    /// frontend resolves the plain numeric ones directly; without them `x % MOD` looks like a
    /// divisor that can be zero and `x / N` like a division with an unknown denominator.
    pub int_macros: HashMap<String, i64>,
}

impl Analyzer {
    #[allow(dead_code)]
    pub fn new(file_path: &str) -> Self {
        Self::with_summaries(file_path, crate::vir::interproc::ProgramSummaries::default())
    }

    pub fn with_summaries(
        file_path: &str,
        summaries: crate::vir::interproc::ProgramSummaries,
    ) -> Self {
        Self {
            file_path: file_path.to_string(),
            obligations_total: 0,
            obligations_proved_safe: 0,
            findings: Vec::new(),
            summaries,
            int_macros: HashMap::new(),
        }
    }

    pub fn analyze_function(&mut self, func: &Function) {
        let mut env = Env::new();

        // Register parameters
        for p in &func.params {
            if p.ty.is_pointer() || matches!(p.ty, Type::Struct(_)) {
                let region_id = env.alloc_region();
                env.set_pointer(
                    &p.name,
                    PtrState::Allocated {
                        region_id,
                        extent: None,
                    },
                );
                env.set_pointer_offset(&p.name, Interval::point(0));
            } else if p.ty.is_array() {
                let ext = match &p.ty {
                    Type::Array(_, Some(sz)) => *sz,
                    _ => 100, // assumed parameter buffer size
                };
                env.set_pointer(&p.name, PtrState::StackBuffer { extent: ext });
            } else if is_unsigned_int(&p.ty) {
                // An unsigned parameter can never be negative: indexing with it can overflow
                // the buffer, but "index is negative" would be a wrong claim.
                env.unsigned_vars.insert(p.name.clone());
                env.set_interval(&p.name, Interval::new(0, INTERVAL_MAX));
            } else {
                env.set_interval(&p.name, Interval::unknown());
            }
        }

        if let Some(body) = &func.body {
            for stmt in body {
                self.analyze_stmt(stmt, &mut env);
            }
        }
    }

    fn analyze_stmt(&mut self, stmt: &Stmt, env: &mut Env) -> bool {
        // Returns true if control flow definitely terminates (e.g. return)
        match stmt {
            Stmt::Decl(decls, _) => {
                for d in decls {
                    self.analyze_var_decl(d, env);
                }
                false
            }
            Stmt::Expr(expr, _) => {
                self.analyze_expr(expr, env);
                // `exit`/`abort` and friends never return, so the state they leave
                // behind must not be merged into the code after the statement.
                is_noreturn_call(expr)
            }
            Stmt::Block(stmts, _) => {
                for s in stmts {
                    if self.analyze_stmt(s, env) {
                        return true;
                    }
                }
                false
            }
            Stmt::If {
                cond,
                then_branch,
                else_branch,
                ..
            } => {
                self.analyze_expr(cond, env);

                let mut then_env = env.clone();
                let mut else_env = env.clone();

                self.refine_cond(cond, &mut then_env, true);
                self.refine_cond(cond, &mut else_env, false);

                let then_ret = self.analyze_stmt(then_branch, &mut then_env);
                let else_ret = if let Some(eb) = else_branch {
                    self.analyze_stmt(eb, &mut else_env)
                } else {
                    false
                };

                if then_ret && !else_ret {
                    *env = else_env;
                } else if !then_ret && else_ret {
                    *env = then_env;
                } else if !then_ret && !else_ret {
                    *env = then_env;
                    env.merge(&else_env);
                }
                then_ret && else_ret
            }
            Stmt::While { cond, body, .. } | Stmt::DoWhile { body, cond, .. } => {
                self.analyze_expr(cond, env);
                let mut loop_env = env.clone();
                self.refine_cond(cond, &mut loop_env, true);
                self.analyze_stmt(body, &mut loop_env);
                env.merge(&loop_env);
                false
            }
            Stmt::For {
                init,
                cond,
                step,
                body,
                ..
            } => {
                if let Some(i) = init {
                    self.analyze_stmt(i, env);
                }

                // C1: Detect monotonic loop invariant via vir::induct
                let mut loop_env = env.clone();
                let mut induct_fact = None;
                if let (Some(c), Some(s)) = (cond.as_ref(), step.as_ref()) {
                    if let Some((desc, guard_op, ub_expr)) = self.extract_c_loop_descriptor(c, s, env) {
                        if let Some(fact) = crate::vir::induct::verify_monotonic_loop_invariant(&desc, guard_op) {
                            let ub_max = ub_expr
                                .map(|e| {
                                    let iv = self.eval_expr_interval(e, env);
                                    if iv.max < INTERVAL_MAX && fact.strictly_below_upper {
                                        iv.max.saturating_sub(1)
                                    } else {
                                        iv.max
                                    }
                                })
                                .or_else(|| fact.upper_bound_const_excl.map(|u| (u - 1) as i64))
                                .unwrap_or(INTERVAL_MAX);
                            let hi = ub_max.max(fact.lower_bound as i64);
                            loop_env.set_interval(
                                &fact.counter_var,
                                Interval::new(fact.lower_bound as i64, hi),
                            );
                            induct_fact = Some(fact);
                        }
                    }
                }

                if let Some(c) = cond {
                    self.analyze_expr(c, env);
                    self.refine_cond(c, &mut loop_env, true);

                    // Check if condition uses `<=` with an array bound (off-by-one detection)
                    if let Expr::Binary {
                        op: BinaryOp::Le,
                        lhs,
                        rhs,
                        ..
                    } = c
                    {
                        if let Expr::Ident(var_name, _) = lhs.as_ref() {
                            let bound_val = self.eval_expr_interval(rhs, env);
                            if bound_val.is_constant() {
                                loop_env.set_interval(
                                    var_name,
                                    Interval::new(0, bound_val.max),
                                );
                            }
                        }
                    }
                }

                self.analyze_stmt(body, &mut loop_env);

                if let Some(s) = step {
                    self.analyze_expr(s, &mut loop_env);
                }

                env.merge(&loop_env);
                if let Some(fact) = induct_fact {
                    let cur = env.get_interval(&fact.counter_var);
                    let lb = fact.lower_bound as i64;
                    if cur.min < lb {
                        env.set_interval(&fact.counter_var, Interval::new(lb, cur.max.max(lb)));
                    }
                }
                false
            }
            Stmt::Switch { expr, body, .. } => {
                self.analyze_expr(expr, env);
                self.analyze_stmt(body, env);
                false
            }
            Stmt::Return(Some(expr), _) => {
                self.analyze_expr(expr, env);
                true
            }
            Stmt::Return(None, _)
            | Stmt::Break(_)
            | Stmt::Continue(_)
            | Stmt::Goto(_, _) => true,
            _ => false,
        }
    }

    fn analyze_var_decl(&mut self, decl: &VarDecl, env: &mut Env) {
        if let Type::Array(_, opt_sz) = &decl.ty {
            if let Some(sz) = opt_sz {
                env.set_pointer(&decl.name, PtrState::StackBuffer { extent: *sz });
            } else {
                env.set_pointer(&decl.name, PtrState::Unknown);
            }
        } else if matches!(decl.ty, Type::Struct(_)) {
            let region_id = env.alloc_region();
            env.set_pointer(
                &decl.name,
                PtrState::Allocated {
                    region_id,
                    extent: None,
                },
            );
            env.set_pointer_offset(&decl.name, Interval::point(0));
        } else if decl.ty.is_pointer() {
            env.set_pointer(&decl.name, PtrState::Unknown);
        } else if is_unsigned_int(&decl.ty) {
            env.unsigned_vars.insert(decl.name.clone());
            env.set_interval(&decl.name, Interval::new(0, INTERVAL_MAX));
        } else {
            env.set_interval(&decl.name, Interval::unknown());
        }

        if let Some(init) = &decl.init {
            self.analyze_expr(init, env);
            self.propagate_assignment(&decl.name, init, env);
        }
    }

    fn propagate_assignment(&mut self, target: &str, rhs: &Expr, env: &mut Env) {
        match rhs {
            Expr::NullLit(_) => {
                env.set_pointer(target, PtrState::Null);
                env.set_pointer_offset(target, Interval::point(0));
            }
            Expr::IntLit(0, _) => {
                env.set_interval(target, Interval::point(0));
                env.set_pointer(target, PtrState::Null);
                env.set_pointer_offset(target, Interval::point(0));
            }
            Expr::IntLit(n, _) => {
                env.set_interval(target, Interval::point(*n));
            }
            Expr::Ident(src, _) => {
                let iv = env.get_interval(src);
                env.set_interval(target, iv);
                let pt = env.get_pointer(src);
                env.set_pointer(target, pt);
                let off = env.get_pointer_offset(src);
                env.set_pointer_offset(target, off);
            }
            Expr::Call { callee, args, .. } => {
                if let Expr::Ident(name, _) = callee.as_ref() {
                    if is_alloc_fn(name) {
                        let region_id = env.alloc_region();
                        let extent = self.alloc_extent_for(name, args, env);
                        env.set_pointer(
                            target,
                            PtrState::Allocated {
                                region_id,
                                extent,
                            },
                        );
                        env.set_pointer_offset(target, Interval::point(0));
                        return;
                    }
                    if let Some(summary) = self.summaries.summaries.get(name).cloned() {
                        if summary.returns_alloc_extent.is_some()
                            || summary.returns_alloc_param.is_some()
                        {
                            let param_ext = summary.returns_alloc_param.and_then(|pi| {
                                args.get(pi).and_then(|arg| {
                                    let iv = self.eval_expr_interval(arg, env);
                                    if iv.is_constant() && iv.min > 0 {
                                        Some(iv.min as usize)
                                    } else {
                                        None
                                    }
                                })
                            });
                            let extent = summary.returns_alloc_extent.flatten().or(param_ext);
                            let region_id = env.alloc_region();
                            env.set_pointer(
                                target,
                                PtrState::Allocated {
                                    region_id,
                                    extent,
                                },
                            );
                            env.set_pointer_offset(target, Interval::point(0));
                            return;
                        }
                    }
                }
                let iv = self.eval_expr_interval(rhs, env);
                env.set_interval(target, iv);
                // A call result the model cannot follow replaces the pointer: keeping the old
                // state would attribute `p = f(…); p->f` to the previous object.
                env.set_pointer(target, PtrState::Unknown);
                env.set_pointer_offset(target, Interval::point(0));
            }
            Expr::Cast { expr, .. } => {
                self.propagate_assignment(target, expr, env);
            }
            Expr::Unary {
                op: UnaryOp::AddrOf,
                ..
            } => {
                let (pt, off) = self.eval_ptr_expr(rhs, env);
                env.set_pointer(target, pt);
                env.set_pointer_offset(target, off);
            }
            Expr::Binary {
                op: BinaryOp::Add | BinaryOp::Sub,
                ..
            } => {
                let (pt, off) = self.eval_ptr_expr(rhs, env);
                if !matches!(pt, PtrState::Unknown) {
                    env.set_pointer(target, pt);
                    env.set_pointer_offset(target, off);
                } else {
                    let iv = self.eval_expr_interval(rhs, env);
                    env.set_interval(target, iv);
                    env.set_pointer(target, PtrState::Unknown);
                    env.set_pointer_offset(target, Interval::point(0));
                }
            }
            Expr::Member { .. } => {
                let (pt, off) = self.eval_ptr_expr(rhs, env);
                if !matches!(pt, PtrState::Unknown) {
                    env.set_pointer(target, pt);
                    env.set_pointer_offset(target, off);
                }
                let iv = self.eval_expr_interval(rhs, env);
                env.set_interval(target, iv);
            }
            Expr::InitList(_, _) => {}
            Expr::Ternary { .. } => {
                let (pt, off) = self.eval_ptr_expr(rhs, env);
                if !matches!(pt, PtrState::Unknown) {
                    env.set_pointer(target, pt);
                    env.set_pointer_offset(target, off);
                } else {
                    let iv = self.eval_expr_interval(rhs, env);
                    env.set_interval(target, iv);
                    env.set_pointer(target, PtrState::Unknown);
                    env.set_pointer_offset(target, Interval::point(0));
                }
            }
            _ => {
                let iv = self.eval_expr_interval(rhs, env);
                env.set_interval(target, iv);
                // A value the model cannot follow (call result without a summary, computed
                // expression, …): the previous pointer state of the target is stale and must not
                // survive, otherwise a later `p->f` is attributed to the old allocation.
                env.set_pointer(target, PtrState::Unknown);
                env.set_pointer_offset(target, Interval::point(0));
            }
        }
    }

    fn alloc_extent_for(&self, name: &str, args: &[Expr], env: &Env) -> Option<usize> {
        if name == "realloc" {
            self.extract_malloc_extent(&args[1..], env)
        } else {
            self.extract_malloc_extent(args, env)
        }
    }

    fn extract_malloc_extent(&self, args: &[Expr], env: &Env) -> Option<usize> {
        let arg0 = args.first()?;
        match arg0 {
            Expr::IntLit(n, _) => {
                if *n > 0 {
                    Some(*n as usize)
                } else {
                    None
                }
            }
            Expr::Binary {
                op: BinaryOp::Mul,
                lhs,
                rhs,
                ..
            } => {
                let l = self.eval_expr_interval(lhs, env);
                let r = self.eval_expr_interval(rhs, env);
                if l.is_constant() && l.min > 0 {
                    Some(l.min as usize)
                } else if r.is_constant() && r.min > 0 {
                    Some(r.min as usize)
                } else {
                    None
                }
            }
            _ => None,
        }
    }

    fn analyze_expr(&mut self, expr: &Expr, env: &mut Env) {
        match expr {
            Expr::Assign {
                op: AssignOp::Assign,
                lhs,
                rhs,
                ..
            } => {
                self.analyze_expr(rhs, env);
                if let Expr::Ident(target, _) = lhs.as_ref() {
                    self.propagate_assignment(target, rhs, env);
                } else if let Expr::Member { base, field, .. } = lhs.as_ref() {
                    self.analyze_expr(lhs, env);
                    self.write_member_field(base, field, rhs, env);
                } else {
                    self.analyze_expr(lhs, env);
                }
            }
            Expr::Assign {
                op,
                lhs,
                rhs,
                line,
            } => {
                self.analyze_expr(lhs, env);
                self.analyze_expr(rhs, env);
                if *op == AssignOp::DivAssign || *op == AssignOp::RemAssign {
                    self.check_div_by_zero(rhs, env, *line, expr_is_float(rhs));
                } else if (*op == AssignOp::AddAssign || *op == AssignOp::SubAssign)
                    && matches!(lhs.as_ref(), Expr::Ident(_, _))
                {
                    if let Expr::Ident(target, _) = lhs.as_ref() {
                        if !matches!(env.get_pointer(target), PtrState::Unknown) {
                            let step = self.eval_expr_interval(rhs, env);
                            let cur = env.get_pointer_offset(target);
                            let next = if *op == AssignOp::AddAssign {
                                cur.add(&step)
                            } else {
                                cur.sub(&step)
                            };
                            env.set_pointer_offset(target, next);
                        }
                    }
                }
            }
            Expr::Binary {
                op,
                lhs,
                rhs,
                line,
            } => {
                if matches!(op, BinaryOp::And | BinaryOp::Or) {
                    // Short-circuit: the right operand only runs under the left operand's outcome,
                    // so `p != NULL && p->f` and `k < 1 || store[--k]` are narrowed first.
                    self.analyze_expr(lhs, env);
                    let mut narrowed = env.clone();
                    self.refine_cond(lhs, &mut narrowed, matches!(op, BinaryOp::And));
                    self.analyze_expr(rhs, &mut narrowed);
                    return;
                }
                self.analyze_expr(lhs, env);
                self.analyze_expr(rhs, env);

                match op {
                    BinaryOp::Div | BinaryOp::Rem => {
                        self.check_div_by_zero(
                            rhs,
                            env,
                            *line,
                            *op == BinaryOp::Div && (expr_is_float(lhs) || expr_is_float(rhs)),
                        );
                    }
                    BinaryOp::Add | BinaryOp::Sub | BinaryOp::Mul => {
                        self.check_signed_overflow(lhs, rhs, *op, env, *line);
                    }
                    _ => {}
                }
            }
            Expr::Unary {
                op: UnaryOp::Deref,
                expr: inner,
                line,
            } => {
                self.analyze_expr(inner, env);
                self.check_deref(inner, env, *line);
            }
            Expr::Member {
                base,
                is_arrow: true,
                line,
                ..
            } => {
                self.analyze_expr(base, env);
                self.check_deref(base, env, *line);
            }
            Expr::Index {
                base,
                index,
                line,
            } => {
                self.analyze_expr(base, env);
                self.analyze_expr(index, env);
                self.check_array_access(base, index, env, *line);
            }
            Expr::Call {
                callee,
                args,
                line,
            } => {
                self.analyze_expr(callee, env);
                for a in args {
                    self.analyze_expr(a, env);
                }
                if let Expr::Ident(name, _) = callee.as_ref() {
                    if name == "free" {
                        if let Some(arg) = args.first() {
                            self.check_free(arg, env, *line);
                        }
                    } else {
                        self.apply_call_heap_effects(name, args, env, *line);
                    }
                }
            }
            Expr::Cast { expr: inner, .. } => {
                self.analyze_expr(inner, env);
            }
            Expr::Ternary {
                cond,
                then_expr,
                else_expr,
                ..
            } => {
                self.analyze_expr(cond, env);
                // `c ? 0 : x / c` guards the else branch with the negation of `c`.
                let mut then_env = env.clone();
                let mut else_env = env.clone();
                self.refine_cond(cond, &mut then_env, true);
                self.refine_cond(cond, &mut else_env, false);
                self.analyze_expr(then_expr, &mut then_env);
                self.analyze_expr(else_expr, &mut else_env);
                env.merge(&then_env);
                env.merge(&else_env);
            }
            _ => {}
        }
    }

    fn write_member_field(&self, base: &Expr, field: &str, rhs: &Expr, env: &mut Env) {
        let (base_st, _) = self.eval_ptr_expr(base, env);
        let rids = env.region_ids(&base_st);
        if rids.is_empty() {
            return;
        }
        let is_strong = rids.len() == 1;
        let rhs_iv = self.eval_expr_interval(rhs, env);

        let rhs_ptr = match rhs {
            Expr::Call { callee, args, .. } => {
                if let Expr::Ident(name, _) = callee.as_ref() {
                    if is_alloc_fn(name) {
                        let region_id = env.alloc_region();
                        let extent = self.alloc_extent_for(name, args, env);
                        PtrState::Allocated { region_id, extent }
                    } else {
                        PtrState::Unknown
                    }
                } else {
                    PtrState::Unknown
                }
            }
            _ => self.eval_ptr_expr(rhs, env).0,
        };

        for rid in rids {
            let key = (rid, field.to_string());
            if is_strong {
                env.field_intervals.insert(key.clone(), rhs_iv.clone());
                if !matches!(rhs_ptr, PtrState::Unknown) {
                    env.field_pointers.insert(key, rhs_ptr.clone());
                } else {
                    env.field_pointers.remove(&key);
                }
            } else {
                let merged_iv = env
                    .field_intervals
                    .get(&key)
                    .map(|old| old.union(&rhs_iv))
                    .unwrap_or_else(|| rhs_iv.clone());
                env.field_intervals.insert(key.clone(), merged_iv);
                if !matches!(rhs_ptr, PtrState::Unknown) {
                    let merged_ptr = env
                        .field_pointers
                        .get(&key)
                        .map(|old| PtrState::join(old, &rhs_ptr))
                        .unwrap_or_else(|| rhs_ptr.clone());
                    env.field_pointers.insert(key, merged_ptr);
                }
            }
        }
    }

    /// Pointer value of a ternary branch: the literal `0` is a null pointer constant here.
    fn eval_ptr_branch_value(&self, expr: &Expr, env: &Env) -> (PtrState, Interval) {
        match expr {
            Expr::IntLit(0, _) => (PtrState::Null, Interval::point(0)),
            Expr::Cast { expr: inner, .. } => self.eval_ptr_branch_value(inner, env),
            other => self.eval_ptr_expr(other, env),
        }
    }

    fn eval_ptr_expr(&self, expr: &Expr, env: &Env) -> (PtrState, Interval) {
        match expr {
            Expr::Ident(name, _) => (env.get_pointer(name), env.get_pointer_offset(name)),
            Expr::NullLit(_) => (PtrState::Null, Interval::point(0)),
            Expr::Cast { expr, .. } => self.eval_ptr_expr(expr, env),
            Expr::Ternary {
                cond,
                then_expr,
                else_expr,
                ..
            } => {
                let mut then_env = env.clone();
                let mut else_env = env.clone();
                self.refine_cond(cond, &mut then_env, true);
                self.refine_cond(cond, &mut else_env, false);
                let (tst, toff) = self.eval_ptr_branch_value(then_expr, &then_env);
                let (est, eoff) = self.eval_ptr_branch_value(else_expr, &else_env);
                if matches!(tst, PtrState::Unknown) || matches!(est, PtrState::Unknown) {
                    return (PtrState::Unknown, Interval::point(0));
                }
                (PtrState::join(&tst, &est), toff.union(&eoff))
            }
            Expr::Member { base, field, .. } => {
                let (base_st, _) = self.eval_ptr_expr(base, env);
                let rids = env.region_ids(&base_st);
                if rids.is_empty() {
                    return (PtrState::Unknown, Interval::point(0));
                }
                let mut joined: Option<PtrState> = None;
                for rid in rids {
                    if let Some(st) = env.field_pointers.get(&(rid, field.clone())) {
                        joined = Some(match joined {
                            Some(cur) => PtrState::join(&cur, st),
                            None => st.clone(),
                        });
                    } else {
                        return (PtrState::Unknown, Interval::point(0));
                    }
                }
                (
                    joined.unwrap_or(PtrState::Unknown),
                    Interval::point(0),
                )
            }
            Expr::Unary {
                op: UnaryOp::AddrOf,
                expr: inner,
                ..
            } => {
                if let Expr::Ident(name, _) = inner.as_ref() {
                    let st = env.get_pointer(name);
                    if !matches!(st, PtrState::Unknown | PtrState::Null) {
                        return (st, env.get_pointer_offset(name));
                    }
                } else if let Expr::Index { base, index, .. } = inner.as_ref() {
                    let (st, base_off) = self.eval_ptr_expr(base, env);
                    let idx_iv = self.eval_expr_interval(index, env);
                    if !matches!(st, PtrState::Unknown) {
                        return (st, base_off.add(&idx_iv));
                    }
                }
                (PtrState::NonNull, Interval::point(0))
            }
            Expr::Binary {
                op: BinaryOp::Add,
                lhs,
                rhs,
                ..
            } => {
                let (lst, loff) = self.eval_ptr_expr(lhs, env);
                if !matches!(lst, PtrState::Unknown) {
                    let roff = self.eval_expr_interval(rhs, env);
                    return (lst, loff.add(&roff));
                }
                let (rst, roff) = self.eval_ptr_expr(rhs, env);
                if !matches!(rst, PtrState::Unknown) {
                    let loff = self.eval_expr_interval(lhs, env);
                    return (rst, roff.add(&loff));
                }
                (PtrState::Unknown, Interval::point(0))
            }
            Expr::Binary {
                op: BinaryOp::Sub,
                lhs,
                rhs,
                ..
            } => {
                let (lst, loff) = self.eval_ptr_expr(lhs, env);
                if !matches!(lst, PtrState::Unknown) {
                    let roff = self.eval_expr_interval(rhs, env);
                    return (lst, loff.sub(&roff));
                }
                (PtrState::Unknown, Interval::point(0))
            }
            _ => (PtrState::Unknown, Interval::point(0)),
        }
    }

    fn check_deref(&mut self, ptr_expr: &Expr, env: &Env, line: usize) {
        let (st, off) = self.eval_ptr_expr(ptr_expr, env);

        // 1. Check c-null-deref
        self.obligations_total += 1;
        if env.is_state_definitely_null(&st) {
            self.findings.push(Finding {
                file: self.file_path.clone(),
                line,
                class: "c-null-deref".into(),
                verdict: "proved-defect".into(),
                message: "Null pointer dereference: pointer is NULL".into(),
            });
        } else if env.is_state_maybe_null(&st) {
            self.findings.push(Finding {
                file: self.file_path.clone(),
                line,
                class: "c-null-deref".into(),
                verdict: "possible-defect".into(),
                message: "Possible null pointer dereference: pointer may be NULL on some paths"
                    .into(),
            });
        } else {
            self.obligations_proved_safe += 1;
        }

        // 2. Check c-use-after-free (region-aware for aliases and pointer arithmetic)
        self.obligations_total += 1;
        if env.is_state_freed(&st) {
            self.findings.push(Finding {
                file: self.file_path.clone(),
                line,
                class: "c-use-after-free".into(),
                verdict: "proved-defect".into(),
                message: "Use after free: pointer dereferenced after region was freed".into(),
            });
        } else {
            self.obligations_proved_safe += 1;
        }

        // 3. Check spatial bounds when dereferencing an offset pointer (e.g. *(p + k))
        if off != Interval::point(0) {
            if let Some(ext) = env.state_extent(&st) {
                self.obligations_total += 1;
                if off.min < 0 || off.max >= ext as i64 {
                    self.findings.push(Finding {
                        file: self.file_path.clone(),
                        line,
                        class: "c-buffer-overflow".into(),
                        verdict: "proved-defect".into(),
                        message: format!(
                            "Pointer arithmetic dereference out of bounds: offset [{}, {}] outside [0, {})",
                            off.min, off.max, ext
                        ),
                    });
                } else {
                    self.obligations_proved_safe += 1;
                }
            }
        }
    }

    fn check_free(&mut self, ptr_expr: &Expr, env: &mut Env, line: usize) {
        self.obligations_total += 1;
        let (st, _) = self.eval_ptr_expr(ptr_expr, env);
        if env.is_state_freed(&st) {
            self.findings.push(Finding {
                file: self.file_path.clone(),
                line,
                class: "c-double-free".into(),
                verdict: "proved-defect".into(),
                message: "Double free: memory region was already freed".into(),
            });
        } else {
            self.obligations_proved_safe += 1;
            if let Expr::Ident(name, _) = ptr_expr {
                env.free_pointer(name);
            } else {
                for rid in env.region_ids(&st) {
                    if !env.freed_regions.contains(&rid) {
                        env.freed_regions.push(rid);
                    }
                }
            }
        }
    }

    fn check_array_access(&mut self, base: &Expr, index: &Expr, env: &Env, line: usize) {
        let (base_st, base_off) = self.eval_ptr_expr(base, env);

        // Also check null and temporal safety if base is a pointer (region-aware)
        if env.is_state_definitely_null(&base_st) {
            self.obligations_total += 1;
            self.findings.push(Finding {
                file: self.file_path.clone(),
                line,
                class: "c-null-deref".into(),
                verdict: "proved-defect".into(),
                message: "Null pointer indexed: base pointer is NULL".into(),
            });
        } else if env.is_state_freed(&base_st) {
            self.obligations_total += 1;
            self.findings.push(Finding {
                file: self.file_path.clone(),
                line,
                class: "c-use-after-free".into(),
                verdict: "proved-defect".into(),
                message: "Use after free: pointer indexed after region was freed".into(),
            });
        }

        // Check c-buffer-overflow (Spatial bounds)
        let raw_idx_iv = self.eval_expr_interval(index, env);
        let idx_iv = base_off.add(&raw_idx_iv);

        // An index the analyzer cannot bound (`a[n - 1]` with `n` from a parameter) is not
        // evidence of an underflow: the previous report claimed the placeholder bound
        // -1000000000 was the index. Without a bound there is nothing to prove or to disprove,
        // so no obligation is created at all.
        if idx_iv.is_unknown() {
            return;
        }
        self.obligations_total += 1;

        // Find buffer extent
        let mut extent = env.state_extent(&base_st);
        if extent.is_none() {
            if let Expr::StringLit(s, _) = base {
                extent = Some(s.len() + 1);
            }
        }

        if let Some(ext) = extent {
            if base_off.is_constant() && idx_iv.min_known() && idx_iv.max_known() {
                if let Some((raw_vir, vars)) = expr_to_vir_and_vars(index) {
                    let idx_vir = if base_off.min == 0 {
                        raw_vir
                    } else {
                        VirExpr::Binary(
                            VirBinaryOp::Add,
                            Box::new(raw_vir),
                            Box::new(VirExpr::ConstInt(base_off.min as i128, 64)),
                        )
                    };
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
                    let violation =
                        VirExpr::Binary(VirBinaryOp::Or, Box::new(lt_zero), Box::new(ge_ext));
                    if let Some(verdict) = self.verify_with_vir_smt(env, &violation, &vars) {
                        match verdict {
                            SolverVerdict::Pass => {
                                self.obligations_proved_safe += 1;
                                return;
                            }
                            SolverVerdict::Fail { model } => {
                                let witness = format_z3_witness(&vars, &model);
                                let msg = if idx_iv.min < 0 {
                                    format!(
                                        "Buffer underflow: index can be {} (negative offset) [Z3 witness: {}]",
                                        idx_iv.min, witness
                                    )
                                } else {
                                    format!(
                                        "Buffer overflow: index {} exceeds bound {} [Z3 witness: {}]",
                                        idx_iv.max, ext, witness
                                    )
                                };
                                self.findings.push(Finding {
                                    file: self.file_path.clone(),
                                    line,
                                    class: "c-buffer-overflow".into(),
                                    verdict: "proved-defect".into(),
                                    message: msg,
                                });
                                return;
                            }
                            SolverVerdict::Warn { .. } => {}
                        }
                    }
                }
            }

            if idx_iv.min < 0 && idx_iv.min_known() {
                // Negative index
                let verdict = if idx_iv.is_constant() {
                    "proved-defect"
                } else {
                    "possible-defect"
                };
                self.findings.push(Finding {
                    file: self.file_path.clone(),
                    line,
                    class: "c-buffer-overflow".into(),
                    verdict: verdict.into(),
                    message: format!(
                        "Buffer underflow: index can be {} (negative offset)",
                        idx_iv.min
                    ),
                });
            } else if idx_iv.max >= ext as i64 && idx_iv.max_known() {
                // Buffer overflow
                let verdict = if idx_iv.is_constant() {
                    "proved-defect"
                } else {
                    "possible-defect"
                };
                self.findings.push(Finding {
                    file: self.file_path.clone(),
                    line,
                    class: "c-buffer-overflow".into(),
                    verdict: verdict.into(),
                    message: format!(
                        "Buffer overflow: index {} exceeds bound {}",
                        idx_iv.max, ext
                    ),
                });
            } else if idx_iv.min_known() && idx_iv.max_known() {
                self.obligations_proved_safe += 1;
            } else {
                // One side is still the placeholder: neither proved nor claimed.
                self.obligations_total -= 1;
            }
        } else {
            // Extent unknown: check if index can be negative
            if idx_iv.min < 0 && idx_iv.min_known() {
                self.findings.push(Finding {
                    file: self.file_path.clone(),
                    line,
                    class: "c-buffer-overflow".into(),
                    verdict: "possible-defect".into(),
                    message: format!(
                        "Potential buffer underflow: index {} is negative",
                        idx_iv.min
                    ),
                });
            } else {
                // Extent is unknown: we cannot prove the upper bound `index < extent`.
                self.obligations_total -= 1;
            }
        }
    }

    fn check_div_by_zero(&mut self, divisor: &Expr, env: &Env, line: usize, float_ctx: bool) {
        self.obligations_total += 1;
        if float_ctx {
            // IEEE-754 division by zero yields inf/nan, it does not trap: not a C defect.
            self.obligations_proved_safe += 1;
            return;
        }
        if let Expr::Ident(name, _) = divisor {
            if env.non_zero.contains(name) {
                self.obligations_proved_safe += 1;
                return;
            }
        }
        let iv = self.eval_expr_interval(divisor, env);

        if let Some((div_vir, vars)) = expr_to_vir_and_vars(divisor) {
            let violation = VirExpr::Binary(
                VirBinaryOp::Eq,
                Box::new(div_vir),
                Box::new(VirExpr::ConstInt(0, 64)),
            );
            if let Some(verdict) = self.verify_with_vir_smt(env, &violation, &vars) {
                match verdict {
                    SolverVerdict::Pass => {
                        self.obligations_proved_safe += 1;
                        return;
                    }
                    SolverVerdict::Fail { model } => {
                        let witness = format_z3_witness(&vars, &model);
                        self.findings.push(Finding {
                            file: self.file_path.clone(),
                            line,
                            class: "c-div-by-zero".into(),
                            verdict: "proved-defect".into(),
                            message: if iv.is_unknown() {
                                format!(
                                    "Division by zero: divisor is not provably non-zero [Z3 witness: {}]",
                                    witness
                                )
                            } else {
                                format!(
                                    "Division by zero: divisor range [{}, {}] includes 0 [Z3 witness: {}]",
                                    iv.min, iv.max, witness
                                )
                            },
                        });
                        return;
                    }
                    SolverVerdict::Warn { .. } => {}
                }
            }
        }

        if iv.is_constant() && iv.min == 0 {
            self.findings.push(Finding {
                file: self.file_path.clone(),
                line,
                class: "c-div-by-zero".into(),
                verdict: "proved-defect".into(),
                message: "Division by zero: divisor is 0".into(),
            });
        } else if iv.is_strictly_positive() || iv.is_strictly_negative() {
            self.obligations_proved_safe += 1;
        } else if iv.contains_zero() {
            // Guarded or potential
            self.findings.push(Finding {
                file: self.file_path.clone(),
                line,
                class: "c-div-by-zero".into(),
                verdict: "possible-defect".into(),
                message: if iv.is_unknown() {
                    "Potential division by zero: divisor is not provably non-zero".to_string()
                } else {
                    format!(
                        "Potential division by zero: divisor range [{}, {}] includes 0",
                        iv.min, iv.max
                    )
                },
            });
        } else {
            self.obligations_proved_safe += 1;
        }
    }

    fn expr_is_unsigned(expr: &Expr, env: &Env) -> bool {
        match expr {
            Expr::Ident(name, _) => {
                env.unsigned_vars.contains(name)
                    || matches!(
                        name.as_str(),
                        "UINT_MAX"
                            | "UINT32_MAX"
                            | "UINT64_MAX"
                            | "ULONG_MAX"
                            | "SIZE_MAX"
                            | "USHRT_MAX"
                            | "UCHAR_MAX"
                    )
            }
            Expr::Cast { target_type, .. } => is_unsigned_int(target_type),
            Expr::Binary { lhs, rhs, .. } => {
                Self::expr_is_unsigned(lhs, env) || Self::expr_is_unsigned(rhs, env)
            }
            _ => false,
        }
    }

    fn check_signed_overflow(
        &mut self,
        lhs: &Expr,
        rhs: &Expr,
        op: BinaryOp,
        env: &Env,
        line: usize,
    ) {
        self.obligations_total += 1;
        if Self::expr_is_unsigned(lhs, env) || Self::expr_is_unsigned(rhs, env) {
            self.obligations_proved_safe += 1;
            return;
        }
        let l_iv = self.eval_expr_interval(lhs, env);
        let r_iv = self.eval_expr_interval(rhs, env);

        if l_iv.is_constant() && r_iv.is_constant() {
            let l = l_iv.min;
            let r = r_iv.min;
            // Constants outside 32-bit signed range (e.g. UINT_MAX or 64-bit INT64_MAX)
            // have wider/unsigned C types and must not be checked against i32 bounds.
            if l > INT32_MAX || l < INT32_MIN || r > INT32_MAX || r < INT32_MIN {
                self.obligations_proved_safe += 1;
                return;
            }
            let overflow = match op {
                BinaryOp::Add => {
                    let (res, ov) = (l as i32).overflowing_add(r as i32);
                    let _ = res;
                    ov || (l + r > INT32_MAX || l + r < INT32_MIN)
                }
                BinaryOp::Sub => {
                    let (res, ov) = (l as i32).overflowing_sub(r as i32);
                    let _ = res;
                    ov || (l - r > INT32_MAX || l - r < INT32_MIN)
                }
                BinaryOp::Mul => {
                    let (res, ov) = (l as i32).overflowing_mul(r as i32);
                    let _ = res;
                    ov || (l * r > INT32_MAX || l * r < INT32_MIN)
                }
                _ => false,
            };

            if overflow {
                self.findings.push(Finding {
                    file: self.file_path.clone(),
                    line,
                    class: "c-signed-overflow".into(),
                    verdict: "proved-defect".into(),
                    message: format!(
                        "Signed integer overflow: {} {:?} {} exceeds 32-bit signed range",
                        l, op, r
                    ),
                });
                return;
            }
        }

        self.obligations_proved_safe += 1;
    }

    fn eval_expr_interval(&self, expr: &Expr, env: &Env) -> Interval {
        match expr {
            Expr::IntLit(n, _) => Interval::point(*n),
            // Intervals are integral, so a float literal is recorded by its sign: that is
            // enough to decide `x / 5.0` (never zero) and `x / 0.0` (always zero) instead of
            // treating the literal as an unconstrained value.
            Expr::FloatLit(v, _) => {
                if *v == 0.0 {
                    Interval::point(0)
                } else if v.is_nan() {
                    Interval::unknown()
                } else if *v > 0.0 {
                    Interval::new(1, INTERVAL_MAX)
                } else {
                    Interval::new(-INTERVAL_MAX, -1)
                }
            }
            // `n++` yields the value of `n`, `++n` one more (and the decrements one less), so
            // the operand's interval is the expression's interval.
            Expr::Unary {
                op: UnaryOp::PostInc | UnaryOp::PostDec,
                expr: inner,
                ..
            } => self.eval_expr_interval(inner, env),
            Expr::Unary {
                op: UnaryOp::PreInc,
                expr: inner,
                ..
            } => self
                .eval_expr_interval(inner, env)
                .add(&Interval::point(1)),
            Expr::Unary {
                op: UnaryOp::PreDec,
                expr: inner,
                ..
            } => self
                .eval_expr_interval(inner, env)
                .sub(&Interval::point(1)),
            Expr::BoolLit(b, _) => Interval::point(if *b { 1 } else { 0 }),
            Expr::NullLit(_) => Interval::point(0),
            Expr::Ident(name, _) => {
                let iv = env.get_interval(name);
                if env.unsigned_vars.contains(name) {
                    let lo = iv.min.max(0);
                    return Interval::new(lo, iv.max.max(lo));
                }
                if !env.intervals.contains_key(name) {
                    if let Some(v) = self.int_macros.get(name) {
                        return Interval::point(*v);
                    }
                    // ISO C guarantees these standard macros are positive: `<stdlib.h>`
                    // `RAND_MAX` is at least 32767, `<time.h>` `CLOCKS_PER_SEC` is the number
                    // of clock ticks per second.
                    match name.as_str() {
                        "CLOCKS_PER_SEC" => return Interval::new(1, INTERVAL_MAX),
                        "RAND_MAX" => return Interval::new(32767, INTERVAL_MAX),
                        _ => {}
                    }
                }
                iv
            }
            Expr::Member { base, field, .. } => {
                let (base_st, _) = self.eval_ptr_expr(base, env);
                let rids = env.region_ids(&base_st);
                if rids.is_empty() {
                    return Interval::unknown();
                }
                let mut acc: Option<Interval> = None;
                for rid in rids {
                    if let Some(iv) = env.field_intervals.get(&(rid, field.clone())) {
                        acc = Some(match acc {
                            Some(cur) => cur.union(iv),
                            None => iv.clone(),
                        });
                    } else {
                        return Interval::unknown();
                    }
                }
                acc.unwrap_or_else(Interval::unknown)
            }
            Expr::Binary { op, lhs, rhs, .. } => {
                let l = self.eval_expr_interval(lhs, env);
                let r = self.eval_expr_interval(rhs, env);
                // An operand whose bounds are still placeholders makes the result placeholder too:
                // `x / 4` or `x - 1` on an unbounded `x` must not turn into the "measured" bound
                // -250000000. (`%` and `&` stay useful: they bound the result by the right operand.)
                if (l.is_unknown() || r.is_unknown())
                    && matches!(
                        op,
                        BinaryOp::Add | BinaryOp::Sub | BinaryOp::Mul | BinaryOp::Div | BinaryOp::Shl | BinaryOp::Shr
                    )
                {
                    return Interval::unknown();
                }
                match op {
                    BinaryOp::Add => l.add(&r),
                    BinaryOp::Sub => l.sub(&r),
                    BinaryOp::Mul => l.mul(&r),
                    BinaryOp::Div => {
                        if !r.contains_zero() && r.is_constant() {
                            Interval::new(l.min / r.min, l.max / r.min)
                        } else {
                            Interval::unknown()
                        }
                    }
                    BinaryOp::Rem => {
                        if r.min > 0 && r.max < INTERVAL_MAX {
                            if l.min >= 0 {
                                Interval::new(0, r.max.saturating_sub(1))
                            } else {
                                let b = r.max.saturating_sub(1);
                                Interval::new(-b, b)
                            }
                        } else {
                            Interval::unknown()
                        }
                    }
                    BinaryOp::BitAnd => {
                        if r.min >= 0 && r.max < INTERVAL_MAX {
                            Interval::new(0, r.max)
                        } else if l.min >= 0 && l.max < INTERVAL_MAX {
                            Interval::new(0, l.max)
                        } else {
                            Interval::unknown()
                        }
                    }
                    BinaryOp::Shr => {
                        if l.min >= 0 && r.min >= 0 && r.max < 63 {
                            Interval::new(l.min >> r.max, l.max >> r.min)
                        } else {
                            Interval::unknown()
                        }
                    }
                    _ => Interval::unknown(),
                }
            }
            Expr::Unary {
                op: UnaryOp::Minus,
                expr: inner,
                ..
            } => {
                let iv = self.eval_expr_interval(inner, env);
                Interval::new(-iv.max, -iv.min)
            }
            Expr::Unary {
                op: UnaryOp::Sizeof,
                expr: inner,
                ..
            } => {
                if let Expr::Ident(name, _) = inner.as_ref() {
                    if let Some(ext) = env.state_extent(&env.get_pointer(name)) {
                        return Interval::new(ext as i64, INTERVAL_MAX);
                    }
                }
                Interval::new(1, INTERVAL_MAX)
            }
            Expr::SizeofType(..) => Interval::new(1, INTERVAL_MAX),
            Expr::Cast { expr: inner, .. } => self.eval_expr_interval(inner, env),
            Expr::Call { callee, .. } => {
                if let Expr::Ident(fname, _) = callee.as_ref() {
                    if matches!(
                        fname.as_str(),
                        "strlen" | "strnlen" | "wcslen" | "abs" | "labs" | "llabs" | "rand"
                    ) {
                        return Interval::new(0, INTERVAL_MAX);
                    }
                    if matches!(
                        fname.as_str(),
                        "isalpha" | "isdigit" | "isalnum" | "isspace" | "isupper" | "islower"
                    ) {
                        return Interval::new(0, 1);
                    }
                    if let Some(summary) = self.summaries.get(fname) {
                        if let Some(iv) = summary.return_interval {
                            return Interval::new(iv.min as i64, iv.max as i64);
                        }
                    }
                }
                Interval::unknown()
            }
            _ => Interval::unknown(),
        }
    }

    /// Extract a monotonic loop descriptor for `for (init; cond; step)` (`C1`).
    fn extract_c_loop_descriptor<'a>(
        &self,
        cond: &'a Expr,
        step: &'a Expr,
        env: &Env,
    ) -> Option<(crate::vir::induct::LoopDescriptor, crate::vir::induct::LoopGuardOp, Option<&'a Expr>)> {
        use crate::vir::induct::{LoopDescriptor, LoopGuardOp};

        let (step_var, step_val): (String, i128) = match step {
            Expr::Unary { op: UnaryOp::PreInc | UnaryOp::PostInc, expr, .. } => {
                if let Expr::Ident(n, _) = expr.as_ref() { (n.clone(), 1) } else { return None; }
            }
            Expr::Unary { op: UnaryOp::PreDec | UnaryOp::PostDec, expr, .. } => {
                if let Expr::Ident(n, _) = expr.as_ref() { (n.clone(), -1) } else { return None; }
            }
            Expr::Assign { op: AssignOp::AddAssign, lhs, rhs, .. } => {
                if let Expr::Ident(n, _) = lhs.as_ref() {
                    let iv = self.eval_expr_interval(rhs, env);
                    if iv.min > 0 && iv.max < INTERVAL_MAX { (n.clone(), iv.min as i128) } else { return None; }
                } else { return None; }
            }
            Expr::Assign { op: AssignOp::SubAssign, lhs, rhs, .. } => {
                if let Expr::Ident(n, _) = lhs.as_ref() {
                    let iv = self.eval_expr_interval(rhs, env);
                    if iv.min > 0 && iv.max < INTERVAL_MAX { (n.clone(), -(iv.min as i128)) } else { return None; }
                } else { return None; }
            }
            _ => return None,
        };

        let init_iv = env.get_interval(&step_var);
        if init_iv.min <= INTERVAL_MIN {
            return None;
        }

        let (guard_op, ub_expr): (LoopGuardOp, &'a Expr) = match cond {
            Expr::Binary { op, lhs, rhs, .. } => {
                if matches!(lhs.as_ref(), Expr::Ident(n, _) if n == &step_var) {
                    let gop = match op {
                        BinaryOp::Lt => LoopGuardOp::Lt,
                        BinaryOp::Le => LoopGuardOp::Le,
                        BinaryOp::Gt => LoopGuardOp::Gt,
                        BinaryOp::Ge => LoopGuardOp::Ge,
                        _ => return None,
                    };
                    (gop, rhs.as_ref())
                } else if matches!(rhs.as_ref(), Expr::Ident(n, _) if n == &step_var) {
                    let gop = match op {
                        BinaryOp::Gt => LoopGuardOp::Lt,
                        BinaryOp::Ge => LoopGuardOp::Le,
                        BinaryOp::Lt => LoopGuardOp::Gt,
                        BinaryOp::Le => LoopGuardOp::Ge,
                        _ => return None,
                    };
                    (gop, lhs.as_ref())
                } else {
                    return None;
                }
            }
            _ => return None,
        };

        let ub_iv = self.eval_expr_interval(ub_expr, env);
        let upper_bound_const = if ub_iv.is_constant() { Some(ub_iv.max as i128) } else { None };
        let upper_bound_var = if upper_bound_const.is_none() {
            if let Expr::Ident(n, _) = ub_expr { Some(n.clone()) } else { None }
        } else {
            None
        };

        Some((
            LoopDescriptor {
                loop_id: format!("c_for_{step_var}"),
                counter_var: step_var,
                init_val: init_iv.min as i128,
                step_val,
                upper_bound_var,
                upper_bound_const,
            },
            guard_op,
            Some(ub_expr),
        ))
    }

    fn refine_cond(&self, cond: &Expr, env: &mut Env, is_true: bool) {
        match cond {
            Expr::Binary {
                op: BinaryOp::And,
                lhs,
                rhs,
                ..
            } if is_true => {
                self.refine_cond(lhs, env, true);
                self.refine_cond(rhs, env, true);
            }
            Expr::Binary {
                op: BinaryOp::Or,
                lhs,
                rhs,
                ..
            } if !is_true => {
                self.refine_cond(lhs, env, false);
                self.refine_cond(rhs, env, false);
            }
            Expr::Binary {
                op: BinaryOp::Ne,
                lhs,
                rhs,
                ..
            } => {
                if is_true {
                    self.refine_not_equal(lhs, rhs, env);
                } else {
                    self.refine_equal(lhs, rhs, env);
                }
            }
            Expr::Binary {
                op: BinaryOp::Eq,
                lhs,
                rhs,
                ..
            } => {
                if is_true {
                    self.refine_equal(lhs, rhs, env);
                } else {
                    self.refine_not_equal(lhs, rhs, env);
                }
            }
            Expr::Binary {
                op: BinaryOp::Lt,
                lhs,
                rhs,
                ..
            } => {
                if let Expr::Ident(name, _) = lhs.as_ref() {
                    let r = self.eval_expr_interval(rhs, env);
                    let mut cur = env.get_interval(name);
                    if is_true {
                        cur.max = cur.max.min(r.max - 1);
                    } else {
                        cur.min = cur.min.max(r.min);
                    }
                    env.set_interval(name, cur);
                }
            }
            Expr::Binary {
                op: BinaryOp::Le,
                lhs,
                rhs,
                ..
            } => {
                if let Expr::Ident(name, _) = lhs.as_ref() {
                    let r = self.eval_expr_interval(rhs, env);
                    let mut cur = env.get_interval(name);
                    if is_true {
                        cur.max = cur.max.min(r.max);
                    } else {
                        cur.min = cur.min.max(r.min + 1);
                    }
                    env.set_interval(name, cur);
                }
            }
            Expr::Binary {
                op: BinaryOp::Gt,
                lhs,
                rhs,
                ..
            } => {
                if let Expr::Ident(name, _) = lhs.as_ref() {
                    let r = self.eval_expr_interval(rhs, env);
                    let mut cur = env.get_interval(name);
                    if is_true {
                        cur.min = cur.min.max(r.min + 1);
                    } else {
                        cur.max = cur.max.min(r.max);
                    }
                    env.set_interval(name, cur);
                }
            }
            Expr::Binary {
                op: BinaryOp::Ge,
                lhs,
                rhs,
                ..
            } => {
                if let Expr::Ident(name, _) = lhs.as_ref() {
                    let r = self.eval_expr_interval(rhs, env);
                    let mut cur = env.get_interval(name);
                    if is_true {
                        cur.min = cur.min.max(r.min);
                    } else {
                        cur.max = cur.max.min(r.max - 1);
                    }
                    env.set_interval(name, cur);
                }
            }
            Expr::Ident(name, _) => {
                if is_true {
                    env.set_pointer(name, PtrState::NonNull);
                    env.non_zero.insert(name.clone());
                } else {
                    env.set_pointer(name, PtrState::Null);
                    env.set_interval(name, Interval::point(0));
                }
            }
            Expr::Unary {
                op: UnaryOp::Not,
                expr: inner,
                ..
            } => {
                self.refine_cond(inner, env, !is_true);
            }
            Expr::Call { callee, args, .. } if is_true => {
                if let Expr::Ident(fname, _) = callee.as_ref() {
                    if let Some(summary) = self.summaries.get(fname) {
                        for &(param_idx, vir_iv, nz) in &summary.guard_constraints {
                            if let Some(Expr::Ident(arg_name, _)) = args.get(param_idx) {
                                let mut cur = env.get_interval(arg_name);
                                if vir_iv.min > -1_000_000_000 {
                                    cur.min = cur.min.max(vir_iv.min as i64);
                                }
                                if vir_iv.max < 1_000_000_000 {
                                    cur.max = cur.max.min(vir_iv.max as i64);
                                }
                                env.set_interval(arg_name, cur);
                                if nz {
                                    env.non_zero.insert(arg_name.clone());
                                }
                            }
                        }
                    }
                }
            }
            _ => {}
        }
    }

    fn refine_not_equal(&self, lhs: &Expr, rhs: &Expr, env: &mut Env) {
        let ident_name = match (lhs, rhs) {
            (Expr::Ident(name, _), Expr::NullLit(_) | Expr::IntLit(0, _)) => Some(name),
            (Expr::NullLit(_) | Expr::IntLit(0, _), Expr::Ident(name, _)) => Some(name),
            _ => None,
        };
        if let Some(name) = ident_name {
            env.set_pointer(name, PtrState::NonNull);
            env.non_zero.insert(name.to_string());
            let cur = env.get_interval(name);
            if cur.min == 0 {
                env.set_interval(name, Interval::new(1, cur.max));
            } else if cur.max == 0 {
                env.set_interval(name, Interval::new(cur.min, -1));
            }
        }
    }

    fn refine_equal(&self, lhs: &Expr, rhs: &Expr, env: &mut Env) {
        if let Expr::Ident(name, _) = lhs {
            if matches!(rhs, Expr::NullLit(_) | Expr::IntLit(0, _)) {
                env.set_pointer(name, PtrState::Null);
                env.set_interval(name, Interval::point(0));
            } else {
                let r = self.eval_expr_interval(rhs, env);
                env.set_interval(name, r);
            }
        }
    }

    /// Discharges a symbolic C safety obligation using Keller-VIR and Z3 (`QF_LIA`)
    /// whenever at least one referenced variable carries non-trivial path bounds.
    fn verify_with_vir_smt(
        &self,
        env: &Env,
        violation: &VirExpr,
        var_names: &[String],
    ) -> Option<SolverVerdict> {
        if var_names.is_empty() {
            return None;
        }
        let mut assumptions = Vec::new();
        let mut clean_vars = Vec::with_capacity(var_names.len());
        for name in var_names {
            let clean = sanitize_ident(name);
            clean_vars.push(clean.clone());
            let iv = env.get_interval(name);
            let var_expr = VirExpr::Var(clean);
            if env.non_zero.contains(name) {
                assumptions.push(VirExpr::Binary(
                    VirBinaryOp::Ne,
                    Box::new(var_expr.clone()),
                    Box::new(VirExpr::ConstInt(0, 64)),
                ));
            }
            if iv.min > -1_000_000_000 {
                assumptions.push(VirExpr::Binary(
                    VirBinaryOp::Ge,
                    Box::new(var_expr.clone()),
                    Box::new(VirExpr::ConstInt(iv.min as i128, 64)),
                ));
            }
            if iv.max < 1_000_000_000 {
                assumptions.push(VirExpr::Binary(
                    VirBinaryOp::Le,
                    Box::new(var_expr),
                    Box::new(VirExpr::ConstInt(iv.max as i128, 64)),
                ));
            }
        }
        if assumptions.is_empty() && !vir_uses_bitwise(violation) {
            return None;
        }
        Some(crate::vir::obligations::discharge_vir_obligation(
            &assumptions,
            violation,
            &clean_vars,
            1500,
        ))
    }
}

/// Allocation entry points: `realloc` returns a pointer to a live block exactly like `malloc`
/// (its size argument is the second one), so a pointer assigned from it is not NULL.
fn is_alloc_fn(name: &str) -> bool {
    matches!(name, "malloc" | "calloc" | "realloc")
}

/// A floating-point operand makes `/` an IEEE-754 division: `1.0 / 0.0` is `inf` and
/// `0.0 / 0.0` is `nan`, neither traps. Only integer division by zero is undefined in C.
fn expr_is_float(expr: &Expr) -> bool {
    match expr {
        Expr::FloatLit(..) => true,
        Expr::Cast {
            target_type, expr, ..
        } => {
            matches!(
                target_type,
                Type::Base(BaseType::Float | BaseType::Double, _)
            ) || expr_is_float(expr)
        }
        Expr::Call { callee, .. } => match callee.as_ref() {
            Expr::Ident(n, _) => matches!(
                n.as_str(),
                "log" | "log10" | "log2" | "sqrt" | "pow" | "exp" | "exp2" | "sin" | "cos" | "tan"
                    | "asin" | "acos" | "atan" | "atan2" | "fabs" | "floor" | "ceil" | "round"
                    | "fmod" | "cbrt" | "hypot"
            ),
            _ => false,
        },
        Expr::Binary { lhs, rhs, .. } => expr_is_float(lhs) || expr_is_float(rhs),
        _ => false,
    }
}

fn format_z3_witness(vars: &[String], model: &HashMap<String, String>) -> String {
    let mut parts = Vec::new();
    for v in vars {
        let clean = sanitize_ident(v);
        if let Some(val) = model.get(&clean).or_else(|| model.get(v)) {
            parts.push(format!("{}={}", v, val));
        }
    }
    if parts.is_empty() {
        let mut keys: Vec<&String> = model.keys().collect();
        keys.sort();
        for k in keys {
            if let Some(val) = model.get(k) {
                parts.push(format!("{}={}", k, val));
            }
        }
    }
    if parts.is_empty() {
        "sat".to_string()
    } else {
        parts.join(", ")
    }
}

fn expr_to_vir_and_vars(expr: &Expr) -> Option<(VirExpr, Vec<String>)> {
    let mut vars = Vec::new();
    let vir = expr_to_vir_inner(expr, &mut vars)?;
    if vars.is_empty() {
        return None;
    }
    Some((vir, vars))
}

fn expr_to_vir_inner(expr: &Expr, vars: &mut Vec<String>) -> Option<VirExpr> {
    match expr {
        Expr::Ident(name, _) => {
            if !vars.contains(name) {
                vars.push(name.clone());
            }
            Some(VirExpr::Var(sanitize_ident(name)))
        }
        Expr::IntLit(v, _) => Some(VirExpr::ConstInt(*v as i128, 64)),
        Expr::Unary {
            op: UnaryOp::Minus,
            expr,
            ..
        } => Some(VirExpr::Unary(
            VirUnaryOp::Neg,
            Box::new(expr_to_vir_inner(expr, vars)?),
        )),
        Expr::Unary {
            op: UnaryOp::Plus,
            expr,
            ..
        } => expr_to_vir_inner(expr, vars),
        Expr::Binary { op, lhs, rhs, .. } => {
            let vop = match op {
                BinaryOp::Add => VirBinaryOp::Add,
                BinaryOp::Sub => VirBinaryOp::Sub,
                BinaryOp::Mul => VirBinaryOp::Mul,
                BinaryOp::BitAnd => VirBinaryOp::BitAnd,
                BinaryOp::BitOr => VirBinaryOp::BitOr,
                BinaryOp::BitXor => VirBinaryOp::BitXor,
                BinaryOp::Shl => VirBinaryOp::Shl,
                BinaryOp::Shr => VirBinaryOp::Shr,
                _ => return None,
            };
            Some(VirExpr::Binary(
                vop,
                Box::new(expr_to_vir_inner(lhs, vars)?),
                Box::new(expr_to_vir_inner(rhs, vars)?),
            ))
        }
        Expr::Cast { expr, .. } => expr_to_vir_inner(expr, vars),
        _ => None,
    }
}

/// Calls the C runtime declares as never returning (`noreturn`).
fn is_noreturn_call(expr: &Expr) -> bool {
    if let Expr::Call { callee, .. } = expr {
        if let Expr::Ident(name, _) = callee.as_ref() {
            return matches!(
                name.as_str(),
                "exit" | "_Exit" | "quick_exit" | "abort" | "__builtin_trap"
            );
        }
    }
    false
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
            ) || vir_uses_bitwise(l)
                || vir_uses_bitwise(r)
        }
        VirExpr::Unary(_, inner) => vir_uses_bitwise(inner),
        _ => false,
    }
}

impl Analyzer {
    fn apply_call_heap_effects(
        &mut self,
        callee_name: &str,
        args: &[Expr],
        env: &mut Env,
        line: usize,
    ) {
        let Some(summary) = self.summaries.summaries.get(callee_name).cloned() else {
            return;
        };

        for &p_idx in &summary.frees_params {
            if let Some(arg) = args.get(p_idx) {
                // `free(NULL)` is a no-op: when the argument is provably NULL the
                // callee frees nothing, so nothing may become freed here.
                let (arg_st, _) = self.eval_ptr_expr(arg, env);
                if matches!(arg, Expr::NullLit(_) | Expr::IntLit(0, _))
                    || env.is_state_definitely_null(&arg_st)
                {
                    self.obligations_total += 1;
                    self.obligations_proved_safe += 1;
                    continue;
                }
                self.check_free(arg, env, line);
            }
        }

        for (p_idx, field) in &summary.frees_param_fields {
            if let Some(arg) = args.get(*p_idx) {
                let (base_st, _) = self.eval_ptr_expr(arg, env);
                for rid in env.region_ids(&base_st) {
                    if let Some(fptr) = env.field_pointers.get(&(rid, field.clone())).cloned() {
                        for f_rid in env.region_ids(&fptr) {
                            if !env.freed_regions.contains(&f_rid) {
                                env.freed_regions.push(f_rid);
                            }
                        }
                    }
                }
            }
        }

        for (p_idx, field, fixed_ext, param_ext_idx) in &summary.allocs_param_fields {
            if let Some(arg) = args.get(*p_idx) {
                let (base_st, _) = self.eval_ptr_expr(arg, env);
                let rids = env.region_ids(&base_st);
                let param_ext = param_ext_idx.and_then(|ei| {
                    args.get(ei).and_then(|ea| {
                        let iv = self.eval_expr_interval(ea, env);
                        if iv.is_constant() && iv.min > 0 {
                            Some(iv.min as usize)
                        } else {
                            None
                        }
                    })
                });
                let extent = (*fixed_ext).or(param_ext);
                let is_strong = rids.len() == 1;
                for rid in rids {
                    let alloc_rid = env.alloc_region();
                    let ptr_st = PtrState::Allocated {
                        region_id: alloc_rid,
                        extent,
                    };
                    let key = (rid, field.clone());
                    if is_strong {
                        env.field_pointers.insert(key, ptr_st);
                    } else {
                        let merged = env
                            .field_pointers
                            .get(&key)
                            .map(|old| PtrState::join(old, &ptr_st))
                            .unwrap_or(ptr_st);
                        env.field_pointers.insert(key, merged);
                    }
                }
            }
        }

        for (p_idx, field, iv_opt) in &summary.field_writes {
            if let Some(arg) = args.get(*p_idx) {
                let (base_st, _) = self.eval_ptr_expr(arg, env);
                let rids = env.region_ids(&base_st);
                let is_strong = rids.len() == 1;
                for rid in rids {
                    let key = (rid, field.clone());
                    if let Some(viv) = iv_opt {
                        let iv = Interval::new(viv.min as i64, viv.max as i64);
                        if is_strong {
                            env.field_intervals.insert(key, iv);
                        } else {
                            let merged = env
                                .field_intervals
                                .get(&key)
                                .map(|old| old.union(&iv))
                                .unwrap_or(iv);
                            env.field_intervals.insert(key, merged);
                        }
                    } else if is_strong {
                        env.field_intervals.remove(&key);
                    } else {
                        env.field_intervals.insert(key, Interval::unknown());
                    }
                }
            }
        }
    }
}

/// Enriches `ProgramSummaries` with C-specific heap/ownership effects:
/// `frees_params`, `frees_param_fields`, `returns_alloc_extent`, `returns_alloc_param`,
/// `field_writes`, and `allocs_param_fields`.
pub fn enrich_c_heap_summaries(
    tu: &TranslationUnit,
    summaries: &mut crate::vir::interproc::ProgramSummaries,
) {
    // Run 2 passes so 1-level wrapper calls (e.g. cleanup(p) -> free_wrapper(p)) propagate.
    for _pass in 0..2 {
        for func in &tu.functions {
            let Some(body) = &func.body else {
                continue;
            };
            let param_index = |name: &str| -> Option<usize> {
                func.params.iter().position(|p| p.name == name)
            };

            let mut frees_params: Vec<usize> = Vec::new();
            let mut frees_param_fields: Vec<(usize, String)> = Vec::new();
            let mut returns_alloc_extent: Option<Option<usize>> = None;
            let mut returns_alloc_param: Option<usize> = None;
            let mut field_writes: Vec<(usize, String, Option<crate::vir::interproc::VirInterval>)> =
                Vec::new();
            let mut allocs_param_fields: Vec<(usize, String, Option<usize>, Option<usize>)> =
                Vec::new();

            // Track local variables initialized via malloc/calloc in this function.
            let mut local_allocs: HashMap<String, (Option<usize>, Option<usize>)> = HashMap::new();

            fn extract_malloc_spec(
                args: &[Expr],
                param_index: &dyn Fn(&str) -> Option<usize>,
            ) -> (Option<usize>, Option<usize>) {
                let Some(arg0) = args.first() else {
                    return (None, None);
                };
                match arg0 {
                    Expr::IntLit(n, _) if *n > 0 => (Some(*n as usize), None),
                    Expr::Ident(name, _) => (None, param_index(name)),
                    _ => (None, None),
                }
            }

            fn alloc_spec_for(
                name: &str,
                args: &[Expr],
                param_index: &dyn Fn(&str) -> Option<usize>,
            ) -> (Option<usize>, Option<usize>) {
                if name == "realloc" {
                    extract_malloc_spec(args.get(1..).unwrap_or(&[]), param_index)
                } else {
                    extract_malloc_spec(args, param_index)
                }
            }

            fn eval_const_interval(expr: &Expr) -> Option<crate::vir::interproc::VirInterval> {
                match expr {
                    Expr::IntLit(n, _) => {
                        Some(crate::vir::interproc::VirInterval::point(*n as i128))
                    }
                    Expr::Unary {
                        op: UnaryOp::Minus,
                        expr: inner,
                        ..
                    } => {
                        let iv = eval_const_interval(inner)?;
                        Some(crate::vir::interproc::VirInterval::new(-iv.max, -iv.min))
                    }
                    _ => None,
                }
            }

            #[allow(clippy::too_many_arguments)]
            fn scan_stmt(
                stmt: &Stmt,
                param_index: &dyn Fn(&str) -> Option<usize>,
                summaries: &crate::vir::interproc::ProgramSummaries,
                local_allocs: &mut HashMap<String, (Option<usize>, Option<usize>)>,
                frees_params: &mut Vec<usize>,
                frees_param_fields: &mut Vec<(usize, String)>,
                returns_alloc_extent: &mut Option<Option<usize>>,
                returns_alloc_param: &mut Option<usize>,
                field_writes: &mut Vec<(
                    usize,
                    String,
                    Option<crate::vir::interproc::VirInterval>,
                )>,
                allocs_param_fields: &mut Vec<(usize, String, Option<usize>, Option<usize>)>,
            ) {
                match stmt {
                    Stmt::Decl(decls, _) => {
                        for d in decls {
                            if let Some(Expr::Call { callee, args, .. }) = &d.init {
                                if let Expr::Ident(cname, _) = callee.as_ref() {
                                    if is_alloc_fn(cname) {
                                        local_allocs.insert(
                                            d.name.clone(),
                                            alloc_spec_for(cname, args, param_index),
                                        );
                                    }
                                }
                            }
                        }
                    }
                    Stmt::Expr(expr, _) => {
                        scan_expr(
                            expr,
                            param_index,
                            summaries,
                            local_allocs,
                            frees_params,
                            frees_param_fields,
                            field_writes,
                            allocs_param_fields,
                        );
                    }
                    Stmt::Return(Some(expr), _) => match expr {
                        Expr::Call { callee, args, .. } => {
                            if let Expr::Ident(cname, _) = callee.as_ref() {
                                if is_alloc_fn(cname) {
                                    let (fixed, p_idx) = alloc_spec_for(cname, args, param_index);
                                    *returns_alloc_extent = Some(fixed);
                                    if p_idx.is_some() {
                                        *returns_alloc_param = p_idx;
                                    }
                                } else if let Some(csum) = summaries.summaries.get(cname) {
                                    if csum.returns_alloc_extent.is_some() {
                                        *returns_alloc_extent = csum.returns_alloc_extent;
                                    }
                                }
                            }
                        }
                        Expr::Ident(vname, _) => {
                            if let Some((fixed, p_idx)) = local_allocs.get(vname) {
                                *returns_alloc_extent = Some(*fixed);
                                if p_idx.is_some() {
                                    *returns_alloc_param = *p_idx;
                                }
                            }
                        }
                        _ => {}
                    },
                    Stmt::Block(stmts, _) => {
                        for s in stmts {
                            scan_stmt(
                                s,
                                param_index,
                                summaries,
                                local_allocs,
                                frees_params,
                                frees_param_fields,
                                returns_alloc_extent,
                                returns_alloc_param,
                                field_writes,
                                allocs_param_fields,
                            );
                        }
                    }
                    Stmt::If {
                        then_branch,
                        else_branch,
                        ..
                    } => {
                        scan_stmt(
                            then_branch,
                            param_index,
                            summaries,
                            local_allocs,
                            frees_params,
                            frees_param_fields,
                            returns_alloc_extent,
                            returns_alloc_param,
                            field_writes,
                            allocs_param_fields,
                        );
                        if let Some(eb) = else_branch {
                            scan_stmt(
                                eb,
                                param_index,
                                summaries,
                                local_allocs,
                                frees_params,
                                frees_param_fields,
                                returns_alloc_extent,
                                returns_alloc_param,
                                field_writes,
                                allocs_param_fields,
                            );
                        }
                    }
                    Stmt::While { body, .. } | Stmt::For { body, .. } => {
                        scan_stmt(
                            body,
                            param_index,
                            summaries,
                            local_allocs,
                            frees_params,
                            frees_param_fields,
                            returns_alloc_extent,
                            returns_alloc_param,
                            field_writes,
                            allocs_param_fields,
                        );
                    }
                    _ => {}
                }
            }

            #[allow(clippy::too_many_arguments)]
            fn scan_expr(
                expr: &Expr,
                param_index: &dyn Fn(&str) -> Option<usize>,
                summaries: &crate::vir::interproc::ProgramSummaries,
                local_allocs: &mut HashMap<String, (Option<usize>, Option<usize>)>,
                frees_params: &mut Vec<usize>,
                frees_param_fields: &mut Vec<(usize, String)>,
                field_writes: &mut Vec<(
                    usize,
                    String,
                    Option<crate::vir::interproc::VirInterval>,
                )>,
                allocs_param_fields: &mut Vec<(usize, String, Option<usize>, Option<usize>)>,
            ) {
                match expr {
                    Expr::Call { callee, args, .. } => {
                        if let Expr::Ident(cname, _) = callee.as_ref() {
                            if cname == "free" {
                                if let Some(arg0) = args.first() {
                                    match arg0 {
                                        Expr::Ident(pname, _) => {
                                            if let Some(pi) = param_index(pname) {
                                                if !frees_params.contains(&pi) {
                                                    frees_params.push(pi);
                                                }
                                            }
                                        }
                                        Expr::Member { base, field, .. } => {
                                            if let Expr::Ident(pname, _) = base.as_ref() {
                                                if let Some(pi) = param_index(pname) {
                                                    let pair = (pi, field.clone());
                                                    if !frees_param_fields.contains(&pair) {
                                                        frees_param_fields.push(pair);
                                                    }
                                                }
                                            }
                                        }
                                        _ => {}
                                    }
                                }
                            } else if let Some(csum) = summaries.summaries.get(cname) {
                                for &fp in &csum.frees_params {
                                    if let Some(Expr::Ident(pname, _)) = args.get(fp) {
                                        if let Some(pi) = param_index(pname) {
                                            if !frees_params.contains(&pi) {
                                                frees_params.push(pi);
                                            }
                                        }
                                    }
                                }
                                for (fp, fld) in &csum.frees_param_fields {
                                    if let Some(Expr::Ident(pname, _)) = args.get(*fp) {
                                        if let Some(pi) = param_index(pname) {
                                            let pair = (pi, fld.clone());
                                            if !frees_param_fields.contains(&pair) {
                                                frees_param_fields.push(pair);
                                            }
                                        }
                                    }
                                }
                            }
                        }
                    }
                    Expr::Assign {
                        op: AssignOp::Assign,
                        lhs,
                        rhs,
                        ..
                    } => {
                        if let Expr::Member { base, field, .. } = lhs.as_ref() {
                            if let Expr::Ident(pname, _) = base.as_ref() {
                                if let Some(pi) = param_index(pname) {
                                    if let Expr::Call { callee, args, .. } = rhs.as_ref() {
                                        if let Expr::Ident(cname, _) = callee.as_ref() {
                                            if is_alloc_fn(cname) {
                                                let (fixed, pei) =
                                                    alloc_spec_for(cname, args, param_index);
                                                allocs_param_fields.push((
                                                    pi,
                                                    field.clone(),
                                                    fixed,
                                                    pei,
                                                ));
                                                return;
                                            }
                                        }
                                    }
                                    let iv_opt = eval_const_interval(rhs);
                                    field_writes.push((pi, field.clone(), iv_opt));
                                }
                            }
                        } else if let Expr::Ident(vname, _) = lhs.as_ref() {
                            if let Expr::Call { callee, args, .. } = rhs.as_ref() {
                                if let Expr::Ident(cname, _) = callee.as_ref() {
                                    if is_alloc_fn(cname) {
                                        local_allocs.insert(
                                            vname.clone(),
                                            alloc_spec_for(cname, args, param_index),
                                        );
                                    }
                                }
                            }
                        }
                    }
                    _ => {}
                }
            }

            for stmt in body {
                scan_stmt(
                    stmt,
                    &param_index,
                    summaries,
                    &mut local_allocs,
                    &mut frees_params,
                    &mut frees_param_fields,
                    &mut returns_alloc_extent,
                    &mut returns_alloc_param,
                    &mut field_writes,
                    &mut allocs_param_fields,
                );
            }

            if let Some(entry) = summaries.summaries.get_mut(&func.name) {
                entry.frees_params = frees_params;
                entry.frees_param_fields = frees_param_fields;
                entry.returns_alloc_extent = returns_alloc_extent;
                entry.returns_alloc_param = returns_alloc_param;
                entry.field_writes = field_writes;
                entry.allocs_param_fields = allocs_param_fields;
            }
        }
    }
}

/// Integer types without a sign bit: their values are always `>= 0`.
fn is_unsigned_int(ty: &Type) -> bool {
    matches!(
        ty,
        Type::Base(
            BaseType::Char | BaseType::Short | BaseType::Int | BaseType::Long | BaseType::LongLong,
            true
        )
    )
}
