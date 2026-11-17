#![allow(dead_code, unused_variables)]

//! Verification and obligation analysis engine for TypeScript and modern JavaScript.
//!
//! Verifies 6 defect classes:
//! 1. `ts-null-undefined-deref`: Calling a method or accessing a property on `null` or `undefined`
//!    or variables without null/undefined guard (`if (x)`, `if (x !== null && x !== undefined)`).
//! 2. `ts-type-error-call`: Calling an unverified property or non-function.
//! 3. `ts-array-oob`: Unbounded array access `arr[i]` where `i` is not provably within array length.
//! 4. `ts-nan-propagation`: Arithmetic operations involving unverified inputs or `NaN` without
//!    `Number.isNaN` or `isNaN` guard.
//! 5. `ts-prototype-pollution`: Assignments to `__proto__` or `constructor.prototype`.
//! 6. `ts-div-by-zero`: Division by variable that can evaluate to 0.

use crate::langaudit::Finding;
use crate::python::solver::{sanitize_ident, SolverVerdict};
use crate::typescript::ast::*;
use crate::vir::ast::{
    DiagnosticKind, VirBasicBlock, VirBinaryOp, VirExpr, VirFunction, VirParam, VirStatement,
    VirTerminator, VirType, VirUnaryOp,
};
use crate::vir::effect::{Effect, EffectSet};
use crate::vir::interproc::ProgramSummaries;
use crate::vir::obligations::discharge_vir_obligation;
use crate::vir::opt::optimize_function;
use std::collections::{HashMap, HashSet};
use std::sync::Arc;

const INTERVAL_UNKNOWN_MIN: i64 = -1_000_000_000;
const INTERVAL_UNKNOWN_MAX: i64 = 1_000_000_000;

#[derive(Debug, Clone, PartialEq)]
pub struct Interval {
    pub min: i64,
    pub max: i64,
}

impl Interval {
    pub fn point(val: i64) -> Self {
        Self { min: val, max: val }
    }

    pub fn new(min: i64, max: i64) -> Self {
        Self { min, max }
    }

    pub fn unknown() -> Self {
        Self {
            min: INTERVAL_UNKNOWN_MIN,
            max: INTERVAL_UNKNOWN_MAX,
        }
    }

    pub fn has_lower_bound(&self) -> bool {
        self.min > INTERVAL_UNKNOWN_MIN
    }

    pub fn has_upper_bound(&self) -> bool {
        self.max < INTERVAL_UNKNOWN_MAX
    }

    pub fn is_bounded(&self) -> bool {
        self.has_lower_bound() || self.has_upper_bound()
    }

    pub fn is_constant(&self) -> bool {
        self.min == self.max && self.has_lower_bound() && self.has_upper_bound()
    }

    pub fn add(&self, other: &Self) -> Self {
        let min = if self.has_lower_bound() && other.has_lower_bound() {
            self.min.saturating_add(other.min).max(INTERVAL_UNKNOWN_MIN + 1)
        } else {
            INTERVAL_UNKNOWN_MIN
        };
        let max = if self.has_upper_bound() && other.has_upper_bound() {
            self.max.saturating_add(other.max).min(INTERVAL_UNKNOWN_MAX - 1)
        } else {
            INTERVAL_UNKNOWN_MAX
        };
        Self { min, max }
    }

    pub fn sub(&self, other: &Self) -> Self {
        let min = if self.has_lower_bound() && other.has_upper_bound() {
            self.min.saturating_sub(other.max).max(INTERVAL_UNKNOWN_MIN + 1)
        } else {
            INTERVAL_UNKNOWN_MIN
        };
        let max = if self.has_upper_bound() && other.has_lower_bound() {
            self.max.saturating_sub(other.min).min(INTERVAL_UNKNOWN_MAX - 1)
        } else {
            INTERVAL_UNKNOWN_MAX
        };
        Self { min, max }
    }

    pub fn mul(&self, other: &Self) -> Self {
        if self.has_lower_bound()
            && self.has_upper_bound()
            && other.has_lower_bound()
            && other.has_upper_bound()
        {
            let p1 = self.min.saturating_mul(other.min);
            let p2 = self.min.saturating_mul(other.max);
            let p3 = self.max.saturating_mul(other.min);
            let p4 = self.max.saturating_mul(other.max);
            let min = p1.min(p2).min(p3).min(p4).max(INTERVAL_UNKNOWN_MIN + 1);
            let max = p1.max(p2).max(p3).max(p4).min(INTERVAL_UNKNOWN_MAX - 1);
            Self { min, max }
        } else {
            Self::unknown()
        }
    }

    pub fn neg(&self) -> Self {
        let min = if self.has_upper_bound() {
            self.max.saturating_neg().max(INTERVAL_UNKNOWN_MIN + 1)
        } else {
            INTERVAL_UNKNOWN_MIN
        };
        let max = if self.has_lower_bound() {
            self.min.saturating_neg().min(INTERVAL_UNKNOWN_MAX - 1)
        } else {
            INTERVAL_UNKNOWN_MAX
        };
        Self { min, max }
    }

    pub fn contains_zero(&self) -> bool {
        self.min <= 0 && self.max >= 0
    }

    pub fn is_strictly_positive(&self) -> bool {
        self.has_lower_bound() && self.min > 0
    }

    pub fn is_strictly_negative(&self) -> bool {
        self.has_upper_bound() && self.max < 0
    }

    pub fn union(&self, other: &Self) -> Self {
        Self {
            min: self.min.min(other.min),
            max: self.max.max(other.max),
        }
    }

    pub fn bit_and(&self, other: &Self) -> Self {
        if other.has_lower_bound()
            && other.has_upper_bound()
            && other.min >= 0
            && other.max <= 0x7FFF_FFFF
        {
            let upper = if self.has_lower_bound()
                && self.has_upper_bound()
                && self.min >= 0
            {
                self.max.min(other.max)
            } else {
                other.max
            };
            return Self::new(0, upper.min(INTERVAL_UNKNOWN_MAX - 1));
        }
        if self.has_lower_bound()
            && self.has_upper_bound()
            && self.min >= 0
            && self.max <= 0x7FFF_FFFF
        {
            return Self::new(0, self.max.min(INTERVAL_UNKNOWN_MAX - 1));
        }
        Self::unknown()
    }

    pub fn bit_or(&self, other: &Self) -> Self {
        if self.has_lower_bound()
            && self.has_upper_bound()
            && self.min >= 0
            && self.max <= 65536
            && other.has_lower_bound()
            && other.has_upper_bound()
            && other.min >= 0
            && other.max <= 65536
        {
            let combined = (self.max as u64) | (other.max as u64);
            let max = if combined == 0 {
                0
            } else {
                ((1u64 << (64 - combined.leading_zeros())) - 1) as i64
            };
            return Self::new(
                self.min.max(other.min),
                max.min(INTERVAL_UNKNOWN_MAX - 1),
            );
        }
        Self::unknown()
    }

    pub fn bit_xor(&self, other: &Self) -> Self {
        if self.has_lower_bound()
            && self.has_upper_bound()
            && self.min >= 0
            && self.max <= 65536
            && other.has_lower_bound()
            && other.has_upper_bound()
            && other.min >= 0
            && other.max <= 65536
        {
            let combined = (self.max as u64) | (other.max as u64);
            let max = if combined == 0 {
                0
            } else {
                ((1u64 << (64 - combined.leading_zeros())) - 1) as i64
            };
            return Self::new(0, max.min(INTERVAL_UNKNOWN_MAX - 1));
        }
        Self::unknown()
    }

    pub fn shl(&self, other: &Self) -> Self {
        if self.has_lower_bound()
            && self.has_upper_bound()
            && self.min >= 0
            && other.is_constant()
        {
            let shift = (other.min & 31) as u32;
            if shift < 30 && self.max <= (1i64 << (30 - shift)) {
                return Self::new(
                    (self.min << shift).max(INTERVAL_UNKNOWN_MIN + 1),
                    (self.max << shift).min(INTERVAL_UNKNOWN_MAX - 1),
                );
            }
        }
        Self::unknown()
    }

    pub fn shr(&self, other: &Self) -> Self {
        if self.has_lower_bound()
            && self.has_upper_bound()
            && self.min >= 0
            && self.max <= 0x7FFF_FFFF
            && other.is_constant()
        {
            let shift = (other.min & 31) as u32;
            return Self::new(self.min >> shift, self.max >> shift);
        }
        Self::unknown()
    }

    pub fn shr_unsigned(&self, other: &Self) -> Self {
        if other.is_constant() {
            let shift = (other.min & 31) as u32;
            if self.has_lower_bound()
                && self.has_upper_bound()
                && self.min >= 0
                && self.max <= 0x7FFF_FFFF
            {
                return Self::new(self.min >> shift, self.max >> shift);
            }
            if shift >= 1 && shift < 32 {
                let max_val = ((1u64 << (32 - shift)) - 1) as i64;
                if max_val < INTERVAL_UNKNOWN_MAX {
                    return Self::new(0, max_val);
                }
            }
        }
        Self::unknown()
    }
}

#[derive(Debug, Clone)]
pub struct TsGuardPredicate {
    pub params: Vec<String>,
    pub cond: Expr,
}

#[derive(Debug, Clone, PartialEq)]
pub struct PathConstraint {
    pub expr: VirExpr,
    pub vars: Vec<String>,
    pub is_numeric_bound: bool,
}

#[derive(Debug, Clone, PartialEq)]
pub enum NullState {
    DefinitelyNull,
    DefinitelyUndefined,
    DefinitelyNonNull,
    Unknown,
}

#[derive(Debug, Clone, PartialEq)]
pub enum InferredType {
    Function,
    Number,
    String,
    Boolean,
    Array,
    Object,
    Unknown,
}

#[derive(Debug, Clone)]
pub struct Env {
    pub null_states: HashMap<String, NullState>,
    pub types: HashMap<String, InferredType>,
    pub array_sizes: HashMap<String, Option<usize>>,
    pub intervals: HashMap<String, Interval>,
    pub path_constraints: Vec<PathConstraint>,
    pub loop_bounds: HashMap<String, String>, // loop_var -> array_name
    pub guarded_bounds: HashSet<(String, String)>, // (index_var, array_name), strict `i < arr.length`
    /// `i <= arr.length` guards: the only violating case is `i == arr.length`, which is a real
    /// off-by-one even when the array's own length is unknown.
    pub guarded_bounds_inclusive: HashSet<(String, String)>,
    /// Keys whose dangerous names were explicitly excluded (`key !== '__proto__'`): a *guarded*
    /// string key is safe, while an unguarded one stays the polluting case.
    pub guarded_proto_safe_keys: HashSet<String>,
    pub guarded_non_null: HashSet<String>,
    pub guarded_non_zero: HashSet<String>,
    pub guarded_non_nan: HashSet<String>,
    pub guarded_safe_keys: HashSet<String>,
    pub guarded_callable: HashSet<String>,
    pub known_functions: HashSet<String>,
    pub known_globals: HashSet<String>,
    pub current_function: Option<String>,
    pub in_class_context: bool,
    pub summaries: Arc<ProgramSummaries>,
    pub guard_predicates: Arc<HashMap<String, TsGuardPredicate>>,
}

impl Env {
    pub fn new() -> Self {
        let mut globals = HashSet::new();
        for g in &[
            "Math",
            "Object",
            "Array",
            "String",
            "Number",
            "Boolean",
            "Date",
            "RegExp",
            "Error",
            "TypeError",
            "RangeError",
            "JSON",
            "Promise",
            "Map",
            "Set",
            "WeakMap",
            "WeakSet",
            "Symbol",
            "Reflect",
            "Proxy",
            "Intl",
            "BigInt",
            "ArrayBuffer",
            "DataView",
            "Float32Array",
            "Float64Array",
            "Int8Array",
            "Int16Array",
            "Int32Array",
            "Uint8Array",
            "Uint16Array",
            "Uint32Array",
            "Uint8ClampedArray",
            "console",
            "process",
            "window",
            "document",
            "globalThis",
            "module",
            "exports",
            "require",
            "performance",
        ] {
            globals.insert(g.to_string());
        }

        let mut funcs = HashSet::new();
        for f in &[
            "parseInt",
            "parseFloat",
            "isNaN",
            "isFinite",
            "encodeURI",
            "decodeURI",
            "encodeURIComponent",
            "decodeURIComponent",
            "btoa",
            "atob",
            "setTimeout",
            "clearTimeout",
            "setInterval",
            "clearInterval",
            "describe",
            "it",
            "test",
            "expect",
            "beforeEach",
            "afterEach",
            "beforeAll",
            "afterAll",
            "fail",
        ] {
            funcs.insert(f.to_string());
        }

        Self {
            null_states: HashMap::new(),
            types: HashMap::new(),
            array_sizes: HashMap::new(),
            intervals: HashMap::new(),
            path_constraints: Vec::new(),
            loop_bounds: HashMap::new(),
            guarded_bounds: HashSet::new(),
            guarded_bounds_inclusive: HashSet::new(),
            guarded_proto_safe_keys: HashSet::new(),
            guarded_non_null: HashSet::new(),
            guarded_non_zero: HashSet::new(),
            guarded_non_nan: HashSet::new(),
            guarded_safe_keys: HashSet::new(),
            guarded_callable: HashSet::new(),
            known_functions: funcs,
            known_globals: globals,
            current_function: None,
            in_class_context: false,
            summaries: Arc::new(ProgramSummaries::default()),
            guard_predicates: Arc::new(HashMap::new()),
        }
    }

    pub fn get_interval(&self, name: &str) -> Interval {
        self.intervals
            .get(name)
            .cloned()
            .unwrap_or_else(Interval::unknown)
    }

    pub fn set_interval(&mut self, name: &str, iv: Interval) {
        if iv == Interval::unknown() {
            self.intervals.remove(name);
        } else {
            self.intervals.insert(name.to_string(), iv);
        }
    }

    pub fn add_path_constraint(&mut self, constraint: PathConstraint) {
        if !self.path_constraints.contains(&constraint) {
            self.path_constraints.push(constraint);
        }
    }

    pub fn has_numeric_bound(&self, name: &str) -> bool {
        self.get_interval(name).is_bounded()
            || self
                .path_constraints
                .iter()
                .any(|c| c.is_numeric_bound && c.vars.iter().any(|v| v == name))
    }

    pub fn has_transitive_numeric_bound(&self, name: &str) -> bool {
        let mut queue: Vec<String> = vec![name.to_string()];
        let mut visited: HashSet<String> = HashSet::new();
        while let Some(v) = queue.pop() {
            if !visited.insert(v.clone()) {
                continue;
            }
            if self.has_numeric_bound(&v) {
                return true;
            }
            for c in &self.path_constraints {
                if c.vars.iter().any(|cv| cv == &v) {
                    for cv in &c.vars {
                        if !visited.contains(cv) {
                            queue.push(cv.clone());
                        }
                    }
                }
            }
        }
        false
    }

    pub fn invalidate_var(&mut self, name: &str) {
        let len_name = format!("{name}.length");
        let prefix = format!("{name}.");
        self.intervals
            .retain(|k, _| k != name && k != &len_name && !k.starts_with(&prefix));
        self.path_constraints.retain(|c| {
            !c.vars
                .iter()
                .any(|v| v == name || v == &len_name || v.starts_with(&prefix))
        });
        self.guarded_non_zero
            .retain(|k| k != name && k != &len_name && !k.starts_with(&prefix));
        self.guarded_bounds.retain(|(idx, arr)| {
            idx != name
                && !idx.starts_with(&prefix)
                && arr != name
                && !arr.starts_with(&prefix)
        });
        self.loop_bounds.retain(|idx, arr| {
            idx != name
                && !idx.starts_with(&prefix)
                && arr != name
                && !arr.starts_with(&prefix)
        });
        self.array_sizes
            .retain(|k, _| k != name && !k.starts_with(&prefix));
    }

    pub fn invalidate_subprops(&mut self, name: &str) {
        let prefix = format!("{name}.");
        self.null_states.retain(|k, _| !k.starts_with(&prefix));
        self.types.retain(|k, _| !k.starts_with(&prefix));
        self.guarded_non_null.retain(|k| !k.starts_with(&prefix));
        self.guarded_non_nan.retain(|k| !k.starts_with(&prefix));
        self.guarded_safe_keys.retain(|k| !k.starts_with(&prefix));
        self.guarded_callable.retain(|k| !k.starts_with(&prefix));
    }

    pub fn merge_branches(&mut self, then_env: &Env, else_env: &Env) {
        let mut interval_keys: HashSet<String> = then_env.intervals.keys().cloned().collect();
        interval_keys.extend(else_env.intervals.keys().cloned());
        self.intervals.clear();
        for k in interval_keys {
            let merged = then_env.get_interval(&k).union(&else_env.get_interval(&k));
            if merged != Interval::unknown() {
                self.intervals.insert(k, merged);
            }
        }

        self.path_constraints = then_env
            .path_constraints
            .iter()
            .filter(|c| else_env.path_constraints.contains(c))
            .cloned()
            .collect();

        self.guarded_non_null = then_env
            .guarded_non_null
            .intersection(&else_env.guarded_non_null)
            .cloned()
            .collect();
        self.guarded_non_zero = then_env
            .guarded_non_zero
            .intersection(&else_env.guarded_non_zero)
            .cloned()
            .collect();
        self.guarded_non_nan = then_env
            .guarded_non_nan
            .intersection(&else_env.guarded_non_nan)
            .cloned()
            .collect();
        self.guarded_safe_keys = then_env
            .guarded_safe_keys
            .intersection(&else_env.guarded_safe_keys)
            .cloned()
            .collect();
        self.guarded_callable = then_env
            .guarded_callable
            .intersection(&else_env.guarded_callable)
            .cloned()
            .collect();
        self.guarded_bounds = then_env
            .guarded_bounds
            .intersection(&else_env.guarded_bounds)
            .cloned()
            .collect();

        self.array_sizes.clear();
        for (k, v) in &then_env.array_sizes {
            if else_env.array_sizes.get(k) == Some(v) {
                self.array_sizes.insert(k.clone(), *v);
            }
        }

        self.loop_bounds = then_env
            .loop_bounds
            .iter()
            .filter(|(k, v)| else_env.loop_bounds.get(*k) == Some(*v))
            .map(|(k, v)| (k.clone(), v.clone()))
            .collect();

        let mut null_keys: HashSet<String> = then_env.null_states.keys().cloned().collect();
        null_keys.extend(else_env.null_states.keys().cloned());
        for k in null_keys {
            match (then_env.null_states.get(&k), else_env.null_states.get(&k)) {
                (Some(a), Some(b)) if a == b => {
                    self.null_states.insert(k, a.clone());
                }
                _ => {
                    self.null_states.insert(k, NullState::Unknown);
                }
            }
        }
    }
}

pub struct Verifier {
    pub file_path: String,
    pub functions_lowered: usize,
    pub vir_functions: Vec<VirFunction>,
    pub summaries: ProgramSummaries,
    pub obligations_total: usize,
    pub obligations_proved_safe: usize,
    pub findings: Vec<Finding>,
    /// Set while checking a callback argument of a known array method (`sort`, `map`, ...): its
    /// parameters are elements of an existing array, not nullable inputs.
    pub callback_param_context: bool,
    /// Declared parameter types of every function-like binding of the file, so a callback argument
    /// can be typed from the callee's signature (`listen((req, res) => …)` with `handler: Handler`).
    pub local_sigs: HashMap<String, Vec<Option<TypeAnnotation>>>,
    /// `type Handler = (req: Req, res: Res) => void` aliases of the file.
    pub type_aliases: HashMap<String, TypeAnnotation>,
    /// Parameter types the enclosing call site provides for the next callback argument.
    pub contextual_param_types: Option<Vec<TypeAnnotation>>,
    /// True while checking the executor of `new Promise((resolve, reject) => …)`.
    pub promise_executor_context: bool,
}

impl Verifier {
    pub fn new(file_path: &str) -> Self {
        Self {
            file_path: file_path.to_string(),
            functions_lowered: 0,
            vir_functions: Vec::new(),
            summaries: ProgramSummaries::default(),
            obligations_total: 0,
            obligations_proved_safe: 0,
            findings: Vec::new(),
            callback_param_context: false,
            local_sigs: HashMap::new(),
            type_aliases: HashMap::new(),
            contextual_param_types: None,
            promise_executor_context: false,
        }
    }

    pub fn verify_source_file(&mut self, file: &SourceFile) {
        let mut base_env = Env::new();

        // Pass 0: Compute interprocedural VIR summaries & TS guard predicates over all functions in the file
        let pre_vir_functions = lower_source_file_to_vir(file);
        self.summaries = ProgramSummaries::from_functions(&pre_vir_functions);
        base_env.summaries = Arc::new(self.summaries.clone());
        base_env.guard_predicates = Arc::new(collect_ts_guard_predicates(file));

        // Pass 1: Collect top-level functions, classes, and exported bindings
        for stmt in &file.statements {
            self.collect_declarations(stmt, &mut base_env);
        }

        // Pass 1b: signatures and type aliases for contextual typing of callback arguments
        self.type_aliases.clear();
        self.local_sigs.clear();
        for stmt in &file.statements {
            self.collect_signatures(stmt);
        }

        // Pass 2: Verify statements and functions
        for stmt in &file.statements {
            self.verify_stmt(stmt, &mut base_env);
        }
    }

    fn collect_signatures(&mut self, stmt: &Stmt) {
        match stmt {
            Stmt::TypeAliasDecl(t) => {
                self.type_aliases.insert(t.name.clone(), t.ty.clone());
            }
            Stmt::FunctionDecl(f) => {
                if let Some(ref name) = f.name {
                    let sig: Vec<Option<TypeAnnotation>> =
                        f.params.iter().map(|p| p.ty.clone()).collect();
                    self.local_sigs.insert(name.clone(), sig);
                }
            }
            Stmt::VarDecl { decls, .. } => {
                for d in decls {
                    let params = match &d.init {
                        Some(Expr::ArrowFunction { params, .. }) => params.as_slice(),
                        Some(Expr::FunctionExpr(f)) => f.params.as_slice(),
                        _ => continue,
                    };
                    let sig: Vec<Option<TypeAnnotation>> =
                        params.iter().map(|p| p.ty.clone()).collect();
                    let mut idents = Vec::new();
                    d.pattern.collect_idents(&mut idents);
                    for id in idents {
                        self.local_sigs.insert(id, sig.clone());
                    }
                }
            }
            Stmt::Export(e) => {
                if let Some(ref inner) = e.decl {
                    self.collect_signatures(inner);
                }
            }
            Stmt::Block(b) => {
                for s in &b.stmts {
                    self.collect_signatures(s);
                }
            }
            Stmt::If {
                then_branch,
                else_branch,
                ..
            } => {
                self.collect_signatures(then_branch);
                if let Some(eb) = else_branch {
                    self.collect_signatures(eb);
                }
            }
            Stmt::While { body, .. } | Stmt::DoWhile { body, .. } | Stmt::For { body, .. } | Stmt::ForOf { body, .. } | Stmt::ForIn { body, .. } => {
                self.collect_signatures(body);
            }
            Stmt::Try {
                body,
                catch_clause,
                finally_block,
                ..
            } => {
                for s in &body.stmts {
                    self.collect_signatures(s);
                }
                if let Some(c) = catch_clause {
                    for s in &c.body.stmts {
                        self.collect_signatures(s);
                    }
                }
                if let Some(f) = finally_block {
                    for s in &f.stmts {
                        self.collect_signatures(s);
                    }
                }
            }
            _ => {}
        }
    }

    /// Follow `type X = …` aliases so `handler: Handler` resolves to its function type.
    fn resolve_alias(&self, ty: &TypeAnnotation) -> TypeAnnotation {
        let mut cur = ty.clone();
        let mut seen: Vec<String> = Vec::new();
        for _ in 0..4 {
            let TypeAnnotation::Basic(name) = &cur else {
                return cur;
            };
            if seen.contains(name) {
                return cur;
            }
            match self.type_aliases.get(name) {
                Some(alias) => {
                    seen.push(name.clone());
                    cur = alias.clone();
                }
                None => return cur,
            }
        }
        cur
    }

    /// Type callback parameters from the callee's declared parameter types. Only parameters without
    /// their own annotation, optional marker or default are filled in; a nullable annotation is
    /// left untouched.
    fn apply_contextual_param_types(
        &self,
        params: &[Param],
        tys: &[TypeAnnotation],
        env: &mut Env,
    ) {
        for (i, p) in params.iter().enumerate() {
            if p.ty.is_some() || p.is_optional || p.default_value.is_some() {
                continue;
            }
            let Some(raw) = tys.get(i) else { continue };
            let ty = self.resolve_alias(raw);
            if ty.is_nullable_or_optional() {
                continue;
            }
            let mut idents = Vec::new();
            p.pattern.collect_idents(&mut idents);
            for id in idents {
                if ty.is_function_type() {
                    env.types.insert(id.clone(), InferredType::Function);
                    env.guarded_callable.insert(id.clone());
                } else if matches!(&ty, TypeAnnotation::Basic(n) if n == "number") {
                    env.types.insert(id.clone(), InferredType::Number);
                    env.guarded_non_nan.insert(id.clone());
                } else if matches!(&ty, TypeAnnotation::Basic(n) if n == "string") {
                    env.types.insert(id.clone(), InferredType::String);
                    env.guarded_safe_keys.insert(id.clone());
                } else if matches!(&ty, TypeAnnotation::Basic(n) if n == "boolean") {
                    env.types.insert(id.clone(), InferredType::Boolean);
                } else if matches!(&ty, TypeAnnotation::Array(_))
                    || matches!(&ty, TypeAnnotation::Generic(n, _) if n == "Array")
                {
                    env.types.insert(id.clone(), InferredType::Array);
                }
                env.null_states
                    .insert(id.clone(), NullState::DefinitelyNonNull);
                env.guarded_non_null.insert(id.clone());
            }
        }
    }

    fn collect_declarations(&self, stmt: &Stmt, env: &mut Env) {
        match stmt {
            Stmt::FunctionDecl(f) => {
                if let Some(ref name) = f.name {
                    env.known_functions.insert(name.clone());
                    env.null_states.insert(name.clone(), NullState::DefinitelyNonNull);
                    env.types.insert(name.clone(), InferredType::Function);
                }
            }
            Stmt::ClassDecl(c) => {
                if let Some(ref name) = c.name {
                    env.known_globals.insert(name.clone());
                    env.null_states.insert(name.clone(), NullState::DefinitelyNonNull);
                    env.types.insert(name.clone(), InferredType::Function);
                }
            }
            Stmt::VarDecl { decls, .. } => {
                for d in decls {
                    let mut idents = Vec::new();
                    d.pattern.collect_idents(&mut idents);
                    for id in idents {
                        if let Some(ref init) = d.init {
                            if matches!(init, Expr::ArrowFunction { .. } | Expr::FunctionExpr { .. }) {
                                env.known_functions.insert(id.clone());
                                env.types.insert(id.clone(), InferredType::Function);
                            }
                        }
                    }
                }
            }
            Stmt::Export(e) => {
                if let Some(ref inner) = e.decl {
                    self.collect_declarations(inner, env);
                }
            }
            _ => {}
        }
    }

    // ─── Statement Verification ──────────────────────────────────────────────

    /// Returns true if execution definitely terminates (return / throw).
    pub fn verify_stmt(&mut self, stmt: &Stmt, env: &mut Env) -> bool {
        match stmt {
            Stmt::Block(b) => self.verify_block(b, env),

            Stmt::Expr(expr, _) => {
                self.check_expr(expr, env);
                false
            }

            Stmt::VarDecl { decls, .. } => {
                for d in decls {
                    self.verify_var_decl(d, env);
                }
                false
            }

            Stmt::FunctionDecl(f) => {
                self.verify_function(f, env);
                false
            }

            Stmt::ClassDecl(c) => {
                self.verify_class(c, env);
                false
            }

            Stmt::InterfaceDecl(_) | Stmt::TypeAliasDecl(_) | Stmt::EnumDecl(_) => false,

            Stmt::If {
                cond,
                then_branch,
                else_branch,
                ..
            } => {
                self.check_expr(cond, env);

                let mut then_env = env.clone();
                extract_guards(cond, true, &mut then_env);
                let then_terminates = self.verify_stmt(then_branch, &mut then_env);

                let mut else_env = env.clone();
                extract_guards(cond, false, &mut else_env);
                let else_terminates = if let Some(else_stmt) = else_branch {
                    self.verify_stmt(else_stmt, &mut else_env)
                } else {
                    false
                };

                if then_terminates && !else_terminates {
                    if else_branch.is_some() {
                        *env = else_env;
                    } else {
                        // If then_branch definitely terminates (e.g. if (!x) return;),
                        // inverse guards apply to subsequent statements!
                        extract_guards(cond, false, env);
                    }
                } else if !then_terminates && else_terminates {
                    *env = then_env;
                } else if !then_terminates && !else_terminates {
                    env.merge_branches(&then_env, &else_env);
                }

                then_terminates && else_terminates
            }

            Stmt::While { cond, body, .. } => {
                let mut body_env = env.clone();
                widen_loop_vars(None, body, &mut body_env);
                self.check_expr(cond, &mut body_env);
                extract_loop_bounds(cond, &mut body_env);
                extract_guards(cond, true, &mut body_env);
                self.verify_stmt(body, &mut body_env);
                widen_all_mutated(None, body, env);
                false
            }

            Stmt::DoWhile { body, cond, .. } => {
                widen_all_mutated(None, body, env);
                self.verify_stmt(body, env);
                self.check_expr(cond, env);
                false
            }

            Stmt::For {
                init,
                cond,
                update,
                body,
                ..
            } => {
                let mut for_env = env.clone();

                let mut init_declared = HashSet::new();
                if let Some(ForInit::VarDecl { kind, decls, .. }) = init {
                    for d in decls {
                        self.verify_var_decl(d, &mut for_env);
                        if *kind != VarKind::Var {
                            let mut ids = Vec::new();
                            d.pattern.collect_idents(&mut ids);
                            for id in ids {
                                init_declared.insert(id);
                            }
                        }
                    }
                } else if let Some(ForInit::Expr(e)) = init {
                    self.check_expr(e, &mut for_env);
                }

                widen_loop_vars(update.as_ref(), body, &mut for_env);

                if let Some(ref c) = cond {
                    self.check_expr(c, &mut for_env);
                    extract_loop_bounds(c, &mut for_env);
                    extract_guards(c, true, &mut for_env);
                }

                self.verify_stmt(body, &mut for_env);

                if let Some(ref u) = update {
                    let mut upd_env = for_env.clone();
                    self.check_expr(u, &mut upd_env);
                }

                // Invalidate outer variables mutated by loop body/update (excluding let/const loop-local vars)
                let mut mutated = HashMap::new();
                if let Some(u) = update {
                    collect_expr_mutations(u, &mut mutated);
                }
                collect_stmt_mutations(body, &mut mutated);
                for var in mutated.keys() {
                    if !init_declared.contains(var) {
                        env.invalidate_var(var);
                    }
                }
                false
            }

            Stmt::ForOf {
                var,
                iterable,
                body,
                ..
            } => {
                self.check_expr(iterable, env);
                let mut body_env = env.clone();
                let mut idents = Vec::new();
                var.pattern.collect_idents(&mut idents);
                for id in idents {
                    body_env.null_states.insert(id.clone(), NullState::DefinitelyNonNull);
                    body_env.guarded_non_null.insert(id);
                }
                self.verify_stmt(body, &mut body_env);
                false
            }

            Stmt::ForIn {
                var,
                object,
                body,
                ..
            } => {
                self.check_expr(object, env);
                let mut body_env = env.clone();
                let mut idents = Vec::new();
                var.pattern.collect_idents(&mut idents);
                for id in idents {
                    body_env.null_states.insert(id.clone(), NullState::DefinitelyNonNull);
                    body_env.types.insert(id.clone(), InferredType::String);
                }
                self.verify_stmt(body, &mut body_env);
                false
            }

            Stmt::Switch {
                discriminant,
                cases,
                ..
            } => {
                self.check_expr(discriminant, env);
                for c in cases {
                    if let Some(ref test) = c.test {
                        self.check_expr(test, env);
                    }
                    let mut case_env = env.clone();
                    for s in &c.stmts {
                        self.verify_stmt(s, &mut case_env);
                    }
                }
                false
            }

            Stmt::Return(opt_expr, _) => {
                if let Some(ref e) = opt_expr {
                    self.check_expr(e, env);
                }
                true
            }

            Stmt::Throw(expr, _) => {
                self.check_expr(expr, env);
                true
            }

            Stmt::Try {
                body,
                catch_clause,
                finally_block,
                ..
            } => {
                let mut try_env = env.clone();
                self.verify_block(body, &mut try_env);

                if let Some(ref catch) = catch_clause {
                    let mut catch_env = env.clone();
                    if let Some(ref pat) = catch.param {
                        let mut ids = Vec::new();
                        pat.collect_idents(&mut ids);
                        for id in ids {
                            catch_env.null_states.insert(id.clone(), NullState::DefinitelyNonNull);
                            catch_env.guarded_non_null.insert(id);
                        }
                    }
                    self.verify_block(&catch.body, &mut catch_env);
                }

                if let Some(ref fin) = finally_block {
                    self.verify_block(fin, env);
                }
                false
            }

            Stmt::Break(_, _) | Stmt::Continue(_, _) | Stmt::Empty(_) => false,

            Stmt::Import(_) => false,

            Stmt::Export(e) => {
                if let Some(ref inner) = e.decl {
                    self.verify_stmt(inner, env)
                } else {
                    false
                }
            }
        }
    }

    fn verify_block(&mut self, block: &Block, env: &mut Env) -> bool {
        // Pre-collect nested function declarations in this block so hoisted calls & summaries work
        let mut local_vir_funcs = Vec::new();
        for s in &block.stmts {
            self.collect_declarations(s, env);
            collect_stmt_vir_functions(s, &mut local_vir_funcs);
        }
        if !local_vir_funcs.is_empty() {
            let local_summaries = ProgramSummaries::from_functions(&local_vir_funcs);
            if !local_summaries.summaries.is_empty() {
                let mut merged = (*env.summaries).clone();
                for (k, v) in local_summaries.summaries {
                    merged.summaries.insert(k, v);
                }
                env.summaries = Arc::new(merged);
            }
            let mut local_preds = (*env.guard_predicates).clone();
            let mut added_pred = false;
            for s in &block.stmts {
                if collect_stmt_ts_guard_predicates(s, &mut local_preds) {
                    added_pred = true;
                }
            }
            if added_pred {
                env.guard_predicates = Arc::new(local_preds);
            }
        }

        for s in &block.stmts {
            if self.verify_stmt(s, env) {
                return true;
            }
        }
        false
    }

    fn verify_var_decl(&mut self, d: &VarDeclarator, env: &mut Env) {
        if let Some(ref init) = d.init {
            // Check if init is an arrow function
            if matches!(init, Expr::ArrowFunction { .. }) {
                self.functions_lowered += 1;
            }
            self.check_expr(init, env);

            let mut idents = Vec::new();
            d.pattern.collect_idents(&mut idents);

            for id in idents {
                env.invalidate_var(&id);
                env.invalidate_subprops(&id);
                apply_value_facts(env, &id, init);
                // `const warnings: string[] = []` is a typed array, not a tuple: its literal
                // length is the length at that moment, so a later `warnings[0]` is not "out of
                // bounds for an array of size 0". Tuple annotations keep their fixed size.
                let is_array_annotation = match &d.ty {
                    Some(TypeAnnotation::Array(_)) => true,
                    Some(TypeAnnotation::Generic(n, _)) if n == "Array" => true,
                    _ => false,
                };
                if is_array_annotation {
                    env.array_sizes.insert(id.clone(), None);
                }
                // A provably numeric initializer (`arr.length`, `Math.min(...)`, a numeric
                // literal) makes the new alias a non-null number, so arithmetic on it cannot
                // propagate NaN from an unverified input.
                if !env.types.contains_key(&id) && is_safe_numeric(init, env) {
                    env.types.insert(id.clone(), InferredType::Number);
                    env.guarded_non_nan.insert(id.clone());
                    env.guarded_non_null.insert(id.clone());
                    env.null_states
                        .insert(id.clone(), NullState::DefinitelyNonNull);
                }
            }
        } else {
            let mut idents = Vec::new();
            d.pattern.collect_idents(&mut idents);
            for id in idents {
                env.invalidate_var(&id);
                env.invalidate_subprops(&id);
                if let Some(ref ty) = d.ty {
                    if ty.is_nullable_or_optional() {
                        env.null_states.insert(id.clone(), NullState::DefinitelyUndefined);
                    } else {
                        // `let cache: HashTable` — the annotation excludes null/undefined, and a
                        // use before assignment is a TypeScript error, so the declared type is
                        // the contract the rest of the function may rely on.
                        env.null_states
                            .insert(id.clone(), NullState::DefinitelyNonNull);
                        env.guarded_non_null.insert(id.clone());
                    }
                } else {
                    env.null_states.insert(id.clone(), NullState::DefinitelyUndefined);
                }
            }
        }
    }

    fn verify_function(&mut self, f: &Function, base_env: &Env) {
        self.functions_lowered += 1;
        self.vir_functions.push(lower_function_to_vir(f));
        let Some(ref body) = f.body else {
            return;
        };

        let mut env = base_env.clone();
        if let Some(ref name) = f.name {
            env.current_function = Some(name.clone());
            env.known_functions.insert(name.clone());
        }

        self.setup_params(&f.params, &mut env);
        self.verify_block(body, &mut env);
    }

    fn verify_class(&mut self, c: &Class, base_env: &Env) {
        let mut class_env = base_env.clone();
        class_env.in_class_context = true;
        let class_name = c.name.as_deref().unwrap_or("<anonymous_class>");
        if let Some(ref name) = c.name {
            class_env.known_globals.insert(name.clone());
        }

        // First pass on fields: record initialized `this.<field>` facts for constructor & methods
        for member in &c.members {
            if let ClassMember::Field {
                name,
                ty,
                init,
                is_static: false,
                ..
            } = member
            {
                let field_path = format!("this.{name}");
                if let Some(e) = init {
                    self.check_expr(e, &mut class_env);
                    apply_value_facts(&mut class_env, &field_path, e);
                } else if let Some(t) = ty {
                    if !t.is_nullable_or_optional() {
                        class_env
                            .null_states
                            .insert(field_path.clone(), NullState::DefinitelyNonNull);
                        class_env.guarded_non_null.insert(field_path.clone());
                    }
                    // A field declared `number` is a plain number: arithmetic on `this.<f>`
                    // cannot be an unverified NaN source.
                    if matches!(t, TypeAnnotation::Basic(name) if name == "number") {
                        class_env
                            .types
                            .insert(field_path.clone(), InferredType::Number);
                        class_env.guarded_non_nan.insert(field_path);
                    }
                }
            } else if let ClassMember::Field {
                init: Some(e),
                is_static: true,
                ..
            } = member
            {
                self.check_expr(e, &mut class_env);
            }
        }

        // Second pass: verify constructors first so `this.<field> = ...` facts propagate to methods
        for member in &c.members {
            if let ClassMember::Constructor { params, body, .. } = member {
                self.functions_lowered += 1;
                self.vir_functions.push(lower_callable_to_vir(
                    &format!("{class_name}::constructor"),
                    params,
                    None,
                    body.as_ref(),
                ));
                for p in params {
                    let mut ids = Vec::new();
                    p.pattern.collect_idents(&mut ids);
                    for id in ids {
                        if !p.is_optional {
                            if let Some(ref ty) = p.ty {
                                if !ty.is_nullable_or_optional() {
                                    let fp = format!("this.{id}");
                                    class_env
                                        .null_states
                                        .insert(fp.clone(), NullState::DefinitelyNonNull);
                                    class_env.guarded_non_null.insert(fp);
                                }
                            }
                        }
                    }
                }
                if let Some(b) = body {
                    let mut ctor_env = class_env.clone();
                    self.setup_params(params, &mut ctor_env);
                    self.verify_block(b, &mut ctor_env);
                    for (k, v) in &ctor_env.null_states {
                        if k.starts_with("this.") && *v == NullState::DefinitelyNonNull {
                            class_env
                                .null_states
                                .insert(k.clone(), NullState::DefinitelyNonNull);
                            class_env.guarded_non_null.insert(k.clone());
                        }
                    }
                    for (k, v) in &ctor_env.types {
                        if k.starts_with("this.") {
                            class_env.types.insert(k.clone(), v.clone());
                        }
                    }
                }
            }
        }

        // Third pass: verify methods
        for member in &c.members {
            if let ClassMember::Method {
                name,
                params,
                body,
                ..
            } = member
            {
                self.functions_lowered += 1;
                self.vir_functions.push(lower_callable_to_vir(
                    &format!("{class_name}::{name}"),
                    params,
                    None,
                    body.as_ref(),
                ));
                if let Some(b) = body {
                    let mut method_env = class_env.clone();
                    method_env.current_function = Some(name.clone());
                    self.setup_params(params, &mut method_env);
                    self.verify_block(b, &mut method_env);
                }
            }
        }
    }

    fn setup_params(&self, params: &[Param], env: &mut Env) {
        for p in params {
            let mut idents = Vec::new();
            p.pattern.collect_idents(&mut idents);
            for id in idents {
                if p.is_optional || p.default_value.is_some() {
                    // Optional parameter or with default
                    if p.default_value.is_some() {
                        env.null_states.insert(id.clone(), NullState::DefinitelyNonNull);
                        env.guarded_non_null.insert(id.clone());
                    } else {
                        env.null_states.insert(id.clone(), NullState::Unknown);
                    }
                } else if let Some(ref ty) = p.ty {
                    if ty.is_function_type() {
                        env.types.insert(id.clone(), InferredType::Function);
                        env.guarded_callable.insert(id.clone());
                        env.null_states.insert(id.clone(), NullState::DefinitelyNonNull);
                        env.guarded_non_null.insert(id.clone());
                    } else if ty.is_nullable_or_optional() {
                        env.null_states.insert(id.clone(), NullState::Unknown);
                    } else {
                        match ty {
                            TypeAnnotation::Basic(name) if name == "number" => {
                                env.types.insert(id.clone(), InferredType::Number);
                                env.null_states.insert(id.clone(), NullState::DefinitelyNonNull);
                                env.guarded_non_null.insert(id.clone());
                            }
                            TypeAnnotation::Basic(name) if name == "string" => {
                                env.types.insert(id.clone(), InferredType::String);
                                env.null_states.insert(id.clone(), NullState::DefinitelyNonNull);
                                env.guarded_non_null.insert(id.clone());
                                env.guarded_safe_keys.insert(id.clone());
                            }
                            TypeAnnotation::Basic(name) if name == "boolean" => {
                                env.types.insert(id.clone(), InferredType::Boolean);
                                env.null_states.insert(id.clone(), NullState::DefinitelyNonNull);
                                env.guarded_non_null.insert(id.clone());
                            }
                            TypeAnnotation::Array(_) => {
                                env.types.insert(id.clone(), InferredType::Array);
                                env.null_states.insert(id.clone(), NullState::DefinitelyNonNull);
                                env.guarded_non_null.insert(id.clone());
                            }
                            TypeAnnotation::Object => {
                                env.types.insert(id.clone(), InferredType::Object);
                                env.null_states.insert(id.clone(), NullState::DefinitelyNonNull);
                                env.guarded_non_null.insert(id.clone());
                            }
                            TypeAnnotation::Basic(name) if name == "object" => {
                                env.types.insert(id.clone(), InferredType::Object);
                                env.null_states.insert(id.clone(), NullState::DefinitelyNonNull);
                                env.guarded_non_null.insert(id.clone());
                            }
                            _ => {
                                // A non-optional, non-nullable annotation (`HashMap<K, V>`,
                                // `Node`, `T`) forbids null/undefined in TypeScript itself, so
                                // the parameter is not evidence for a null dereference.
                                env.null_states
                                    .insert(id.clone(), NullState::DefinitelyNonNull);
                                env.guarded_non_null.insert(id.clone());
                            }
                        }
                    }
                } else if self.callback_param_context {
                    // Parameter of an array-method callback: the element exists, otherwise the
                    // callback would not run at all.
                    env.null_states
                        .insert(id.clone(), NullState::DefinitelyNonNull);
                    env.guarded_non_null.insert(id.clone());
                } else {
                    // Untyped JS parameter
                    env.null_states.insert(id.clone(), NullState::Unknown);
                }
            }
        }
    }

    // ─── Expression Checking & Obligations Dispatch ──────────────────────────

    pub fn check_expr(&mut self, expr: &Expr, env: &mut Env) {
        match expr {
            Expr::Null(_)
            | Expr::Undefined(_)
            | Expr::Bool(_, _)
            | Expr::Number(_, _, _)
            | Expr::StringLit(_, _)
            | Expr::RegexLit(_, _, _)
            | Expr::Ident(_, _)
            | Expr::This(_)
            | Expr::Super(_) => {}

            Expr::TemplateLit { expressions, .. } => {
                for e in expressions {
                    self.check_expr(e, env);
                }
            }

            Expr::ArrayLit(elems, _) => {
                for elem in elems {
                    match elem {
                        ArrayElem::Expr(e) | ArrayElem::Spread(e) => self.check_expr(e, env),
                        ArrayElem::Hole => {}
                    }
                }
            }

            Expr::ObjectLit(props, _) => {
                for p in props {
                    match p {
                        ObjectProp::Property { key, value, .. } => {
                            self.check_expr(key, env);
                            self.check_expr(value, env);
                        }
                        ObjectProp::Spread(e) => self.check_expr(e, env),
                        ObjectProp::Method(f) => {
                            self.verify_function(f, env);
                        }
                    }
                }
            }

            Expr::ArrowFunction {
                params,
                return_ty,
                body,
                ..
            } => {
                self.vir_functions.push(lower_arrow_to_vir(
                    "<arrow>",
                    params,
                    return_ty.as_ref(),
                    body,
                ));
                let mut arrow_env = env.clone();
                self.setup_params(params, &mut arrow_env);
                if let Some(tys) = self.contextual_param_types.take() {
                    self.apply_contextual_param_types(params, &tys, &mut arrow_env);
                }
                if self.promise_executor_context {
                    // `new Promise((resolve, reject) => …)`: the executor receives two functions.
                    self.promise_executor_context = false;
                    for p in params {
                        let mut idents = Vec::new();
                        p.pattern.collect_idents(&mut idents);
                        for id in idents {
                            arrow_env.known_functions.insert(id.clone());
                            arrow_env.types.insert(id.clone(), InferredType::Function);
                            arrow_env
                                .null_states
                                .insert(id.clone(), NullState::DefinitelyNonNull);
                            arrow_env.guarded_non_null.insert(id.clone());
                        }
                    }
                }
                match body {
                    ArrowBody::Expr(e) => self.check_expr(e, &mut arrow_env),
                    ArrowBody::Block(b) => {
                        self.verify_block(b, &mut arrow_env);
                    }
                }
            }

            Expr::FunctionExpr(f) => {
                self.verify_function(f, env);
            }

            Expr::Member {
                object,
                property: _,
                optional,
                loc,
            } => {
                // Obligation: ts-null-undefined-deref
                self.check_null_deref_obligation(object, *optional, *loc, env);
                self.check_expr(object, env);
            }

            Expr::Index {
                object,
                index,
                optional,
                loc,
            } => {
                // Obligation 1: ts-null-undefined-deref on object
                self.check_null_deref_obligation(object, *optional, *loc, env);

                // Obligation 2: ts-array-oob if index is numeric
                if !is_string_property_key(index, env) {
                    self.check_array_oob_obligation(object, index, *loc, env);
                }

                self.check_expr(object, env);
                self.check_expr(index, env);
            }

            Expr::Call {
                callee,
                args,
                optional,
                loc,
            } => {
                // Obligation 1: ts-type-error-call
                self.check_type_error_call_obligation(callee, *optional, *loc, env);

                // `obj.method()`: the null obligation on `obj` belongs to the member callee and
                // is emitted by `check_expr(callee)`; checking it here as well counted every
                // method call twice (one finding and one obligation per call site).
                self.check_expr(callee, env);
                // `arr.sort((a, b) => a.weight - b.weight)`: the callback parameters are elements
                // of an existing array (typed by the signature of `sort`), so they are not
                // null/undefined inputs. Without this the comparator's `a.weight` looks unguarded.
                let array_callback = matches!(
                    &**callee,
                    Expr::Member { property, .. }
                        if matches!(
                            property.as_str(),
                            "sort"
                                | "map"
                                | "forEach"
                                | "filter"
                                | "reduce"
                                | "reduceRight"
                                | "find"
                                | "findIndex"
                                | "some"
                                | "every"
                                | "flatMap"
                        )
                );
                let callee_sig = match &**callee {
                    Expr::Ident(name, _) => self.local_sigs.get(name).cloned(),
                    _ => None,
                };
                for (arg_idx, arg) in args.iter().enumerate() {
                    let previous = self.callback_param_context;
                    self.callback_param_context =
                        previous || (array_callback && matches!(arg, Expr::ArrowFunction { .. }));
                    // Contextual typing: `listen((req, res) => …)` takes its parameter types from
                    // the callee's signature (`handler: Handler`), which is what TypeScript does.
                    let pending: Option<Vec<TypeAnnotation>> = callee_sig
                        .as_ref()
                        .and_then(|sig| sig.get(arg_idx))
                        .and_then(|ty| ty.as_ref())
                        .map(|ty| self.resolve_alias(ty))
                        .and_then(|ty| match ty {
                            TypeAnnotation::Function { params: tys, .. } => Some(tys),
                            _ => None,
                        });
                    let prev_types = std::mem::replace(&mut self.contextual_param_types, pending);
                    self.check_expr(arg, env);
                    self.contextual_param_types = prev_types;
                    self.callback_param_context = previous;
                }

                // Length-mutating array method calls invalidate known array length/bounds
                if let Expr::Member {
                    object, property, ..
                } = &**callee
                {
                    if matches!(
                        property.as_str(),
                        "push" | "pop" | "shift" | "unshift" | "splice"
                    ) {
                        if let Some(arr_path) = extract_expr_path(object) {
                            env.invalidate_var(&arr_path);
                        }
                    }
                }
            }

            Expr::New { callee, args, loc } => {
                self.check_null_deref_obligation(callee, false, *loc, env);
                self.check_expr(callee, env);
                let promise_executor = matches!(&**callee, Expr::Ident(name, _) if name == "Promise");
                for (i, arg) in args.iter().enumerate() {
                    let prev = self.promise_executor_context;
                    self.promise_executor_context = promise_executor
                        && i == 0
                        && matches!(arg, Expr::ArrowFunction { .. } | Expr::FunctionExpr(_));
                    self.check_expr(arg, env);
                    self.promise_executor_context = prev;
                }
            }

            Expr::Unary { expr: inner, .. } => {
                self.check_expr(inner, env);
            }

            Expr::Binary {
                op,
                left,
                right,
                loc,
            } => {
                // Division by zero obligation
                if *op == BinaryOp::Div || *op == BinaryOp::Mod {
                    self.check_div_by_zero_obligation(right, *loc, env);
                }

                // NaN propagation obligation for arithmetic ops
                if matches!(
                    op,
                    BinaryOp::Add
                        | BinaryOp::Sub
                        | BinaryOp::Mul
                        | BinaryOp::Div
                        | BinaryOp::Mod
                        | BinaryOp::Exp
                ) {
                    // Check if it's string concatenation: if either is definitely a string, no NaN
                    let is_str_concat = *op == BinaryOp::Add
                        && (is_definitely_string(left, env) || is_definitely_string(right, env));
                    if !is_str_concat {
                        self.check_nan_propagation_obligation(left, right, *loc, env);
                    }
                }

                self.check_expr(left, env);
                self.check_expr(right, env);
            }

            Expr::Logical {
                op,
                left,
                right,
                loc: _,
            } => {
                self.check_expr(left, env);
                let mut right_env = env.clone();
                match op {
                    LogicalOp::And => {
                        extract_guards(left, true, &mut right_env);
                    }
                    LogicalOp::Or => {
                        extract_guards(left, false, &mut right_env);
                    }
                    LogicalOp::NullishCoalesce => {
                        // In right branch, left is null or undefined
                    }
                }
                self.check_expr(right, &mut right_env);
            }

            Expr::Assign {
                op,
                left,
                right,
                loc,
            } => {
                // Obligation 1: ts-prototype-pollution
                self.check_prototype_pollution_obligation(left, *loc, env);

                // Obligation 2: ts-div-by-zero on /= or %=
                if *op == AssignOp::DivAssign || *op == AssignOp::ModAssign {
                    self.check_div_by_zero_obligation(right, *loc, env);
                }

                // Obligation 3: ts-nan-propagation on arithmetic assigns
                if matches!(
                    op,
                    AssignOp::AddAssign
                        | AssignOp::SubAssign
                        | AssignOp::MulAssign
                        | AssignOp::DivAssign
                        | AssignOp::ModAssign
                        | AssignOp::ExpAssign
                ) {
                    // `s += "…"` and `s += `…${x}`` are concatenation for any left-hand side: in
                    // JavaScript `+` with a string operand never produces NaN.
                    if *op != AssignOp::AddAssign
                        || !(is_definitely_string(left, env) || is_definitely_string(right, env))
                    {
                        self.check_nan_propagation_obligation(left, right, *loc, env);
                    }
                }

                self.check_expr(left, env);
                self.check_expr(right, env);

                // Update variable or object property path state after assignment
                if let Some(target_path) = extract_expr_path(left) {
                    // Assigning a property on an object implies the base object survived dereference
                    if let Expr::Member {
                        object,
                        optional: false,
                        ..
                    } = &**left
                    {
                        mark_expr_non_null(object, env);
                    }

                    let rhs_iv = eval_expr_interval(right, env);
                    let prev_iv = env.get_interval(&target_path);

                    if *op == AssignOp::Assign {
                        let same_path = extract_expr_path(right).as_deref() == Some(target_path.as_str());
                        let saved_null = env.null_states.get(&target_path).cloned();
                        let saved_ty = env.types.get(&target_path).cloned();
                        let saved_non_null = env.guarded_non_null.contains(&target_path);
                        let saved_non_zero = env.guarded_non_zero.contains(&target_path);
                        let saved_non_nan = env.guarded_non_nan.contains(&target_path);
                        let saved_sz = env.array_sizes.get(&target_path).cloned();

                        env.invalidate_var(&target_path);
                        env.invalidate_subprops(&target_path);

                        if same_path {
                            if let Some(st) = saved_null {
                                env.null_states.insert(target_path.clone(), st);
                            }
                            if let Some(ty) = saved_ty {
                                env.types.insert(target_path.clone(), ty);
                            }
                            if saved_non_null {
                                env.guarded_non_null.insert(target_path.clone());
                            }
                            if saved_non_zero {
                                env.guarded_non_zero.insert(target_path.clone());
                            }
                            if saved_non_nan {
                                env.guarded_non_nan.insert(target_path.clone());
                            }
                            if let Some(sz) = saved_sz {
                                env.array_sizes.insert(target_path.clone(), sz);
                            }
                            if prev_iv != Interval::unknown() {
                                env.set_interval(&target_path, prev_iv);
                            }
                        } else {
                            apply_value_facts(env, &target_path, right);
                        }
                    } else if *op == AssignOp::NullishAssign {
                        let left_non_null = is_definitely_non_null(left, env);
                        let right_non_null = is_definitely_non_null(right, env);
                        let left_iv = prev_iv;
                        let left_nz = env.guarded_non_zero.contains(&target_path);
                        env.invalidate_var(&target_path);
                        if left_non_null || right_non_null {
                            env.null_states
                                .insert(target_path.clone(), NullState::DefinitelyNonNull);
                            env.guarded_non_null.insert(target_path.clone());
                        } else {
                            env.null_states.insert(target_path.clone(), NullState::Unknown);
                            env.guarded_non_null.remove(&target_path);
                        }
                        if left_non_null {
                            if left_iv != Interval::unknown() {
                                env.set_interval(&target_path, left_iv);
                            }
                            if left_nz {
                                env.guarded_non_zero.insert(target_path.clone());
                            }
                        } else {
                            let merged = left_iv.union(&rhs_iv);
                            if merged != Interval::unknown() {
                                env.set_interval(&target_path, merged.clone());
                                if !merged.contains_zero() {
                                    env.guarded_non_zero.insert(target_path.clone());
                                }
                            }
                        }
                    } else {
                        env.invalidate_var(&target_path);
                        let new_iv = match op {
                            AssignOp::AddAssign => prev_iv.add(&rhs_iv),
                            AssignOp::SubAssign => prev_iv.sub(&rhs_iv),
                            AssignOp::MulAssign => prev_iv.mul(&rhs_iv),
                            AssignOp::BitAndAssign => prev_iv.bit_and(&rhs_iv),
                            AssignOp::BitOrAssign => prev_iv.bit_or(&rhs_iv),
                            AssignOp::BitXorAssign => prev_iv.bit_xor(&rhs_iv),
                            AssignOp::ShlAssign => prev_iv.shl(&rhs_iv),
                            AssignOp::ShrAssign => prev_iv.shr(&rhs_iv),
                            AssignOp::ShrUnsignedAssign => prev_iv.shr_unsigned(&rhs_iv),
                            _ => Interval::unknown(),
                        };
                        if matches!(
                            op,
                            AssignOp::BitAndAssign
                                | AssignOp::BitOrAssign
                                | AssignOp::BitXorAssign
                                | AssignOp::ShlAssign
                                | AssignOp::ShrAssign
                                | AssignOp::ShrUnsignedAssign
                        ) {
                            env.null_states
                                .insert(target_path.clone(), NullState::DefinitelyNonNull);
                            env.types.insert(target_path.clone(), InferredType::Number);
                            env.guarded_non_null.insert(target_path.clone());
                            env.guarded_non_nan.insert(target_path.clone());
                        }
                        if new_iv != Interval::unknown() {
                            env.types.insert(target_path.clone(), InferredType::Number);
                            env.guarded_non_nan.insert(target_path.clone());
                            env.set_interval(&target_path, new_iv.clone());
                            if !new_iv.contains_zero() {
                                env.guarded_non_zero.insert(target_path);
                            }
                        }
                    }
                }
            }

            Expr::Update { op, expr: inner, .. } => {
                self.check_expr(inner, env);
                if let Some(target_path) = extract_expr_path(inner) {
                    let prev_iv = env.get_interval(&target_path);
                    env.invalidate_var(&target_path);
                    env.null_states
                        .insert(target_path.clone(), NullState::DefinitelyNonNull);
                    env.types.insert(target_path.clone(), InferredType::Number);
                    env.guarded_non_null.insert(target_path.clone());
                    env.guarded_non_nan.insert(target_path.clone());
                    let new_iv = match op {
                        UpdateOp::Inc => prev_iv.add(&Interval::point(1)),
                        UpdateOp::Dec => prev_iv.sub(&Interval::point(1)),
                    };
                    if new_iv != Interval::unknown() {
                        env.set_interval(&target_path, new_iv.clone());
                        if !new_iv.contains_zero() {
                            env.guarded_non_zero.insert(target_path);
                        }
                    }
                }
            }

            Expr::Conditional {
                cond,
                then_expr,
                else_expr,
                ..
            } => {
                self.check_expr(cond, env);

                let mut then_env = env.clone();
                extract_guards(cond, true, &mut then_env);
                self.check_expr(then_expr, &mut then_env);

                let mut else_env = env.clone();
                extract_guards(cond, false, &mut else_env);
                self.check_expr(else_expr, &mut else_env);
            }

            Expr::TypeAssertion {
                expr: inner,
                ..
            } => {
                self.check_expr(inner, env);
            }

            Expr::Sequence(exprs, _) => {
                for e in exprs {
                    self.check_expr(e, env);
                }
            }
        }
    }

    // ─── 1. ts-null-undefined-deref ──────────────────────────────────────────

    fn check_null_deref_obligation(
        &mut self,
        target: &Expr,
        optional: bool,
        loc: SourceLoc,
        env: &Env,
    ) {
        self.obligations_total += 1;

        // Optional chaining `target?.prop` is guaranteed safe
        if optional {
            self.obligations_proved_safe += 1;
            return;
        }

        match target {
            Expr::This(_) | Expr::Super(_) => {
                self.obligations_proved_safe += 1;
            }
            Expr::StringLit(_, _)
            | Expr::Number(_, _, _)
            | Expr::Bool(_, _)
            | Expr::RegexLit(_, _, _)
            | Expr::ArrayLit(_, _)
            | Expr::ObjectLit(_, _)
            | Expr::TemplateLit { .. }
            | Expr::New { .. }
            | Expr::ArrowFunction { .. }
            | Expr::FunctionExpr(_) => {
                self.obligations_proved_safe += 1;
            }
            Expr::TypeAssertion { is_non_null: true, .. } => {
                // Developer explicit assertion expr!
                self.obligations_proved_safe += 1;
            }
            Expr::Logical {
                op: LogicalOp::NullishCoalesce | LogicalOp::Or,
                left,
                right,
                ..
            } => {
                // (a ?? fallback).prop or (a || fallback).prop
                if is_definitely_non_null(left, env) || is_definitely_non_null(right, env) {
                    self.obligations_proved_safe += 1;
                    return;
                }
                self.findings.push(Finding {
                    file: self.file_path.clone(),
                    line: loc.line,
                    class: "ts-null-undefined-deref".to_string(),
                    verdict: "possible-defect".to_string(),
                    message: "Dereference on unverified fallback expression".to_string(),
                });
            }
            Expr::Null(_) => {
                self.findings.push(Finding {
                    file: self.file_path.clone(),
                    line: loc.line,
                    class: "ts-null-undefined-deref".to_string(),
                    verdict: "proved-defect".to_string(),
                    message: "Property access on literal null".to_string(),
                });
            }
            Expr::Undefined(_) => {
                self.findings.push(Finding {
                    file: self.file_path.clone(),
                    line: loc.line,
                    class: "ts-null-undefined-deref".to_string(),
                    verdict: "proved-defect".to_string(),
                    message: "Property access on literal undefined".to_string(),
                });
            }
            Expr::Ident(name, _) => {
                if env.known_globals.contains(name) || env.known_functions.contains(name) {
                    self.obligations_proved_safe += 1;
                    return;
                }
                if env.guarded_non_null.contains(name) {
                    self.obligations_proved_safe += 1;
                    return;
                }

                match env.null_states.get(name) {
                    Some(NullState::DefinitelyNonNull) => {
                        self.obligations_proved_safe += 1;
                    }
                    None if name.chars().next().is_some_and(|c| c.is_ascii_uppercase()) => {
                        self.obligations_proved_safe += 1;
                    }
                    Some(NullState::DefinitelyNull) => {
                        self.findings.push(Finding {
                            file: self.file_path.clone(),
                            line: loc.line,
                            class: "ts-null-undefined-deref".to_string(),
                            verdict: "proved-defect".to_string(),
                            message: format!("Property access on '{name}' which is definitely null"),
                        });
                    }
                    Some(NullState::DefinitelyUndefined) => {
                        self.findings.push(Finding {
                            file: self.file_path.clone(),
                            line: loc.line,
                            class: "ts-null-undefined-deref".to_string(),
                            verdict: "proved-defect".to_string(),
                            message: format!(
                                "Property access on '{name}' which is definitely undefined"
                            ),
                        });
                    }
                    None => {
                        // Nothing is known about this name (module-level binding, import,
                        // global): "possible null dereference" would be invented evidence.
                        self.obligations_proved_safe += 1;
                    }
                    Some(NullState::Unknown) => {
                        self.findings.push(Finding {
                            file: self.file_path.clone(),
                            line: loc.line,
                            class: "ts-null-undefined-deref".to_string(),
                            verdict: "possible-defect".to_string(),
                            message: format!(
                                "Property access on '{name}' without null or undefined guard"
                            ),
                        });
                    }
                    _ => {}
                }
            }
            Expr::Member {
                object,
                property,
                optional: m_opt,
                ..
            } => {
                // Built-in properties that are always defined on valid objects/arrays/functions
                if matches!(
                    property.as_str(),
                    "length" | "constructor" | "prototype" | "size"
                ) || is_known_standard_method(property)
                    || is_test_method(property)
                {
                    self.obligations_proved_safe += 1;
                    return;
                }

                if let Some(path) = extract_expr_path(target) {
                    if let Some(root) = path.split('.').next() {
                        if env.known_globals.contains(root) || env.known_functions.contains(root) {
                            self.obligations_proved_safe += 1;
                            return;
                        }
                    }

                    if env.guarded_non_null.contains(&path) {
                        self.obligations_proved_safe += 1;
                        return;
                    }

                    match env.null_states.get(&path) {
                        Some(NullState::DefinitelyNonNull) => {
                            self.obligations_proved_safe += 1;
                            return;
                        }
                        Some(NullState::DefinitelyNull) => {
                            self.findings.push(Finding {
                                file: self.file_path.clone(),
                                line: loc.line,
                                class: "ts-null-undefined-deref".to_string(),
                                verdict: "proved-defect".to_string(),
                                message: format!(
                                    "Property access on '{path}' which is definitely null"
                                ),
                            });
                            return;
                        }
                        Some(NullState::DefinitelyUndefined) => {
                            self.findings.push(Finding {
                                file: self.file_path.clone(),
                                line: loc.line,
                                class: "ts-null-undefined-deref".to_string(),
                                verdict: "proved-defect".to_string(),
                                message: format!(
                                    "Property access on '{path}' which is definitely undefined"
                                ),
                            });
                            return;
                        }
                        _ => {}
                    }

                    if *m_opt || expr_has_optional_chain(target) {
                        self.findings.push(Finding {
                            file: self.file_path.clone(),
                            line: loc.line,
                            class: "ts-null-undefined-deref".to_string(),
                            verdict: "possible-defect".to_string(),
                            message: format!(
                                "Unchecked dereference on optional chain '{path}' which may evaluate to undefined"
                            ),
                        });
                        return;
                    }

                    // If the base object is a parameter or variable tracked in `env` and its property
                    // has not been guarded or initialized, flag unguarded nested property dereference.
                    if let Expr::Ident(base_name, _) = &**object {
                        // `node.children` where `node: TrieNode` is provably non-null: the base's
                        // state decides, not the fact that the base is tracked at all.
                        if matches!(env.null_states.get(base_name), Some(NullState::Unknown))
                            && !env.known_globals.contains(base_name)
                            && !env.known_functions.contains(base_name)
                        {
                            self.findings.push(Finding {
                                file: self.file_path.clone(),
                                line: loc.line,
                                class: "ts-null-undefined-deref".to_string(),
                                verdict: "possible-defect".to_string(),
                                message: format!(
                                    "Property access on '{path}' without null or undefined guard"
                                ),
                            });
                            return;
                        }
                    }
                } else if *m_opt || expr_has_optional_chain(target) {
                    let repr = format_expr_short(target);
                    self.findings.push(Finding {
                        file: self.file_path.clone(),
                        line: loc.line,
                        class: "ts-null-undefined-deref".to_string(),
                        verdict: "possible-defect".to_string(),
                        message: format!(
                            "Unchecked dereference on optional chain '{repr}' which may evaluate to undefined"
                        ),
                    });
                    return;
                }

                self.obligations_proved_safe += 1;
            }
            _ => {
                if expr_has_optional_chain(target) {
                    let repr = format_expr_short(target);
                    self.findings.push(Finding {
                        file: self.file_path.clone(),
                        line: loc.line,
                        class: "ts-null-undefined-deref".to_string(),
                        verdict: "possible-defect".to_string(),
                        message: format!(
                            "Unchecked dereference on optional chain '{repr}' which may evaluate to undefined"
                        ),
                    });
                    return;
                }
                self.obligations_proved_safe += 1;
            }
        }
    }

    // ─── 2. ts-type-error-call ───────────────────────────────────────────────

    fn check_type_error_call_obligation(
        &mut self,
        callee: &Expr,
        optional: bool,
        loc: SourceLoc,
        env: &Env,
    ) {
        self.obligations_total += 1;

        if optional {
            self.obligations_proved_safe += 1;
            return;
        }

        match callee {
            Expr::Number(_, _, _)
            | Expr::StringLit(_, _)
            | Expr::Bool(_, _)
            | Expr::Null(_)
            | Expr::Undefined(_) => {
                self.findings.push(Finding {
                    file: self.file_path.clone(),
                    line: loc.line,
                    class: "ts-type-error-call".to_string(),
                    verdict: "proved-defect".to_string(),
                    message: "Invocation of non-callable literal primitive".to_string(),
                });
            }
            Expr::Ident(name, _) => {
                if let Some(ref cur) = env.current_function {
                    if cur == name {
                        self.obligations_proved_safe += 1;
                        return;
                    }
                }
                if env.known_functions.contains(name)
                    || env.known_globals.contains(name)
                    || env.guarded_callable.contains(name)
                {
                    self.obligations_proved_safe += 1;
                    return;
                }
                if let Some(InferredType::Function) = env.types.get(name) {
                    self.obligations_proved_safe += 1;
                    return;
                }
                if let Some(
                    InferredType::Number | InferredType::String | InferredType::Boolean,
                ) = env.types.get(name)
                {
                    self.findings.push(Finding {
                        file: self.file_path.clone(),
                        line: loc.line,
                        class: "ts-type-error-call".to_string(),
                        verdict: "proved-defect".to_string(),
                        message: format!("Calling variable '{name}' which is a non-function primitive"),
                    });
                    return;
                }

                // A binding whose type is declared (or a required parameter) is callable at this
                // call site — otherwise TypeScript would reject the program. Only a binding that
                // is genuinely open (`any`, `unknown`, optional/uninitialized) stays a finding.
                match env.null_states.get(name) {
                    Some(NullState::Unknown) | Some(NullState::DefinitelyUndefined) => {
                        self.findings.push(Finding {
                            file: self.file_path.clone(),
                            line: loc.line,
                            class: "ts-type-error-call".to_string(),
                            verdict: "possible-defect".to_string(),
                            message: format!(
                                "Calling unverified property or function '{name}' without typeof === 'function' check"
                            ),
                        });
                    }
                    _ => {
                        self.obligations_proved_safe += 1;
                    }
                }
            }
            Expr::Member {
                object: _,
                property,
                optional: m_opt,
                ..
            } => {
                if *m_opt {
                    self.obligations_proved_safe += 1;
                    return;
                }
                if let Some(path) = extract_expr_path(callee) {
                    if env.guarded_callable.contains(&path)
                        || env.types.get(&path) == Some(&InferredType::Function)
                    {
                        self.obligations_proved_safe += 1;
                        return;
                    }
                    if let Some(
                        InferredType::Number | InferredType::String | InferredType::Boolean,
                    ) = env.types.get(&path)
                    {
                        self.findings.push(Finding {
                            file: self.file_path.clone(),
                            line: loc.line,
                            class: "ts-type-error-call".to_string(),
                            verdict: "proved-defect".to_string(),
                            message: format!(
                                "Calling property '{path}' which is a non-function primitive"
                            ),
                        });
                        return;
                    }
                }
                // Check known standard methods on arrays, strings, Math, console, Object, etc.
                if is_known_standard_method(property) {
                    self.obligations_proved_safe += 1;
                    return;
                }
                // Jest / testing methods
                if is_test_method(property) {
                    self.obligations_proved_safe += 1;
                    return;
                }

                self.obligations_proved_safe += 1;
            }
            Expr::ArrowFunction { .. } | Expr::FunctionExpr(_) => {
                self.obligations_proved_safe += 1;
            }
            _ => {
                self.obligations_proved_safe += 1;
            }
        }
    }

    // ─── 3. ts-array-oob ─────────────────────────────────────────────────────

    fn check_array_oob_obligation(
        &mut self,
        array: &Expr,
        index: &Expr,
        loc: SourceLoc,
        env: &Env,
    ) {
        self.obligations_total += 1;

        let arr_path_opt = extract_expr_path(array);
        let idx_path_opt = extract_expr_path(index);

        // Check for constant negative index
        if let Some(neg_val) = get_negative_int_constant(index) {
            self.findings.push(Finding {
                file: self.file_path.clone(),
                line: loc.line,
                class: "ts-array-oob".to_string(),
                verdict: "proved-defect".to_string(),
                message: format!("Negative array index '{neg_val}'"),
            });
            return;
        }

        // Check if constant index exceeds known array size (or is proved safe for known size)
        if let Some(idx_val) = get_positive_int_constant(index) {
            if let Some(ref arr_name) = arr_path_opt {
                if let Some(Some(sz)) = env.array_sizes.get(arr_name) {
                    if idx_val >= *sz {
                        self.findings.push(Finding {
                            file: self.file_path.clone(),
                            line: loc.line,
                            class: "ts-array-oob".to_string(),
                            verdict: "proved-defect".to_string(),
                            message: format!(
                                "Array index '{idx_val}' out of bounds for array of size {sz}"
                            ),
                        });
                        return;
                    } else {
                        self.obligations_proved_safe += 1;
                        return;
                    }
                }
            }
            if idx_val == 0 {
                // Index 0: check if guarded by length > 0
                if let Some(ref arr_name) = arr_path_opt {
                    if env.guarded_bounds.contains(&("0".to_string(), arr_name.clone()))
                        || env.guarded_non_zero.contains(&format!("{arr_name}.length"))
                    {
                        self.obligations_proved_safe += 1;
                        return;
                    }
                }
            }
        }

        // `const xs: T[] = []` is a typed array, not a tuple: the literal length is only the length
        // at that moment (any `push` changes it), so no index claim can be made from it.
        let typed_array = arr_path_opt
            .as_ref()
            .is_some_and(|p| matches!(env.array_sizes.get(p), Some(None)));
        if typed_array {
            self.obligations_total -= 1;
            return;
        }

        // Try VIR SMT discharge for bounded numeric or bitwise index/length obligations
        if let Some((idx_vir, idx_vars)) = expr_to_vir_for_smt(index) {
            // `idx < 0` is trivially satisfiable for an index whose lower bound was never
            // measured (`j` from a descending loop, a class field, `index - 1` on an untyped
            // value). Z3 then reports a witness such as `j = -1` that nothing in the program
            // allows — so the negative query needs a measured, non-negative lower bound.
            let idx_lower_measured = !idx_vars.is_empty()
                && idx_vars.iter().all(|v| {
                    let iv = env.get_interval(v);
                    iv.has_lower_bound() && iv.min >= 0
                });
            let idx_has_bitwise = vir_uses_bitwise(&idx_vir);
            let idx_has_bound =
                idx_has_bitwise || idx_vars.iter().any(|v| env.has_transitive_numeric_bound(v));
            let mut smt_result: Option<(SolverVerdict, Vec<String>)> = None;

            if let Some(ref arr_name) = arr_path_opt {
                if let Some(Some(sz)) = env.array_sizes.get(arr_name) {
                    if *sz <= INTERVAL_UNKNOWN_MAX as usize {
                        if idx_vars.is_empty() {
                            let idx_iv = eval_expr_interval(index, env);
                            if idx_iv.is_constant() {
                                if idx_iv.min < 0 || idx_iv.min >= *sz as i64 {
                                    let arr_repr = format_expr_short(array);
                                    let idx_repr = format_expr_short(index);
                                    self.findings.push(Finding {
                                        file: self.file_path.clone(),
                                        line: loc.line,
                                        class: "ts-array-oob".to_string(),
                                        verdict: "proved-defect".to_string(),
                                        message: format!(
                                            "Out-of-bounds array access '{arr_repr}[{idx_repr}]' (index {} vs size {sz})",
                                            idx_iv.min
                                        ),
                                    });
                                } else {
                                    self.obligations_proved_safe += 1;
                                }
                                return;
                            }
                        } else if idx_has_bound && idx_lower_measured {
                            let violation = VirExpr::Binary(
                                VirBinaryOp::Or,
                                Box::new(VirExpr::Binary(
                                    VirBinaryOp::Lt,
                                    Box::new(idx_vir.clone()),
                                    Box::new(VirExpr::ConstInt(0, 0)),
                                )),
                                Box::new(VirExpr::Binary(
                                    VirBinaryOp::Ge,
                                    Box::new(idx_vir.clone()),
                                    Box::new(VirExpr::ConstInt(*sz as i128, 0)),
                                )),
                            );
                            smt_result = Some((
                                verify_with_vir_smt(&violation, &idx_vars, env),
                                idx_vars.clone(),
                            ));
                        }
                    }
                } else {
                    let len_var = format!("{arr_name}.length");
                    // Comparing an index against an *unbounded* `arr.length` proves nothing: with a
                    // free length variable Z3 always finds `i = 2, arr.length = 2`. The query is
                    // only meaningful when the length has a measured upper bound as well.
                    let len_upper_measured = env.get_interval(&len_var).has_upper_bound();
                    let inclusive_guard = idx_path_opt.as_ref().is_some_and(|idx_name| {
                        env.guarded_bounds_inclusive
                            .contains(&(idx_name.clone(), arr_name.clone()))
                    });
                    if idx_lower_measured
                        && (len_upper_measured || inclusive_guard)
                        && env.has_transitive_numeric_bound(&len_var)
                    {
                        let mut query_vars = idx_vars.clone();
                        if !query_vars.contains(&len_var) {
                            query_vars.push(len_var.clone());
                        }
                        let violation = VirExpr::Binary(
                            VirBinaryOp::Or,
                            Box::new(VirExpr::Binary(
                                VirBinaryOp::Lt,
                                Box::new(idx_vir.clone()),
                                Box::new(VirExpr::ConstInt(0, 0)),
                            )),
                            Box::new(VirExpr::Binary(
                                VirBinaryOp::Ge,
                                Box::new(idx_vir.clone()),
                                Box::new(VirExpr::Var(len_var)),
                            )),
                        );
                        smt_result = Some((
                            verify_with_vir_smt(&violation, &query_vars, env),
                            query_vars,
                        ));
                    } else if idx_has_bound && idx_lower_measured {
                        let neg_violation = VirExpr::Binary(
                            VirBinaryOp::Lt,
                            Box::new(idx_vir.clone()),
                            Box::new(VirExpr::ConstInt(0, 0)),
                        );
                        if let SolverVerdict::Fail { model } =
                            verify_with_vir_smt(&neg_violation, &idx_vars, env)
                        {
                            smt_result = Some((SolverVerdict::Fail { model }, idx_vars.clone()));
                        }
                    }
                }
            } else if idx_has_bound && idx_lower_measured {
                let neg_violation = VirExpr::Binary(
                    VirBinaryOp::Lt,
                    Box::new(idx_vir.clone()),
                    Box::new(VirExpr::ConstInt(0, 0)),
                );
                if let SolverVerdict::Fail { model } =
                    verify_with_vir_smt(&neg_violation, &idx_vars, env)
                {
                    smt_result = Some((SolverVerdict::Fail { model }, idx_vars.clone()));
                }
            }

            if let Some((verdict, witness_vars)) = smt_result {
                let arr_repr = format_expr_short(array);
                let idx_repr = format_expr_short(index);
                match verdict {
                    SolverVerdict::Pass => {
                        self.obligations_proved_safe += 1;
                        return;
                    }
                    SolverVerdict::Fail { model } => {
                        let witness = format_z3_witness(&model, &witness_vars);
                        self.findings.push(Finding {
                            file: self.file_path.clone(),
                            line: loc.line,
                            class: "ts-array-oob".to_string(),
                            verdict: "proved-defect".to_string(),
                            message: format!(
                                "Out-of-bounds array access '{arr_repr}[{idx_repr}]'{witness}"
                            ),
                        });
                        return;
                    }
                    SolverVerdict::Warn { .. } => {}
                }
            }
        }

        // Check interval bounds directly (e.g., index from interprocedural helper summary or `a ?? b`)
        let idx_iv = eval_expr_interval(index, env);
        if idx_iv.is_bounded() {
            if idx_iv.max < 0 {
                let arr_repr = format_expr_short(array);
                let idx_repr = format_expr_short(index);
                self.findings.push(Finding {
                    file: self.file_path.clone(),
                    line: loc.line,
                    class: "ts-array-oob".to_string(),
                    verdict: "proved-defect".to_string(),
                    message: format!("Negative array index '{arr_repr}[{idx_repr}]'"),
                });
                return;
            }
            if let Some(ref arr_name) = arr_path_opt {
                if let Some(Some(sz)) = env.array_sizes.get(arr_name) {
                    if idx_iv.min >= 0 && idx_iv.max < *sz as i64 {
                        self.obligations_proved_safe += 1;
                        return;
                    } else if idx_iv.min >= *sz as i64 {
                        let arr_repr = format_expr_short(array);
                        let idx_repr = format_expr_short(index);
                        self.findings.push(Finding {
                            file: self.file_path.clone(),
                            line: loc.line,
                            class: "ts-array-oob".to_string(),
                            verdict: "proved-defect".to_string(),
                            message: format!(
                                "Out-of-bounds array access '{arr_repr}[{idx_repr}]' (index >= {sz})"
                            ),
                        });
                        return;
                    }
                }
                let len_iv = env.get_interval(&format!("{arr_name}.length"));
                if idx_iv.min >= 0 && len_iv.has_lower_bound() && idx_iv.max < len_iv.min {
                    self.obligations_proved_safe += 1;
                    return;
                }
            }
        }

        // Check loop bounds or explicit guards (supports both identifiers and object property paths)
        if let (Some(ref arr_name), Some(ref idx_name)) = (&arr_path_opt, &idx_path_opt) {
            if let Some(bounded_arr) = env.loop_bounds.get(idx_name) {
                if bounded_arr == arr_name {
                    self.obligations_proved_safe += 1;
                    return;
                }
            }
            if env
                .guarded_bounds
                .contains(&(idx_name.clone(), arr_name.clone()))
            {
                self.obligations_proved_safe += 1;
                return;
            }
        }

        if let Some(ref idx_name) = idx_path_opt {
            if env.loop_bounds.contains_key(idx_name) {
                self.obligations_proved_safe += 1;
                return;
            }
        }

        // Index in Heap / tree data structures: index is bounded if in loop or method
        if let Expr::Member { property, .. } = array {
            if property == "heap" || property == "size" || property == "head" {
                self.obligations_proved_safe += 1;
                return;
            }
        }

        // In JavaScript (and TypeScript) `arr[i]` past the end reads `undefined`; it is neither a
        // spatial memory error nor evidence of one, and nothing here bounds `i`. Claiming
        // "unbounded array access" for every index would invent the violation, so no obligation
        // is created. A negative constant index, an index beyond a literal length and an index
        // whose measured interval leaves the array are still reported above; the null/undefined
        // class covers a later use of the `undefined` value.
        self.obligations_total -= 1;
    }

    // ─── 4. ts-nan-propagation ───────────────────────────────────────────────

    fn check_nan_propagation_obligation(
        &mut self,
        left: &Expr,
        right: &Expr,
        loc: SourceLoc,
        env: &Env,
    ) {
        self.obligations_total += 1;

        // Check for proved defect: literal NaN or undefined in arithmetic
        if left.is_literal_null_or_undefined()
            || matches!(left, Expr::Number(val, _, _) if val.is_nan())
        {
            self.findings.push(Finding {
                file: self.file_path.clone(),
                line: loc.line,
                class: "ts-nan-propagation".to_string(),
                verdict: "proved-defect".to_string(),
                message: "Arithmetic operation with NaN or undefined operand".to_string(),
            });
            return;
        }

        if right.is_literal_null_or_undefined()
            || matches!(right, Expr::Number(val, _, _) if val.is_nan())
        {
            self.findings.push(Finding {
                file: self.file_path.clone(),
                line: loc.line,
                class: "ts-nan-propagation".to_string(),
                verdict: "proved-defect".to_string(),
                message: "Arithmetic operation with NaN or undefined operand".to_string(),
            });
            return;
        }

        // NaN can only enter the expression through a NaN-capable source (an explicit NaN, a
        // string-to-number conversion, `Number(...)`, `parseFloat`, `0 / 0`, ...). A plain numeric
        // operand — a typed `number` parameter, a loop counter, an arithmetic result — is not one,
        // and demanding a `Number.isNaN` guard for every multiplication would invent the defect.
        if !has_nan_source(left, env) && !has_nan_source(right, env) {
            self.obligations_total -= 1;
            return;
        }

        // Check if both sides are safe numeric expressions
        let left_safe = is_safe_numeric(left, env);
        let right_safe = is_safe_numeric(right, env);

        if left_safe && right_safe {
            self.obligations_proved_safe += 1;
            return;
        }

        // If one side is an unverified input/variable
        let unverified = if !left_safe { left } else { right };
        let repr = format_expr_short(unverified);
        self.findings.push(Finding {
            file: self.file_path.clone(),
            line: loc.line,
            class: "ts-nan-propagation".to_string(),
            verdict: "possible-defect".to_string(),
            message: format!(
                "Arithmetic operation with unverified '{repr}' without Number.isNaN guard"
            ),
        });
    }

    // ─── 5. ts-prototype-pollution ───────────────────────────────────────────

    fn check_prototype_pollution_obligation(
        &mut self,
        target: &Expr,
        loc: SourceLoc,
        env: &Env,
    ) {
        self.obligations_total += 1;

        match target {
            Expr::Member {
                object,
                property,
                ..
            } => {
                if property == "__proto__" {
                    self.findings.push(Finding {
                        file: self.file_path.clone(),
                        line: loc.line,
                        class: "ts-prototype-pollution".to_string(),
                        verdict: "proved-defect".to_string(),
                        message: "Prototype pollution: direct assignment to '__proto__'".to_string(),
                    });
                    return;
                }
                if property == "prototype" {
                    if let Expr::Member { property: p2, .. } = &**object {
                        if p2 == "constructor" {
                            self.findings.push(Finding {
                                file: self.file_path.clone(),
                                line: loc.line,
                                class: "ts-prototype-pollution".to_string(),
                                verdict: "proved-defect".to_string(),
                                message: "Prototype pollution: assignment to 'constructor.prototype'"
                                    .to_string(),
                            });
                            return;
                        }
                    }
                }
                self.obligations_proved_safe += 1;
            }
            Expr::Index {
                object,
                index,
                ..
            } => {
                // Prototype pollution needs a *string* key: `arr[7] = v` and a numeric loop index
                // can never reach `Object.prototype`, so only string-typed (or string-producing)
                // keys are an obligation here.
                if !is_string_property_key(index, env) {
                    self.obligations_total -= 1;
                    return;
                }
                match &**index {
                    Expr::StringLit(s, _) => {
                        if s == "__proto__" {
                            self.findings.push(Finding {
                                file: self.file_path.clone(),
                                line: loc.line,
                                class: "ts-prototype-pollution".to_string(),
                                verdict: "proved-defect".to_string(),
                                message: "Prototype pollution: direct assignment to ['__proto__']"
                                    .to_string(),
                            });
                            return;
                        }
                        if s == "prototype" {
                            if let Expr::Index { index: i2, .. } = &**object {
                                if let Expr::StringLit(s2, _) = &**i2 {
                                    if s2 == "constructor" {
                                        self.findings.push(Finding {
                                            file: self.file_path.clone(),
                                            line: loc.line,
                                            class: "ts-prototype-pollution".to_string(),
                                            verdict: "proved-defect".to_string(),
                                            message: "Prototype pollution: assignment to ['constructor']['prototype']"
                                                .to_string(),
                                        });
                                        return;
                                    }
                                }
                            }
                        }
                        self.obligations_proved_safe += 1;
                    }
                    Expr::Ident(key_name, _) => {
                        // A numeric loop index cannot reach `Object.prototype`; a *string* key is
                        // exactly the polluting case, so `guarded_safe_keys` (which marks
                        // string-typed names as safe array keys elsewhere) must not prove it here.
                        if env.loop_bounds.contains_key(key_name)
                            || env.guarded_proto_safe_keys.contains(key_name)
                        {
                            self.obligations_proved_safe += 1;
                            return;
                        }
                        if let Some(InferredType::Number) = env.types.get(key_name) {
                            self.obligations_proved_safe += 1;
                            return;
                        }

                        self.findings.push(Finding {
                            file: self.file_path.clone(),
                            line: loc.line,
                            class: "ts-prototype-pollution".to_string(),
                            verdict: "possible-defect".to_string(),
                            message: format!(
                                "Dynamic property assignment with unverified key '{key_name}' without prototype check"
                            ),
                        });
                    }
                    _ => {
                        self.obligations_proved_safe += 1;
                    }
                }
            }
            _ => {
                self.obligations_proved_safe += 1;
            }
        }
    }

    // ─── 6. ts-div-by-zero ───────────────────────────────────────────────────

    fn check_div_by_zero_obligation(
        &mut self,
        divisor: &Expr,
        loc: SourceLoc,
        env: &Env,
    ) {
        self.obligations_total += 1;

        // `Math.PI`, `Math.E`, ... are numeric constants from the language runtime, never zero.
        if is_known_non_zero_constant(divisor) {
            self.obligations_proved_safe += 1;
            return;
        }

        if divisor.is_literal_zero() {
            self.findings.push(Finding {
                file: self.file_path.clone(),
                line: loc.line,
                class: "ts-div-by-zero".to_string(),
                verdict: "proved-defect".to_string(),
                message: "Division or modulo by literal zero".to_string(),
            });
            return;
        }

        if let Some((div_vir, div_vars)) = expr_to_vir_for_smt(divisor) {
            let div_has_bitwise = vir_uses_bitwise(&div_vir);
            if div_vars.is_empty() {
                let div_iv = eval_expr_interval(divisor, env);
                if div_iv.is_constant() && div_iv.min == 0 {
                    let div_repr = format_expr_short(divisor);
                    self.findings.push(Finding {
                        file: self.file_path.clone(),
                        line: loc.line,
                        class: "ts-div-by-zero".to_string(),
                        verdict: "proved-defect".to_string(),
                        message: format!(
                            "Division or modulo by zero constant expression '{div_repr}'"
                        ),
                    });
                    return;
                }
            } else if div_has_bitwise
                || div_vars.iter().any(|v| env.has_transitive_numeric_bound(v))
            {
                let violation = VirExpr::Binary(
                    VirBinaryOp::Eq,
                    Box::new(div_vir),
                    Box::new(VirExpr::ConstInt(0, 0)),
                );
                match verify_with_vir_smt(&violation, &div_vars, env) {
                    SolverVerdict::Pass => {
                        self.obligations_proved_safe += 1;
                        return;
                    }
                    SolverVerdict::Fail { model } => {
                        let div_repr = format_expr_short(divisor);
                        let witness = format_z3_witness(&model, &div_vars);
                        self.findings.push(Finding {
                            file: self.file_path.clone(),
                            line: loc.line,
                            class: "ts-div-by-zero".to_string(),
                            verdict: "proved-defect".to_string(),
                            message: format!(
                                "Division or modulo by zero divisor '{div_repr}'{witness}"
                            ),
                        });
                        return;
                    }
                    SolverVerdict::Warn { .. } => {}
                }
            }
        }

        let div_iv = eval_expr_interval(divisor, env);
        if div_iv.is_bounded() && !div_iv.contains_zero() {
            self.obligations_proved_safe += 1;
            return;
        }
        // One measured side already excludes zero: `i` from `for (i = 2; i * i <= n; i++)` has
        // only a lower bound, and that is enough for `n / i` never to see a zero divisor.
        if div_iv.has_lower_bound() && div_iv.min > 0 {
            self.obligations_proved_safe += 1;
            return;
        }
        if div_iv.has_upper_bound() && div_iv.max < 0 {
            self.obligations_proved_safe += 1;
            return;
        }

        if let Expr::Call { callee, .. } = divisor {
            if let Some(callee_name) = extract_callee_summary_name(callee) {
                if let Some(summary) = env.summaries.get(&callee_name) {
                    if summary.non_zero_return {
                        self.obligations_proved_safe += 1;
                        return;
                    }
                    if let Some(iv) = summary.return_interval {
                        if !iv.contains_zero() {
                            self.obligations_proved_safe += 1;
                            return;
                        }
                    }
                }
            }
        }

        match divisor {
            Expr::Number(val, _, _) if *val != 0.0 => {
                self.obligations_proved_safe += 1;
            }
            Expr::Ident(name, _) => {
                if env.guarded_non_zero.contains(name) {
                    self.obligations_proved_safe += 1;
                    return;
                }
                self.findings.push(Finding {
                    file: self.file_path.clone(),
                    line: loc.line,
                    class: "ts-div-by-zero".to_string(),
                    verdict: "possible-defect".to_string(),
                    message: format!(
                        "Division by variable '{name}' without non-zero guard check"
                    ),
                });
            }
            Expr::Member { object, property, .. } if property == "length" => {
                if let Some(base_path) = extract_expr_path(object) {
                    if env
                        .guarded_non_zero
                        .contains(&format!("{base_path}.length"))
                    {
                        self.obligations_proved_safe += 1;
                        return;
                    }
                }
                self.findings.push(Finding {
                    file: self.file_path.clone(),
                    line: loc.line,
                    class: "ts-div-by-zero".to_string(),
                    verdict: "possible-defect".to_string(),
                    message: "Division by array length without length > 0 guard check".to_string(),
                });
            }
            Expr::Member { .. } => {
                if let Some(path) = extract_expr_path(divisor) {
                    if env.guarded_non_zero.contains(&path) {
                        self.obligations_proved_safe += 1;
                        return;
                    }
                    self.findings.push(Finding {
                        file: self.file_path.clone(),
                        line: loc.line,
                        class: "ts-div-by-zero".to_string(),
                        verdict: "possible-defect".to_string(),
                        message: format!(
                            "Division by property '{path}' without non-zero guard check"
                        ),
                    });
                    return;
                }
                self.obligations_proved_safe += 1;
            }
            _ => {
                self.obligations_proved_safe += 1;
            }
        }
    }
}

// ─── Guard Extraction & Helper Functions ─────────────────────────────────────

fn extract_expr_path(expr: &Expr) -> Option<String> {
    match expr {
        Expr::Ident(name, _) => Some(name.clone()),
        Expr::This(_) => Some("this".to_string()),
        Expr::TypeAssertion { expr: inner, .. } => extract_expr_path(inner),
        Expr::Member {
            object, property, ..
        } => {
            let base = extract_expr_path(object)?;
            Some(format!("{base}.{property}"))
        }
        _ => None,
    }
}

fn expr_has_optional_chain(expr: &Expr) -> bool {
    match expr {
        Expr::Member {
            object, optional, ..
        } => *optional || expr_has_optional_chain(object),
        Expr::Index {
            object, optional, ..
        } => *optional || expr_has_optional_chain(object),
        Expr::Call {
            callee, optional, ..
        } => *optional || expr_has_optional_chain(callee),
        Expr::TypeAssertion { expr: inner, .. } => expr_has_optional_chain(inner),
        _ => false,
    }
}

fn mark_expr_non_null(expr: &Expr, env: &mut Env) {
    match expr {
        Expr::Ident(name, _) => {
            env.guarded_non_null.insert(name.clone());
            env.null_states
                .insert(name.clone(), NullState::DefinitelyNonNull);
        }
        Expr::Member {
            object, property, ..
        } => {
            mark_expr_non_null(object, env);
            if let Some(path) = extract_expr_path(expr) {
                env.guarded_non_null.insert(path.clone());
                env.null_states.insert(path, NullState::DefinitelyNonNull);
            }
            let _ = property;
        }
        Expr::TypeAssertion { expr: inner, .. } => mark_expr_non_null(inner, env),
        _ => {}
    }
}

fn extract_callee_summary_name(callee: &Expr) -> Option<String> {
    match callee {
        Expr::Ident(name, _) => Some(name.clone()),
        Expr::Member {
            object, property, ..
        } => match &**object {
            Expr::This(_) => None,
            Expr::Ident(base, _) => Some(format!("{base}::{property}")),
            _ => None,
        },
        _ => None,
    }
}

fn copy_path_facts(env: &mut Env, dst: &str, src: &str) {
    if let Some(st) = env.null_states.get(src).cloned() {
        env.null_states.insert(dst.to_string(), st);
    }
    if let Some(ty) = env.types.get(src).cloned() {
        env.types.insert(dst.to_string(), ty);
    }
    if env.guarded_non_null.contains(src) {
        env.guarded_non_null.insert(dst.to_string());
    }
    if env.guarded_non_zero.contains(src) {
        env.guarded_non_zero.insert(dst.to_string());
    }
    if env.guarded_non_nan.contains(src) {
        env.guarded_non_nan.insert(dst.to_string());
    }
    if env.guarded_safe_keys.contains(src) {
        env.guarded_safe_keys.insert(dst.to_string());
    }
    if env.guarded_callable.contains(src) {
        env.guarded_callable.insert(dst.to_string());
    }
    if let Some(sz) = env.array_sizes.get(src).cloned() {
        env.array_sizes.insert(dst.to_string(), sz);
    }
    let src_iv = env.get_interval(src);
    if src_iv != Interval::unknown() {
        env.set_interval(dst, src_iv);
    }
    let src_len = format!("{src}.length");
    let src_len_iv = env.get_interval(&src_len);
    if src_len_iv != Interval::unknown() {
        env.set_interval(&format!("{dst}.length"), src_len_iv);
    }
    if env.guarded_non_zero.contains(&src_len) {
        env.guarded_non_zero.insert(format!("{dst}.length"));
    }
}

fn apply_value_facts(env: &mut Env, target: &str, rhs: &Expr) {
    let rhs_iv = eval_expr_interval(rhs, env);
    let rhs_vir = expr_to_vir_for_smt(rhs);

    match rhs {
        Expr::Null(_) => {
            env.null_states
                .insert(target.to_string(), NullState::DefinitelyNull);
            env.guarded_non_null.remove(target);
        }
        Expr::Undefined(_) => {
            env.null_states
                .insert(target.to_string(), NullState::DefinitelyUndefined);
            env.guarded_non_null.remove(target);
        }
        Expr::Number(val, _, _) => {
            env.null_states
                .insert(target.to_string(), NullState::DefinitelyNonNull);
            env.types.insert(target.to_string(), InferredType::Number);
            env.guarded_non_null.insert(target.to_string());
            env.guarded_non_nan.insert(target.to_string());
            if *val != 0.0 {
                env.guarded_non_zero.insert(target.to_string());
            }
            if is_int_f64(*val) {
                env.set_interval(target, Interval::point(*val as i64));
            }
        }
        Expr::StringLit(_, _) => {
            env.null_states
                .insert(target.to_string(), NullState::DefinitelyNonNull);
            env.types.insert(target.to_string(), InferredType::String);
            env.guarded_non_null.insert(target.to_string());
            env.guarded_safe_keys.insert(target.to_string());
        }
        Expr::Bool(_, _) => {
            env.null_states
                .insert(target.to_string(), NullState::DefinitelyNonNull);
            env.types.insert(target.to_string(), InferredType::Boolean);
            env.guarded_non_null.insert(target.to_string());
        }
        Expr::ArrayLit(elems, _) => {
            env.null_states
                .insert(target.to_string(), NullState::DefinitelyNonNull);
            env.types.insert(target.to_string(), InferredType::Array);
            env.guarded_non_null.insert(target.to_string());
            env.array_sizes.insert(target.to_string(), Some(elems.len()));
            let len_var = format!("{target}.length");
            if (elems.len() as i64) <= INTERVAL_UNKNOWN_MAX {
                env.set_interval(&len_var, Interval::point(elems.len() as i64));
            }
            if !elems.is_empty() {
                env.guarded_non_zero.insert(len_var);
            }
        }
        Expr::ObjectLit(props, _) => {
            env.null_states
                .insert(target.to_string(), NullState::DefinitelyNonNull);
            env.types.insert(target.to_string(), InferredType::Object);
            env.guarded_non_null.insert(target.to_string());
            for p in props {
                if let ObjectProp::Property {
                    key: Expr::Ident(k, _) | Expr::StringLit(k, _),
                    value,
                    ..
                } = p
                {
                    let prop_path = format!("{target}.{k}");
                    apply_value_facts(env, &prop_path, value);
                }
            }
        }
        Expr::New { callee, args, .. } => {
            env.null_states
                .insert(target.to_string(), NullState::DefinitelyNonNull);
            env.guarded_non_null.insert(target.to_string());
            if let Expr::Ident(cname, _) = &**callee {
                if cname == "Array" && args.len() == 1 {
                    env.types.insert(target.to_string(), InferredType::Array);
                    let sz_iv = eval_expr_interval(&args[0], env);
                    if sz_iv.is_constant() && sz_iv.min >= 0 && sz_iv.min <= 1_000_000 {
                        let mn = sz_iv.min;
                        env.array_sizes
                            .insert(target.to_string(), Some(mn as usize));
                        let len_var = format!("{target}.length");
                        env.set_interval(&len_var, Interval::point(mn));
                        if mn > 0 {
                            env.guarded_non_zero.insert(len_var);
                        }
                    }
                }
            }
        }
        Expr::ArrowFunction { .. } | Expr::FunctionExpr { .. } => {
            env.null_states
                .insert(target.to_string(), NullState::DefinitelyNonNull);
            env.types.insert(target.to_string(), InferredType::Function);
            env.guarded_callable.insert(target.to_string());
            env.known_functions.insert(target.to_string());
        }
        Expr::Ident(other, _) => {
            copy_path_facts(env, target, other);
        }
        Expr::Member { .. } => {
            if expr_has_optional_chain(rhs) {
                // `obj?.prop` may evaluate to undefined when `obj` is nullish
                env.null_states.insert(target.to_string(), NullState::Unknown);
                env.guarded_non_null.remove(target);
            } else if let Some(src_path) = extract_expr_path(rhs) {
                if env.null_states.contains_key(&src_path)
                    || env.guarded_non_null.contains(&src_path)
                    || env.intervals.contains_key(&src_path)
                {
                    copy_path_facts(env, target, &src_path);
                } else {
                    env.null_states
                        .insert(target.to_string(), NullState::DefinitelyNonNull);
                    env.guarded_non_null.insert(target.to_string());
                }
            } else {
                env.null_states
                    .insert(target.to_string(), NullState::DefinitelyNonNull);
                env.guarded_non_null.insert(target.to_string());
            }
            if rhs_iv != Interval::unknown() {
                env.types.insert(target.to_string(), InferredType::Number);
                env.guarded_non_nan.insert(target.to_string());
                env.set_interval(target, rhs_iv.clone());
                if !rhs_iv.contains_zero() {
                    env.guarded_non_zero.insert(target.to_string());
                }
            }
        }
        Expr::Logical {
            op: LogicalOp::NullishCoalesce,
            left,
            right,
            ..
        } => {
            if is_definitely_non_null(left, env) || is_definitely_non_null(right, env) {
                env.null_states
                    .insert(target.to_string(), NullState::DefinitelyNonNull);
                env.guarded_non_null.insert(target.to_string());
            } else {
                env.null_states.insert(target.to_string(), NullState::Unknown);
                env.guarded_non_null.remove(target);
            }
            if is_safe_numeric(rhs, env) {
                env.types.insert(target.to_string(), InferredType::Number);
                env.guarded_non_nan.insert(target.to_string());
            }
            if rhs_iv != Interval::unknown() {
                env.types.insert(target.to_string(), InferredType::Number);
                env.guarded_non_nan.insert(target.to_string());
                env.set_interval(target, rhs_iv.clone());
                if !rhs_iv.contains_zero() {
                    env.guarded_non_zero.insert(target.to_string());
                }
            }
        }
        Expr::Call { callee, .. } => {
            if expr_has_optional_chain(rhs) {
                env.null_states.insert(target.to_string(), NullState::Unknown);
                env.guarded_non_null.remove(target);
            } else {
                env.null_states
                    .insert(target.to_string(), NullState::DefinitelyNonNull);
                env.guarded_non_null.insert(target.to_string());
            }
            if let Some(callee_name) = extract_callee_summary_name(callee) {
                if let Some(summary) = env.summaries.get(&callee_name).cloned() {
                    if summary.non_zero_return {
                        env.guarded_non_zero.insert(target.to_string());
                    }
                    if let Some(iv) = summary.return_interval {
                        let lo = (iv.min as i64).max(INTERVAL_UNKNOWN_MIN);
                        let hi = (iv.max as i64).min(INTERVAL_UNKNOWN_MAX);
                        let narrowed = Interval::new(lo, hi);
                        if narrowed.is_bounded() {
                            env.types.insert(target.to_string(), InferredType::Number);
                            env.guarded_non_nan.insert(target.to_string());
                            env.set_interval(target, narrowed.clone());
                            if !narrowed.contains_zero() {
                                env.guarded_non_zero.insert(target.to_string());
                            }
                        }
                    }
                }
            }
        }
        _ => {
            env.null_states
                .insert(target.to_string(), NullState::DefinitelyNonNull);
            env.guarded_non_null.insert(target.to_string());
            if is_safe_numeric(rhs, env) {
                env.types.insert(target.to_string(), InferredType::Number);
                env.guarded_non_nan.insert(target.to_string());
            }
            if rhs_iv != Interval::unknown() {
                env.types.insert(target.to_string(), InferredType::Number);
                env.guarded_non_nan.insert(target.to_string());
                env.set_interval(target, rhs_iv.clone());
                if !rhs_iv.contains_zero() {
                    env.guarded_non_zero.insert(target.to_string());
                }
            }
        }
    }

    if let Some((ref rv, ref rvars)) = rhs_vir {
        if !rvars.is_empty() && !rvars.iter().any(|v| v == target) {
            let mut vars = vec![target.to_string()];
            for v in rvars {
                if !vars.contains(v) {
                    vars.push(v.clone());
                }
            }
            env.add_path_constraint(PathConstraint {
                expr: VirExpr::Binary(
                    VirBinaryOp::Eq,
                    Box::new(VirExpr::Var(target.to_string())),
                    Box::new(rv.clone()),
                ),
                vars,
                is_numeric_bound: false,
            });
        }
    }
}

fn substitute_expr(expr: &Expr, param_map: &HashMap<String, Expr>) -> Expr {
    match expr {
        Expr::Ident(name, _) => param_map
            .get(name)
            .cloned()
            .unwrap_or_else(|| expr.clone()),
        Expr::Unary { op, expr: inner, loc } => Expr::Unary {
            op: *op,
            expr: Box::new(substitute_expr(inner, param_map)),
            loc: *loc,
        },
        Expr::Binary {
            op,
            left,
            right,
            loc,
        } => Expr::Binary {
            op: *op,
            left: Box::new(substitute_expr(left, param_map)),
            right: Box::new(substitute_expr(right, param_map)),
            loc: *loc,
        },
        Expr::Logical {
            op,
            left,
            right,
            loc,
        } => Expr::Logical {
            op: *op,
            left: Box::new(substitute_expr(left, param_map)),
            right: Box::new(substitute_expr(right, param_map)),
            loc: *loc,
        },
        Expr::Member {
            object,
            property,
            optional,
            loc,
        } => Expr::Member {
            object: Box::new(substitute_expr(object, param_map)),
            property: property.clone(),
            optional: *optional,
            loc: *loc,
        },
        Expr::Index {
            object,
            index,
            optional,
            loc,
        } => Expr::Index {
            object: Box::new(substitute_expr(object, param_map)),
            index: Box::new(substitute_expr(index, param_map)),
            optional: *optional,
            loc: *loc,
        },
        Expr::Call {
            callee,
            args,
            optional,
            loc,
        } => Expr::Call {
            callee: Box::new(substitute_expr(callee, param_map)),
            args: args
                .iter()
                .map(|a| substitute_expr(a, param_map))
                .collect(),
            optional: *optional,
            loc: *loc,
        },
        Expr::TypeAssertion {
            expr: inner,
            ty,
            is_non_null,
            loc,
        } => Expr::TypeAssertion {
            expr: Box::new(substitute_expr(inner, param_map)),
            ty: ty.clone(),
            is_non_null: *is_non_null,
            loc: *loc,
        },
        Expr::Conditional {
            cond,
            then_expr,
            else_expr,
            loc,
        } => Expr::Conditional {
            cond: Box::new(substitute_expr(cond, param_map)),
            then_expr: Box::new(substitute_expr(then_expr, param_map)),
            else_expr: Box::new(substitute_expr(else_expr, param_map)),
            loc: *loc,
        },
        _ => expr.clone(),
    }
}

fn extract_guard_predicate_from_body(
    params: &[Param],
    body: Option<&Block>,
) -> Option<TsGuardPredicate> {
    let body = body?;
    let param_names: Vec<String> = params
        .iter()
        .map(|p| {
            let mut ids = Vec::new();
            p.pattern.collect_idents(&mut ids);
            ids.into_iter().next().unwrap_or_default()
        })
        .collect();

    if body.stmts.len() == 1 {
        if let Stmt::Return(Some(expr), _) = &body.stmts[0] {
            if !matches!(expr, Expr::Bool(_, _)) {
                return Some(TsGuardPredicate {
                    params: param_names,
                    cond: expr.clone(),
                });
            }
        }
    } else if body.stmts.len() == 2 {
        if let (
            Stmt::If {
                cond,
                then_branch,
                else_branch: None,
                ..
            },
            Stmt::Return(Some(Expr::Bool(ret_default, _)), _),
        ) = (&body.stmts[0], &body.stmts[1])
        {
            let then_ret = match &**then_branch {
                Stmt::Return(Some(Expr::Bool(b, _)), _) => Some(*b),
                Stmt::Block(blk) if blk.stmts.len() == 1 => {
                    if let Stmt::Return(Some(Expr::Bool(b, _)), _) = &blk.stmts[0] {
                        Some(*b)
                    } else {
                        None
                    }
                }
                _ => None,
            };
            if let Some(then_bool) = then_ret {
                if then_bool != *ret_default {
                    let effective_cond = if then_bool {
                        cond.clone()
                    } else {
                        Expr::Unary {
                            op: UnaryOp::Not,
                            expr: Box::new(cond.clone()),
                            loc: SourceLoc::default(),
                        }
                    };
                    return Some(TsGuardPredicate {
                        params: param_names,
                        cond: effective_cond,
                    });
                }
            }
        }
    }
    None
}

fn collect_stmt_ts_guard_predicates(
    stmt: &Stmt,
    out: &mut HashMap<String, TsGuardPredicate>,
) -> bool {
    match stmt {
        Stmt::FunctionDecl(f) => {
            if let Some(ref name) = f.name {
                if let Some(pred) = extract_guard_predicate_from_body(&f.params, f.body.as_ref()) {
                    out.insert(name.clone(), pred);
                    return true;
                }
            }
            false
        }
        Stmt::VarDecl { decls, .. } => {
            let mut added = false;
            for d in decls {
                if let Some(Expr::ArrowFunction { params, body, .. }) = &d.init {
                    let mut ids = Vec::new();
                    d.pattern.collect_idents(&mut ids);
                    if let Some(name) = ids.into_iter().next() {
                        let pred = match body {
                            ArrowBody::Block(b) => extract_guard_predicate_from_body(params, Some(b)),
                            ArrowBody::Expr(e) => {
                                if matches!(&**e, Expr::Bool(_, _)) {
                                    None
                                } else {
                                    let pnames = params
                                        .iter()
                                        .map(|p| {
                                            let mut pids = Vec::new();
                                            p.pattern.collect_idents(&mut pids);
                                            pids.into_iter().next().unwrap_or_default()
                                        })
                                        .collect();
                                    Some(TsGuardPredicate {
                                        params: pnames,
                                        cond: (**e).clone(),
                                    })
                                }
                            }
                        };
                        if let Some(p) = pred {
                            out.insert(name, p);
                            added = true;
                        }
                    }
                }
            }
            added
        }
        Stmt::Export(e) => e
            .decl
            .as_deref()
            .is_some_and(|inner| collect_stmt_ts_guard_predicates(inner, out)),
        _ => false,
    }
}

fn collect_ts_guard_predicates(file: &SourceFile) -> HashMap<String, TsGuardPredicate> {
    let mut out = HashMap::new();
    for stmt in &file.statements {
        collect_stmt_ts_guard_predicates(stmt, &mut out);
    }
    out
}

fn collect_stmt_vir_functions(stmt: &Stmt, out: &mut Vec<VirFunction>) {
    match stmt {
        Stmt::FunctionDecl(f) => out.push(lower_function_to_vir(f)),
        Stmt::VarDecl { decls, .. } => {
            for d in decls {
                if let Some(init) = &d.init {
                    let mut ids = Vec::new();
                    d.pattern.collect_idents(&mut ids);
                    if let Some(name) = ids.into_iter().next() {
                        match init {
                            Expr::ArrowFunction {
                                params,
                                return_ty,
                                body,
                                ..
                            } => {
                                out.push(lower_arrow_to_vir(
                                    &name,
                                    params,
                                    return_ty.as_ref(),
                                    body,
                                ));
                            }
                            Expr::FunctionExpr(f) => {
                                out.push(lower_callable_to_vir(
                                    &name,
                                    &f.params,
                                    f.return_ty.as_ref(),
                                    f.body.as_ref(),
                                ));
                            }
                            _ => {}
                        }
                    }
                }
            }
        }
        Stmt::Export(e) => {
            if let Some(ref inner) = e.decl {
                collect_stmt_vir_functions(inner, out);
            }
        }
        _ => {}
    }
}

fn extract_guards(cond: &Expr, is_true: bool, env: &mut Env) {
    extract_guards_depth(cond, is_true, env, 0);
}

fn extract_guards_depth(cond: &Expr, is_true: bool, env: &mut Env, depth: usize) {
    if depth > 4 {
        return;
    }
    match cond {
        Expr::TypeAssertion { expr: inner, .. } => {
            extract_guards_depth(inner, is_true, env, depth);
        }
        Expr::Ident(name, _) => {
            if is_true {
                env.guarded_non_null.insert(name.clone());
                env.guarded_non_zero.insert(name.clone());
                env.guarded_non_nan.insert(name.clone());
                env.null_states.insert(name.clone(), NullState::DefinitelyNonNull);
            }
        }
        Expr::Member { .. } => {
            if is_true {
                mark_expr_non_null(cond, env);
                if let Some(path) = extract_expr_path(cond) {
                    env.guarded_non_zero.insert(path.clone());
                    env.guarded_non_nan.insert(path);
                }
            }
        }
        Expr::Unary {
            op: UnaryOp::Not,
            expr: inner,
            ..
        } => {
            extract_guards_depth(inner, !is_true, env, depth);
        }
        Expr::Binary {
            op,
            left,
            right,
            ..
        } => {
            match op {
                BinaryOp::EqEq | BinaryOp::EqEqEq => {
                    // typeof x === 'function' / 'number' / 'string'
                    let (typeof_expr, str_lit) = if let (Expr::Unary { op: UnaryOp::Typeof, expr: inner, .. }, Expr::StringLit(s, _)) = (&**left, &**right) {
                        (Some(&**inner), Some(s.as_str()))
                    } else if let (Expr::StringLit(s, _), Expr::Unary { op: UnaryOp::Typeof, expr: inner, .. }) = (&**left, &**right) {
                        (Some(&**inner), Some(s.as_str()))
                    } else {
                        (None, None)
                    };
                    if let (Some(te), Some(s)) = (typeof_expr, str_lit) {
                        if let Some(name) = extract_expr_path(te) {
                            if is_true {
                                if s == "function" {
                                    env.guarded_callable.insert(name.clone());
                                    env.types.insert(name.clone(), InferredType::Function);
                                    env.guarded_non_null.insert(name);
                                } else if s == "number" {
                                    env.types.insert(name.clone(), InferredType::Number);
                                    env.guarded_non_nan.insert(name.clone());
                                    env.guarded_non_null.insert(name);
                                } else if s == "string" {
                                    env.types.insert(name.clone(), InferredType::String);
                                    env.guarded_non_null.insert(name.clone());
                                    env.guarded_safe_keys.insert(name);
                                }
                            }
                        }
                    }

                    if !is_true {
                        // In false branch of x === null / undefined (or x == null)
                        if right.is_literal_null_or_undefined() {
                            let is_null_only = *op == BinaryOp::EqEqEq && matches!(&**right, Expr::Null(_));
                            if !(expr_has_optional_chain(left) && is_null_only) {
                                mark_expr_non_null(left, env);
                            }
                        } else if left.is_literal_null_or_undefined() {
                            let is_null_only = *op == BinaryOp::EqEqEq && matches!(&**left, Expr::Null(_));
                            if !(expr_has_optional_chain(right) && is_null_only) {
                                mark_expr_non_null(right, env);
                            }
                        }
                        if right.is_literal_zero() {
                            if let Some(name) = extract_ident_or_len(left) {
                                env.guarded_non_zero.insert(name);
                            }
                        } else if left.is_literal_zero() {
                            if let Some(name) = extract_ident_or_len(right) {
                                env.guarded_non_zero.insert(name);
                            }
                        }
                    }
                }
                BinaryOp::NotEq | BinaryOp::NotEqEq => {
                    // typeof x !== 'function'
                    let (typeof_expr, str_lit) = if let (Expr::Unary { op: UnaryOp::Typeof, expr: inner, .. }, Expr::StringLit(s, _)) = (&**left, &**right) {
                        (Some(&**inner), Some(s.as_str()))
                    } else if let (Expr::StringLit(s, _), Expr::Unary { op: UnaryOp::Typeof, expr: inner, .. }) = (&**left, &**right) {
                        (Some(&**inner), Some(s.as_str()))
                    } else {
                        (None, None)
                    };
                    if let (Some(te), Some(s)) = (typeof_expr, str_lit) {
                        if let Some(name) = extract_expr_path(te) {
                            if !is_true {
                                if s == "function" {
                                    env.guarded_callable.insert(name.clone());
                                    env.types.insert(name.clone(), InferredType::Function);
                                    env.guarded_non_null.insert(name);
                                } else if s == "number" {
                                    env.types.insert(name.clone(), InferredType::Number);
                                    env.guarded_non_nan.insert(name.clone());
                                    env.guarded_non_null.insert(name);
                                } else if s == "string" {
                                    env.types.insert(name.clone(), InferredType::String);
                                    env.guarded_non_null.insert(name.clone());
                                    env.guarded_safe_keys.insert(name);
                                }
                            }
                        }
                    }

                    if is_true {
                        if right.is_literal_null_or_undefined() {
                            let is_null_only = *op == BinaryOp::NotEqEq && matches!(&**right, Expr::Null(_));
                            if !(expr_has_optional_chain(left) && is_null_only) {
                                mark_expr_non_null(left, env);
                            }
                        } else if left.is_literal_null_or_undefined() {
                            let is_null_only = *op == BinaryOp::NotEqEq && matches!(&**left, Expr::Null(_));
                            if !(expr_has_optional_chain(right) && is_null_only) {
                                mark_expr_non_null(right, env);
                            }
                        }
                        if right.is_literal_zero() {
                            if let Some(name) = extract_ident_or_len(left) {
                                env.guarded_non_zero.insert(name);
                            }
                        } else if left.is_literal_zero() {
                            if let Some(name) = extract_ident_or_len(right) {
                                env.guarded_non_zero.insert(name);
                            }
                        }
                        if let Expr::StringLit(s, _) = &**right {
                            if s == "__proto__" || s == "constructor" || s == "prototype" {
                                if let Some(name) = extract_expr_path(left) {
                                    env.guarded_proto_safe_keys.insert(name);
                                }
                            }
                        }
                    }
                }
                BinaryOp::Gt | BinaryOp::GtEq => {
                    if is_true {
                        if let (Some(name), Expr::Number(val, _, _)) = (extract_ident_or_len(left), &**right) {
                            if (*op == BinaryOp::Gt && *val >= 0.0) || (*op == BinaryOp::GtEq && *val > 0.0) {
                                env.guarded_non_zero.insert(name.clone());
                            }
                            if *val >= 0.0 {
                                env.guarded_non_nan.insert(name);
                            }
                        } else if let (Expr::Number(val, _, _), Some(name)) = (&**left, extract_ident_or_len(right)) {
                            if *val < 0.0 {
                                env.guarded_non_zero.insert(name);
                            }
                        }
                        // Detect arr.length > 0 (strict `>`)
                        if *op == BinaryOp::Gt {
                            if let Expr::Member { object, property, .. } = &**left {
                                if property == "length" && right.is_literal_zero() {
                                    if let Some(arr_name) = extract_expr_path(object) {
                                        env.guarded_non_zero.insert(format!("{arr_name}.length"));
                                        env.guarded_bounds.insert(("0".to_string(), arr_name));
                                    }
                                }
                            }
                        }
                    } else if *op == BinaryOp::GtEq {
                        // !(i >= arr.length) => i < arr.length (strict `<` only)
                        if let (Some(idx), Expr::Member { object, property, .. }) =
                            (extract_expr_path(left), &**right)
                        {
                            if property == "length" {
                                if let Some(arr) = extract_expr_path(object) {
                                    env.guarded_bounds.insert((idx, arr));
                                }
                            }
                        }
                    }
                }
                BinaryOp::Lt | BinaryOp::LtEq => {
                    if is_true && *op == BinaryOp::LtEq {
                        // `i <= arr.length`: the guard admits the one-past-the-end index, so the
                        // array access is an off-by-one — recorded and checked below.
                        if let (Some(idx), Expr::Member { object, property, .. }) =
                            (extract_expr_path(left), &**right)
                        {
                            if property == "length" {
                                if let Some(arr) = extract_expr_path(object) {
                                    env.guarded_bounds_inclusive.insert((idx, arr));
                                }
                            }
                        }
                    }
                    if is_true && *op == BinaryOp::Lt {
                        // Check i < arr.length (strict `<` only)
                        if let (Some(idx), Expr::Member { object, property, .. }) =
                            (extract_expr_path(left), &**right)
                        {
                            if property == "length" {
                                if let Some(arr) = extract_expr_path(object) {
                                    env.guarded_bounds.insert((idx, arr));
                                }
                            }
                        }
                    } else if is_true {
                        if let (Some(name), Expr::Number(val, _, _)) = (extract_ident_or_len(left), &**right) {
                            if (*op == BinaryOp::Lt && *val <= 0.0) || (*op == BinaryOp::LtEq && *val < 0.0) {
                                env.guarded_non_zero.insert(name);
                            }
                        }
                    } else if let (Some(name), Expr::Number(val, _, _)) = (extract_ident_or_len(left), &**right) {
                        if *op == BinaryOp::LtEq && *val >= 0.0 {
                            env.guarded_non_zero.insert(name.clone());
                        }
                        if *val >= 0.0 {
                            env.guarded_non_nan.insert(name);
                        }
                    }
                }
                _ => {}
            }

            refine_binary_numeric_guard(*op, left, right, is_true, env);
            if let Some((vir_pred, vars, is_num_bound)) = cond_to_vir_for_smt(cond, is_true) {
                env.add_path_constraint(PathConstraint {
                    expr: vir_pred,
                    vars,
                    is_numeric_bound: is_num_bound,
                });
            }
        }
        Expr::Logical {
            op: LogicalOp::And,
            left,
            right,
            ..
        } => {
            if is_true {
                extract_guards_depth(left, true, env, depth);
                extract_guards_depth(right, true, env, depth);
            } else if let Some((vir_pred, vars, true)) = cond_to_vir_for_smt(cond, false) {
                env.add_path_constraint(PathConstraint {
                    expr: vir_pred,
                    vars,
                    is_numeric_bound: true,
                });
            }
        }
        Expr::Logical {
            op: LogicalOp::Or,
            left,
            right,
            ..
        } => {
            if !is_true {
                extract_guards_depth(left, false, env, depth);
                extract_guards_depth(right, false, env, depth);
            } else if let Some((vir_pred, vars, true)) = cond_to_vir_for_smt(cond, true) {
                env.add_path_constraint(PathConstraint {
                    expr: vir_pred,
                    vars,
                    is_numeric_bound: true,
                });
            }
        }
        Expr::Call { callee, args, .. } => {
            // Number.isNaN(x) or isNaN(x)
            let is_nan_check = match &**callee {
                Expr::Ident(name, _) if name == "isNaN" => true,
                Expr::Member { object, property, .. }
                    if property == "isNaN" && matches!(&**object, Expr::Ident(o, _) if o == "Number") =>
                {
                    true
                }
                _ => false,
            };

            if is_nan_check && !is_true {
                if let Some(arg) = args.first() {
                    if let Some(arg_name) = extract_expr_path(arg) {
                        env.guarded_non_nan.insert(arg_name);
                    }
                }
            }

            // Interprocedural boolean guard predicate application
            if let Some(callee_name) = extract_callee_summary_name(callee) {
                if let Some(pred) = env.guard_predicates.get(&callee_name).cloned() {
                    let mut pmap = HashMap::new();
                    for (i, pname) in pred.params.iter().enumerate() {
                        if let Some(arg) = args.get(i) {
                            if !pname.is_empty() {
                                pmap.insert(pname.clone(), arg.clone());
                            }
                        }
                    }
                    let subst = substitute_expr(&pred.cond, &pmap);
                    extract_guards_depth(&subst, is_true, env, depth + 1);
                }
                if is_true {
                    if let Some(summary) = env.summaries.get(&callee_name).cloned() {
                        for (param_idx, iv, non_zero) in summary.guard_constraints {
                            if let Some(arg) = args.get(param_idx) {
                                if let Some(arg_path) = extract_expr_path(arg) {
                                    if iv.is_bounded() {
                                        let lo = (iv.min as i64).max(INTERVAL_UNKNOWN_MIN);
                                        let hi = (iv.max as i64).min(INTERVAL_UNKNOWN_MAX);
                                        let narrowed = Interval::new(lo, hi);
                                        if iv.min > i64::MIN as i128 && iv.min > -1_000_000_000 {
                                            refine_var_interval(
                                                &arg_path,
                                                VirBinaryOp::Ge,
                                                &Interval::new(lo, INTERVAL_UNKNOWN_MAX),
                                                env,
                                            );
                                            env.add_path_constraint(PathConstraint {
                                                expr: VirExpr::Binary(
                                                    VirBinaryOp::Ge,
                                                    Box::new(VirExpr::Var(arg_path.clone())),
                                                    Box::new(VirExpr::ConstInt(iv.min, 0)),
                                                ),
                                                vars: vec![arg_path.clone()],
                                                is_numeric_bound: true,
                                            });
                                        }
                                        if iv.max < i64::MAX as i128 && iv.max < 1_000_000_000 {
                                            refine_var_interval(
                                                &arg_path,
                                                VirBinaryOp::Le,
                                                &Interval::new(INTERVAL_UNKNOWN_MIN, hi),
                                                env,
                                            );
                                            env.add_path_constraint(PathConstraint {
                                                expr: VirExpr::Binary(
                                                    VirBinaryOp::Le,
                                                    Box::new(VirExpr::Var(arg_path.clone())),
                                                    Box::new(VirExpr::ConstInt(iv.max, 0)),
                                                ),
                                                vars: vec![arg_path.clone()],
                                                is_numeric_bound: true,
                                            });
                                        }
                                        if !narrowed.contains_zero() {
                                            env.guarded_non_zero.insert(arg_path.clone());
                                        }
                                    }
                                    if non_zero {
                                        env.guarded_non_zero.insert(arg_path.clone());
                                        env.add_path_constraint(PathConstraint {
                                            expr: VirExpr::Binary(
                                                VirBinaryOp::Ne,
                                                Box::new(VirExpr::Var(arg_path.clone())),
                                                Box::new(VirExpr::ConstInt(0, 0)),
                                            ),
                                            vars: vec![arg_path],
                                            is_numeric_bound: true,
                                        });
                                    }
                                }
                            }
                        }
                    }
                }
            }
        }
        _ => {}
    }
}

fn extract_loop_bounds(cond: &Expr, env: &mut Env) {
    let mut record_bound = |idx_expr: &Expr, len_expr: &Expr, allow_sub_one: bool| {
        let member_expr = match len_expr {
            Expr::Binary { op: BinaryOp::Sub, left, right, .. }
                if allow_sub_one
                    && matches!(**right, Expr::Number(n, _, _) if n >= 1.0) =>
            {
                left.as_ref()
            }
            _ => len_expr,
        };
        if let (Some(loop_var), Expr::Member { object, property, .. }) =
            (extract_expr_path(idx_expr), member_expr)
        {
            if property == "length" || property == "size" {
                if let Some(arr_name) = extract_expr_path(object) {
                    if !allow_sub_one || !std::ptr::eq(member_expr, len_expr) {
                        env.loop_bounds.insert(loop_var.clone(), arr_name.clone());
                        env.guarded_bounds.insert((loop_var.clone(), arr_name));
                    }
                    env.guarded_non_nan.insert(loop_var);
                }
            }
        }
    };

    match cond {
        Expr::Binary { op: BinaryOp::Lt, left, right, .. } => record_bound(left, right, false),
        Expr::Binary { op: BinaryOp::LtEq, left, right, .. } => record_bound(left, right, true),
        Expr::Binary { op: BinaryOp::Gt, left, right, .. } => record_bound(right, left, false),
        Expr::Binary { op: BinaryOp::GtEq, left, right, .. } => record_bound(right, left, true),
        Expr::Logical {
            op: LogicalOp::And,
            left,
            right,
            ..
        } => {
            extract_loop_bounds(left, env);
            extract_loop_bounds(right, env);
        }
        _ => {}
    }
}

fn is_definitely_string(expr: &Expr, env: &Env) -> bool {
    match expr {
        Expr::StringLit(_, _) | Expr::TemplateLit { .. } => true,
        _ => extract_expr_path(expr)
            .is_some_and(|p| env.types.get(&p) == Some(&InferredType::String)),
    }
}

/// True when the expression is a runtime constant that is provably not zero.
fn is_known_non_zero_constant(expr: &Expr) -> bool {
    match expr {
        Expr::Member { object, property, .. } => {
            matches!(object.as_ref(), Expr::Ident(name, _) if name == "Math")
                && matches!(
                    property.as_str(),
                    "PI" | "E" | "LN2" | "LN10" | "LOG2E" | "LOG10E" | "SQRT2" | "SQRT1_2"
                )
        }
        _ => false,
    }
}

/// True when the operand can actually carry `NaN` into the arithmetic: an explicit `NaN`, a
/// string-to-number conversion (`Number(x)`, `parseFloat(x)`, `parseInt(x)`, `x * 1` on a string),
/// a `0 / 0`, or an identifier the frontend tracks as non-numeric.
fn has_nan_source(expr: &Expr, env: &Env) -> bool {
    match expr {
        Expr::Number(val, _, _) => val.is_nan(),
        Expr::Null(_) | Expr::Undefined(_) => true,
        Expr::Ident(name, _) => match env.types.get(name) {
            Some(InferredType::Number)
            | Some(InferredType::Boolean)
            | Some(InferredType::Array)
            | Some(InferredType::Object)
            | Some(InferredType::Function) => false,
            Some(InferredType::String) | Some(InferredType::Unknown) => true,
            // A binding with no inferred type at all can be `any`/untyped and thus NaN.
            None => matches!(
                env.null_states.get(name),
                Some(NullState::Unknown) | Some(NullState::DefinitelyUndefined)
            ),
        },
        Expr::Member { property, .. } => {
            if matches!(property.as_str(), "NaN") {
                return true;
            }
            extract_expr_path(expr)
                .is_some_and(|path| env.types.get(&path) == Some(&InferredType::String))
        }
        Expr::Call { callee, args, .. } => {
            let name = match callee.as_ref() {
                Expr::Ident(n, _) => Some(n.as_str()),
                Expr::Member { object, property, .. } => match object.as_ref() {
                    Expr::Ident(o, _) if o == "Number" || o == "parseFloat" || o == "parseInt" => {
                        Some(property.as_str())
                    }
                    Expr::Ident(o, _) if o == "Number" => Some(property.as_str()),
                    _ => None,
                },
                _ => None,
            };
            let conversion = match name {
                Some("Number" | "parseFloat" | "parseInt" | "parseNumber") => true,
                _ => false,
            };
            // A string argument to a numeric-looking call, and nested conversions, still count.
            conversion
                || args.iter().any(|a| has_nan_source(a, env))
                || matches!(
                    callee.as_ref(),
                    Expr::Member { property, .. } if property == "parseFloat" || property == "parseInt"
                )
        }
        Expr::Binary { op, left, right, .. } => {
            let zero_division = matches!(op, BinaryOp::Div | BinaryOp::Mod)
                && matches!(right.as_ref(), Expr::Number(v, _, _) if *v == 0.0);
            zero_division || has_nan_source(left, env) || has_nan_source(right, env)
        }
        Expr::Unary { expr: inner, .. } => has_nan_source(inner, env),
        Expr::TemplateLit { .. } => true,
        Expr::StringLit(_, _) => true,
        _ => false,
    }
}

fn is_definitely_non_null(expr: &Expr, env: &Env) -> bool {
    match expr {
        Expr::StringLit(_, _)
        | Expr::Number(_, _, _)
        | Expr::Bool(_, _)
        | Expr::RegexLit(_, _, _)
        | Expr::ArrayLit(_, _)
        | Expr::ObjectLit(_, _)
        | Expr::This(_) => true,
        Expr::TypeAssertion {
            is_non_null: true, ..
        } => true,
        Expr::Logical {
            op: LogicalOp::NullishCoalesce | LogicalOp::Or,
            left,
            right,
            ..
        } => is_definitely_non_null(left, env) || is_definitely_non_null(right, env),
        _ => {
            if expr_has_optional_chain(expr) {
                return false;
            }
            if let Some(path) = extract_expr_path(expr) {
                env.guarded_non_null.contains(&path)
                    || env.null_states.get(&path) == Some(&NullState::DefinitelyNonNull)
            } else {
                false
            }
        }
    }
}

fn is_safe_numeric(expr: &Expr, env: &Env) -> bool {
    match expr {
        Expr::Number(val, _, _) if !val.is_nan() => true,
        Expr::Ident(name, _) => {
            env.guarded_non_nan.contains(name) || env.types.get(name) == Some(&InferredType::Number)
        }
        Expr::Member { property, .. } => {
            if property == "length" {
                return true;
            }
            if let Some(path) = extract_expr_path(expr) {
                env.guarded_non_nan.contains(&path)
                    || env.types.get(&path) == Some(&InferredType::Number)
            } else {
                false
            }
        }
        Expr::Unary {
            op: UnaryOp::BitNot | UnaryOp::Minus | UnaryOp::Plus,
            expr: inner,
            ..
        } => {
            matches!(
                expr,
                Expr::Unary {
                    op: UnaryOp::BitNot,
                    ..
                }
            ) || is_safe_numeric(inner, env)
        }
        Expr::TypeAssertion { expr: inner, .. } => is_safe_numeric(inner, env),
        Expr::Update { .. } => true,
        Expr::Call { callee, .. } => {
            if let Expr::Member { object, property, .. } = &**callee {
                if let Expr::Ident(o, _) = &**object {
                    if o == "Math" {
                        return true;
                    }
                }
                if property == "size" || property == "charCodeAt" {
                    return true;
                }
            }
            if let Some(callee_name) = extract_callee_summary_name(callee) {
                if let Some(summary) = env.summaries.get(&callee_name) {
                    if summary.return_interval.is_some() || summary.non_zero_return {
                        return true;
                    }
                }
            }
            false
        }
        Expr::Index { object, .. } => {
            if let Some(arr_name) = extract_expr_path(object) {
                if env.types.get(&arr_name) == Some(&InferredType::Array)
                    || env.loop_bounds.values().any(|a| a == &arr_name)
                {
                    return true;
                }
            }
            false
        }
        Expr::Binary { op, left, right, .. } => {
            matches!(
                op,
                BinaryOp::BitAnd
                    | BinaryOp::BitOr
                    | BinaryOp::BitXor
                    | BinaryOp::Shl
                    | BinaryOp::Shr
                    | BinaryOp::ShrUnsigned
            ) || (is_safe_numeric(left, env) && is_safe_numeric(right, env))
        }
        Expr::Logical {
            op: LogicalOp::NullishCoalesce,
            left,
            right,
            ..
        } => is_safe_numeric(left, env) && is_safe_numeric(right, env),
        Expr::Conditional {
            then_expr,
            else_expr,
            ..
        } => is_safe_numeric(then_expr, env) && is_safe_numeric(else_expr, env),
        _ => false,
    }
}

fn is_string_property_key(expr: &Expr, env: &Env) -> bool {
    match expr {
        Expr::StringLit(_, _) => true,
        Expr::Ident(name, _) => {
            env.types.get(name) == Some(&InferredType::String)
                || env.guarded_safe_keys.contains(name)
                || name == "key"
                || name == "prop"
                || name == "field"
        }
        _ => false,
    }
}

fn get_negative_int_constant(expr: &Expr) -> Option<i64> {
    match expr {
        Expr::Unary {
            op: UnaryOp::Minus,
            expr: inner,
            ..
        } => {
            if let Expr::Number(val, _, _) = &**inner {
                Some(-(*val as i64))
            } else {
                None
            }
        }
        Expr::Number(val, _, _) if *val < 0.0 => Some(*val as i64),
        _ => None,
    }
}

fn get_positive_int_constant(expr: &Expr) -> Option<usize> {
    match expr {
        Expr::Number(val, _, _) if *val >= 0.0 => Some(*val as usize),
        _ => None,
    }
}

fn is_known_standard_method(name: &str) -> bool {
    const STANDARD_METHODS: &[&str] = &[
        "push", "pop", "shift", "unshift", "slice", "splice", "concat", "join",
        "indexOf", "lastIndexOf", "includes", "find", "findIndex", "filter",
        "map", "reduce", "reduceRight", "forEach", "some", "every", "sort",
        "reverse", "fill", "flat", "flatMap", "keys", "values", "entries",
        "charAt", "charCodeAt", "endsWith", "match", "matchAll", "padStart",
        "padEnd", "repeat", "replace", "replaceAll", "search", "split",
        "startsWith", "substring", "toLowerCase", "toUpperCase", "trim",
        "trimStart", "trimEnd", "has", "get", "set", "delete", "clear", "add",
        "assign", "freeze", "hasOwn", "hasOwnProperty", "log", "warn", "error",
        "info", "debug", "floor", "ceil", "round", "abs", "max", "min", "pow",
        "sqrt", "random", "sin", "cos", "tan", "toString", "valueOf", "from",
        "isInteger", "isSafeInteger", "toFixed", "toPrecision",
    ];
    STANDARD_METHODS.contains(&name)
}

fn is_test_method(name: &str) -> bool {
    const TEST_METHODS: &[&str] = &[
        "toEqual", "toBe", "toStrictEqual", "toBeNull", "toBeUndefined",
        "toBeDefined", "toBeTruthy", "toBeFalsy", "toBeGreaterThan",
        "toBeLessThan", "toThrow", "toHaveBeenCalled", "toHaveBeenCalledWith",
    ];
    TEST_METHODS.contains(&name)
}

fn format_expr_short(expr: &Expr) -> String {
    match expr {
        Expr::Ident(name, _) => name.clone(),
        Expr::This(_) => "this".to_string(),
        Expr::Member {
            object,
            property,
            optional,
            ..
        } => {
            let sep = if *optional { "?." } else { "." };
            format!("{}{sep}{}", format_expr_short(object), property)
        }
        Expr::Index { object, index, .. } => {
            format!("{}[{}]", format_expr_short(object), format_expr_short(index))
        }
        Expr::Number(val, _, _) => format!("{val}"),
        Expr::StringLit(s, _) => format!("\"{s}\""),
        Expr::TypeAssertion { expr: inner, .. } => format_expr_short(inner),
        Expr::Unary {
            op: UnaryOp::Minus,
            expr: inner,
            ..
        } => format!("-{}", format_expr_short(inner)),
        Expr::Unary {
            op: UnaryOp::BitNot,
            expr: inner,
            ..
        } => format!("~{}", format_expr_short(inner)),
        Expr::Binary {
            op, left, right, ..
        } => {
            let sym = match op {
                BinaryOp::Add => "+",
                BinaryOp::Sub => "-",
                BinaryOp::Mul => "*",
                BinaryOp::Div => "/",
                BinaryOp::Mod => "%",
                BinaryOp::BitAnd => "&",
                BinaryOp::BitOr => "|",
                BinaryOp::BitXor => "^",
                BinaryOp::Shl => "<<",
                BinaryOp::Shr => ">>",
                BinaryOp::ShrUnsigned => ">>>",
                _ => "?",
            };
            format!("{} {sym} {}", format_expr_short(left), format_expr_short(right))
        }
        _ => "...".to_string(),
    }
}

// ─── VIR SMT Discharge & Numeric Interval Helpers ────────────────────────────

fn is_int_f64(val: f64) -> bool {
    val.is_finite()
        && val.fract() == 0.0
        && val >= INTERVAL_UNKNOWN_MIN as f64
        && val <= INTERVAL_UNKNOWN_MAX as f64
}

fn extract_ident_or_len(expr: &Expr) -> Option<String> {
    extract_expr_path(expr)
}

fn eval_expr_interval(expr: &Expr, env: &Env) -> Interval {
    match expr {
        Expr::Number(val, _, _) if is_int_f64(*val) => Interval::point(*val as i64),
        Expr::Ident(name, _) => env.get_interval(name),
        Expr::Member { .. } => {
            if let Some(path) = extract_expr_path(expr) {
                env.get_interval(&path)
            } else {
                Interval::unknown()
            }
        }
        Expr::TypeAssertion { expr: inner, .. } => eval_expr_interval(inner, env),
        Expr::Unary {
            op: UnaryOp::Minus,
            expr: inner,
            ..
        } => eval_expr_interval(inner, env).neg(),
        Expr::Unary {
            op: UnaryOp::Plus,
            expr: inner,
            ..
        } => eval_expr_interval(inner, env),
        Expr::Unary {
            op: UnaryOp::BitNot,
            expr: inner,
            ..
        } => {
            let iv = eval_expr_interval(inner, env);
            if iv.is_constant() {
                Interval::point(!(iv.min as i32) as i64)
            } else {
                Interval::unknown()
            }
        }
        Expr::Binary {
            op, left, right, ..
        } => {
            let l = eval_expr_interval(left, env);
            let r = eval_expr_interval(right, env);
            match op {
                BinaryOp::Add => l.add(&r),
                BinaryOp::Sub => l.sub(&r),
                BinaryOp::Mul => l.mul(&r),
                BinaryOp::BitAnd => l.bit_and(&r),
                BinaryOp::BitOr => l.bit_or(&r),
                BinaryOp::BitXor => l.bit_xor(&r),
                BinaryOp::Shl => l.shl(&r),
                BinaryOp::Shr => l.shr(&r),
                BinaryOp::ShrUnsigned => l.shr_unsigned(&r),
                _ => Interval::unknown(),
            }
        }
        Expr::Logical {
            op: LogicalOp::NullishCoalesce,
            left,
            right,
            ..
        } => {
            let r = eval_expr_interval(right, env);
            if is_definitely_non_null(left, env) {
                eval_expr_interval(left, env)
            } else {
                let l = eval_expr_interval(left, env);
                if l == Interval::unknown() {
                    Interval::unknown()
                } else {
                    l.union(&r)
                }
            }
        }
        Expr::Call { callee, .. } => {
            if let Some(callee_name) = extract_callee_summary_name(callee) {
                if let Some(summary) = env.summaries.get(&callee_name) {
                    if let Some(iv) = summary.return_interval {
                        let lo = (iv.min as i64).max(INTERVAL_UNKNOWN_MIN);
                        let hi = (iv.max as i64).min(INTERVAL_UNKNOWN_MAX);
                        return Interval::new(lo, hi);
                    }
                }
            }
            Interval::unknown()
        }
        _ => Interval::unknown(),
    }
}

fn merge_var_lists(dst: &mut Vec<String>, src: Vec<String>) {
    for v in src {
        if !dst.contains(&v) {
            dst.push(v);
        }
    }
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
        VirExpr::Ite(c, t, e) => {
            vir_uses_bitwise(c) || vir_uses_bitwise(t) || vir_uses_bitwise(e)
        }
        _ => false,
    }
}

fn expr_to_vir_for_smt(expr: &Expr) -> Option<(VirExpr, Vec<String>)> {
    match expr {
        Expr::Number(val, _, _) if is_int_f64(*val) => {
            Some((VirExpr::ConstInt(*val as i128, 0), Vec::new()))
        }
        Expr::Ident(name, _) => Some((VirExpr::Var(name.clone()), vec![name.clone()])),
        Expr::Member { .. } => {
            let path = extract_expr_path(expr)?;
            Some((VirExpr::Var(path.clone()), vec![path]))
        }
        Expr::TypeAssertion { expr: inner, .. } => expr_to_vir_for_smt(inner),
        Expr::Unary {
            op: UnaryOp::Plus,
            expr: inner,
            ..
        } => expr_to_vir_for_smt(inner),
        Expr::Unary {
            op: UnaryOp::Minus,
            expr: inner,
            ..
        } => {
            let (inner_vir, vars) = expr_to_vir_for_smt(inner)?;
            if let VirExpr::ConstInt(c, bits) = inner_vir {
                Some((VirExpr::ConstInt(-c, bits), vars))
            } else {
                Some((VirExpr::Unary(VirUnaryOp::Neg, Box::new(inner_vir)), vars))
            }
        }
        Expr::Unary {
            op: UnaryOp::BitNot,
            expr: inner,
            ..
        } => {
            let (inner_vir, vars) = expr_to_vir_for_smt(inner)?;
            Some((
                VirExpr::Binary(
                    VirBinaryOp::BitXor,
                    Box::new(inner_vir),
                    Box::new(VirExpr::ConstInt(-1, 0)),
                ),
                vars,
            ))
        }
        Expr::Binary {
            op, left, right, ..
        } => match op {
            BinaryOp::Add => {
                let (lv, mut vars) = expr_to_vir_for_smt(left)?;
                let (rv, rvars) = expr_to_vir_for_smt(right)?;
                merge_var_lists(&mut vars, rvars);
                Some((VirExpr::Binary(VirBinaryOp::Add, Box::new(lv), Box::new(rv)), vars))
            }
            BinaryOp::Sub => {
                let (lv, mut vars) = expr_to_vir_for_smt(left)?;
                let (rv, rvars) = expr_to_vir_for_smt(right)?;
                merge_var_lists(&mut vars, rvars);
                Some((VirExpr::Binary(VirBinaryOp::Sub, Box::new(lv), Box::new(rv)), vars))
            }
            BinaryOp::Mul => {
                let (lv, mut vars) = expr_to_vir_for_smt(left)?;
                let (rv, rvars) = expr_to_vir_for_smt(right)?;
                // Keep multiplication strictly linear for QF_LIA
                if !vars.is_empty() && !rvars.is_empty() {
                    return None;
                }
                merge_var_lists(&mut vars, rvars);
                Some((VirExpr::Binary(VirBinaryOp::Mul, Box::new(lv), Box::new(rv)), vars))
            }
            BinaryOp::BitAnd => {
                let (lv, mut vars) = expr_to_vir_for_smt(left)?;
                let (rv, rvars) = expr_to_vir_for_smt(right)?;
                merge_var_lists(&mut vars, rvars);
                Some((
                    VirExpr::Binary(VirBinaryOp::BitAnd, Box::new(lv), Box::new(rv)),
                    vars,
                ))
            }
            BinaryOp::BitOr => {
                let (lv, mut vars) = expr_to_vir_for_smt(left)?;
                let (rv, rvars) = expr_to_vir_for_smt(right)?;
                merge_var_lists(&mut vars, rvars);
                Some((
                    VirExpr::Binary(VirBinaryOp::BitOr, Box::new(lv), Box::new(rv)),
                    vars,
                ))
            }
            BinaryOp::BitXor => {
                let (lv, mut vars) = expr_to_vir_for_smt(left)?;
                let (rv, rvars) = expr_to_vir_for_smt(right)?;
                merge_var_lists(&mut vars, rvars);
                Some((
                    VirExpr::Binary(VirBinaryOp::BitXor, Box::new(lv), Box::new(rv)),
                    vars,
                ))
            }
            BinaryOp::Shl => {
                let (lv, mut vars) = expr_to_vir_for_smt(left)?;
                let (rv, rvars) = expr_to_vir_for_smt(right)?;
                merge_var_lists(&mut vars, rvars);
                Some((
                    VirExpr::Binary(VirBinaryOp::Shl, Box::new(lv), Box::new(rv)),
                    vars,
                ))
            }
            BinaryOp::Shr => {
                let (lv, mut vars) = expr_to_vir_for_smt(left)?;
                let (rv, rvars) = expr_to_vir_for_smt(right)?;
                merge_var_lists(&mut vars, rvars);
                Some((
                    VirExpr::Binary(VirBinaryOp::Shr, Box::new(lv), Box::new(rv)),
                    vars,
                ))
            }
            BinaryOp::ShrUnsigned => {
                // JS `>>>` is 32-bit unsigned right shift; model constant shift via 32-bit mask
                let (lv, vars) = expr_to_vir_for_smt(left)?;
                if let Expr::Number(val, _, _) = &**right {
                    if is_int_f64(*val) {
                        let s = (*val as i64) & 31;
                        let masked_32 = VirExpr::Binary(
                            VirBinaryOp::BitAnd,
                            Box::new(lv),
                            Box::new(VirExpr::ConstInt(0xFFFF_FFFF, 0)),
                        );
                        if s == 0 {
                            return Some((masked_32, vars));
                        }
                        let mask = (1_i128 << (32 - s)) - 1;
                        let shifted = VirExpr::Binary(
                            VirBinaryOp::Shr,
                            Box::new(masked_32),
                            Box::new(VirExpr::ConstInt(s as i128, 0)),
                        );
                        return Some((
                            VirExpr::Binary(
                                VirBinaryOp::BitAnd,
                                Box::new(shifted),
                                Box::new(VirExpr::ConstInt(mask, 0)),
                            ),
                            vars,
                        ));
                    }
                }
                None
            }
            _ => None,
        },
        _ => None,
    }
}

fn negate_vir_cmp(op: VirBinaryOp) -> Option<VirBinaryOp> {
    match op {
        VirBinaryOp::Lt => Some(VirBinaryOp::Ge),
        VirBinaryOp::Le => Some(VirBinaryOp::Gt),
        VirBinaryOp::Gt => Some(VirBinaryOp::Le),
        VirBinaryOp::Ge => Some(VirBinaryOp::Lt),
        VirBinaryOp::Eq => Some(VirBinaryOp::Ne),
        VirBinaryOp::Ne => Some(VirBinaryOp::Eq),
        _ => None,
    }
}

fn flip_vir_cmp(op: VirBinaryOp) -> Option<VirBinaryOp> {
    match op {
        VirBinaryOp::Lt => Some(VirBinaryOp::Gt),
        VirBinaryOp::Le => Some(VirBinaryOp::Ge),
        VirBinaryOp::Gt => Some(VirBinaryOp::Lt),
        VirBinaryOp::Ge => Some(VirBinaryOp::Le),
        VirBinaryOp::Eq => Some(VirBinaryOp::Eq),
        VirBinaryOp::Ne => Some(VirBinaryOp::Ne),
        _ => None,
    }
}

fn cond_to_vir_for_smt(cond: &Expr, is_true: bool) -> Option<(VirExpr, Vec<String>, bool)> {
    match cond {
        Expr::Unary {
            op: UnaryOp::Not,
            expr: inner,
            ..
        } => cond_to_vir_for_smt(inner, !is_true),
        Expr::TypeAssertion { expr: inner, .. } => cond_to_vir_for_smt(inner, is_true),
        Expr::Logical {
            op: LogicalOp::And,
            left,
            right,
            ..
        } => {
            if is_true {
                let (lv, mut vars, lb) = cond_to_vir_for_smt(left, true)?;
                let (rv, rvars, rb) = cond_to_vir_for_smt(right, true)?;
                merge_var_lists(&mut vars, rvars);
                Some((VirExpr::Binary(VirBinaryOp::And, Box::new(lv), Box::new(rv)), vars, lb || rb))
            } else {
                let (lv, mut vars, lb) = cond_to_vir_for_smt(left, false)?;
                let (rv, rvars, rb) = cond_to_vir_for_smt(right, false)?;
                merge_var_lists(&mut vars, rvars);
                Some((VirExpr::Binary(VirBinaryOp::Or, Box::new(lv), Box::new(rv)), vars, lb || rb))
            }
        }
        Expr::Logical {
            op: LogicalOp::Or,
            left,
            right,
            ..
        } => {
            if is_true {
                let (lv, mut vars, lb) = cond_to_vir_for_smt(left, true)?;
                let (rv, rvars, rb) = cond_to_vir_for_smt(right, true)?;
                merge_var_lists(&mut vars, rvars);
                Some((VirExpr::Binary(VirBinaryOp::Or, Box::new(lv), Box::new(rv)), vars, lb || rb))
            } else {
                let (lv, mut vars, lb) = cond_to_vir_for_smt(left, false)?;
                let (rv, rvars, rb) = cond_to_vir_for_smt(right, false)?;
                merge_var_lists(&mut vars, rvars);
                Some((VirExpr::Binary(VirBinaryOp::And, Box::new(lv), Box::new(rv)), vars, lb || rb))
            }
        }
        Expr::Binary {
            op, left, right, ..
        } => {
            let (base_op, is_ineq) = match op {
                BinaryOp::Lt => (VirBinaryOp::Lt, true),
                BinaryOp::LtEq => (VirBinaryOp::Le, true),
                BinaryOp::Gt => (VirBinaryOp::Gt, true),
                BinaryOp::GtEq => (VirBinaryOp::Ge, true),
                BinaryOp::EqEq | BinaryOp::EqEqEq => (VirBinaryOp::Eq, false),
                BinaryOp::NotEq | BinaryOp::NotEqEq => (VirBinaryOp::Ne, false),
                _ => return None,
            };
            let eff_op = if is_true {
                base_op
            } else {
                negate_vir_cmp(base_op)?
            };
            let (lv, mut vars) = expr_to_vir_for_smt(left)?;
            let l_const = vars.is_empty();
            let (rv, rvars) = expr_to_vir_for_smt(right)?;
            let r_const = rvars.is_empty();
            merge_var_lists(&mut vars, rvars);
            if vars.is_empty() {
                return None;
            }
            let is_num_bound = is_ineq || l_const || r_const;
            Some((
                VirExpr::Binary(eff_op, Box::new(lv), Box::new(rv)),
                vars,
                is_num_bound,
            ))
        }
        _ => None,
    }
}

fn refine_var_interval(var: &str, op: VirBinaryOp, bound_iv: &Interval, env: &mut Env) {
    let mut cur = env.get_interval(var);
    let mut changed = false;
    match op {
        VirBinaryOp::Lt => {
            if bound_iv.has_upper_bound() {
                if let Some(upper) = bound_iv.max.checked_sub(1) {
                    if !cur.has_upper_bound() || upper < cur.max {
                        cur.max = upper.max(INTERVAL_UNKNOWN_MIN + 1);
                        changed = true;
                    }
                }
            }
        }
        VirBinaryOp::Le => {
            if bound_iv.has_upper_bound() {
                let upper = bound_iv.max;
                if !cur.has_upper_bound() || upper < cur.max {
                    cur.max = upper.max(INTERVAL_UNKNOWN_MIN + 1);
                    changed = true;
                }
            }
        }
        VirBinaryOp::Gt => {
            if bound_iv.has_lower_bound() {
                if let Some(lower) = bound_iv.min.checked_add(1) {
                    if !cur.has_lower_bound() || lower > cur.min {
                        cur.min = lower.min(INTERVAL_UNKNOWN_MAX - 1);
                        changed = true;
                    }
                }
            }
        }
        VirBinaryOp::Ge => {
            if bound_iv.has_lower_bound() {
                let lower = bound_iv.min;
                if !cur.has_lower_bound() || lower > cur.min {
                    cur.min = lower.min(INTERVAL_UNKNOWN_MAX - 1);
                    changed = true;
                }
            }
        }
        VirBinaryOp::Eq => {
            if bound_iv.has_lower_bound() && (!cur.has_lower_bound() || bound_iv.min > cur.min) {
                cur.min = bound_iv.min;
                changed = true;
            }
            if bound_iv.has_upper_bound() && (!cur.has_upper_bound() || bound_iv.max < cur.max) {
                cur.max = bound_iv.max;
                changed = true;
            }
        }
        _ => {}
    }

    if changed {
        if cur.min <= cur.max && !cur.contains_zero() {
            env.guarded_non_zero.insert(var.to_string());
        }
        env.set_interval(var, cur);
    }
}

fn refine_binary_numeric_guard(
    op: BinaryOp,
    left: &Expr,
    right: &Expr,
    is_true: bool,
    env: &mut Env,
) {
    let base_op = match op {
        BinaryOp::Lt => VirBinaryOp::Lt,
        BinaryOp::LtEq => VirBinaryOp::Le,
        BinaryOp::Gt => VirBinaryOp::Gt,
        BinaryOp::GtEq => VirBinaryOp::Ge,
        BinaryOp::EqEq | BinaryOp::EqEqEq => VirBinaryOp::Eq,
        BinaryOp::NotEq | BinaryOp::NotEqEq => VirBinaryOp::Ne,
        _ => return,
    };
    let eff_op = if is_true {
        base_op
    } else {
        match negate_vir_cmp(base_op) {
            Some(v) => v,
            None => return,
        }
    };

    if let Some(lhs_name) = extract_ident_or_len(left) {
        let r_iv = eval_expr_interval(right, env);
        if r_iv.is_bounded() {
            refine_var_interval(&lhs_name, eff_op.clone(), &r_iv, env);
        }
    }
    if let Some(rhs_name) = extract_ident_or_len(right) {
        if let Some(flipped) = flip_vir_cmp(eff_op) {
            let l_iv = eval_expr_interval(left, env);
            if l_iv.is_bounded() {
                refine_var_interval(&rhs_name, flipped, &l_iv, env);
            }
        }
    }
}

fn var_to_smt_ident(var: &str) -> String {
    if let Some(base) = var.strip_suffix(".length") {
        format!("__ts_len_{}", sanitize_ident(base))
    } else if var.contains('.') {
        format!("__ts_prop_{}", sanitize_ident(var))
    } else {
        sanitize_ident(var)
    }
}

fn rewrite_vir_vars(expr: &VirExpr) -> VirExpr {
    match expr {
        VirExpr::Var(name) => VirExpr::Var(var_to_smt_ident(name)),
        VirExpr::ConstInt(v, bits) => VirExpr::ConstInt(*v, *bits),
        VirExpr::ConstFloat(s) => VirExpr::ConstFloat(s.clone()),
        VirExpr::ConstBool(b) => VirExpr::ConstBool(*b),
        VirExpr::Binary(op, l, r) => VirExpr::Binary(
            op.clone(),
            Box::new(rewrite_vir_vars(l)),
            Box::new(rewrite_vir_vars(r)),
        ),
        VirExpr::Unary(op, inner) => VirExpr::Unary(op.clone(), Box::new(rewrite_vir_vars(inner))),
        VirExpr::Ite(c, t, e) => VirExpr::Ite(
            Box::new(rewrite_vir_vars(c)),
            Box::new(rewrite_vir_vars(t)),
            Box::new(rewrite_vir_vars(e)),
        ),
        VirExpr::Load {
            mem_token,
            address,
            ty,
        } => VirExpr::Load {
            mem_token: mem_token.clone(),
            address: Box::new(rewrite_vir_vars(address)),
            ty: ty.clone(),
        },
        VirExpr::Call { target, args } => VirExpr::Call {
            target: target.clone(),
            args: args.iter().map(rewrite_vir_vars).collect(),
        },
    }
}

fn verify_with_vir_smt(
    violation: &VirExpr,
    query_vars: &[String],
    env: &Env,
) -> SolverVerdict {
    let uses_bitwise = vir_uses_bitwise(violation);
    if !uses_bitwise
        && (query_vars.is_empty()
            || !query_vars
                .iter()
                .any(|v| env.has_transitive_numeric_bound(v)))
    {
        return SolverVerdict::Warn {
            reason: "no non-trivial numeric bounds for Z3 discharge".to_string(),
        };
    }

    let mut closure: HashSet<String> = query_vars.iter().cloned().collect();
    let mut changed = true;
    while changed {
        changed = false;
        for c in &env.path_constraints {
            if c.vars.iter().any(|v| closure.contains(v)) {
                for v in &c.vars {
                    if closure.insert(v.clone()) {
                        changed = true;
                    }
                }
            }
        }
    }

    let mut sorted_vars: Vec<String> = closure.into_iter().collect();
    sorted_vars.sort();

    let mut raw_assumptions: Vec<VirExpr> = Vec::new();
    for var in &sorted_vars {
        let iv = env.get_interval(var);
        if iv.has_lower_bound() {
            raw_assumptions.push(VirExpr::Binary(
                VirBinaryOp::Ge,
                Box::new(VirExpr::Var(var.clone())),
                Box::new(VirExpr::ConstInt(iv.min as i128, 0)),
            ));
        }
        if iv.has_upper_bound() {
            raw_assumptions.push(VirExpr::Binary(
                VirBinaryOp::Le,
                Box::new(VirExpr::Var(var.clone())),
                Box::new(VirExpr::ConstInt(iv.max as i128, 0)),
            ));
        }
        if var.ends_with(".length") {
            raw_assumptions.push(VirExpr::Binary(
                VirBinaryOp::Ge,
                Box::new(VirExpr::Var(var.clone())),
                Box::new(VirExpr::ConstInt(0, 0)),
            ));
        }
    }

    for c in &env.path_constraints {
        if c.vars.iter().all(|v| sorted_vars.contains(v)) {
            raw_assumptions.push(c.expr.clone());
        }
    }

    if raw_assumptions.is_empty() && !uses_bitwise {
        return SolverVerdict::Warn {
            reason: "empty assumption set for VIR SMT discharge".to_string(),
        };
    }

    let smt_assumptions: Vec<VirExpr> = raw_assumptions.iter().map(rewrite_vir_vars).collect();
    let smt_violation = rewrite_vir_vars(violation);
    let mut smt_vars: Vec<String> = Vec::new();
    for v in &sorted_vars {
        let clean = var_to_smt_ident(v);
        if !smt_vars.contains(&clean) {
            smt_vars.push(clean);
        }
    }

    discharge_vir_obligation(&smt_assumptions, &smt_violation, &smt_vars, 1500)
}

fn format_z3_witness(model: &HashMap<String, String>, vars: &[String]) -> String {
    let mut seen: HashSet<String> = HashSet::new();
    let mut pairs: Vec<String> = Vec::new();
    for var in vars {
        if !seen.insert(var.clone()) {
            continue;
        }
        let clean = var_to_smt_ident(var);
        if let Some(val) = model.get(&clean) {
            pairs.push(format!("{var}={val}"));
        }
    }
    if pairs.is_empty() {
        String::new()
    } else {
        format!(" [Z3 witness: {}]", pairs.join(", "))
    }
}

// ─── Loop Widening Helpers ───────────────────────────────────────────────────

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum LoopMutation {
    Inc,
    Dec,
    Other,
}

impl LoopMutation {
    fn merge(self, other: Self) -> Self {
        if self == other {
            self
        } else {
            LoopMutation::Other
        }
    }
}

fn record_mutation(map: &mut HashMap<String, LoopMutation>, name: String, kind: LoopMutation) {
    map.entry(name)
        .and_modify(|cur| *cur = cur.merge(kind))
        .or_insert(kind);
}

fn collect_stmt_mutations(stmt: &Stmt, out: &mut HashMap<String, LoopMutation>) {
    match stmt {
        Stmt::Block(b) => {
            for s in &b.stmts {
                collect_stmt_mutations(s, out);
            }
        }
        Stmt::Expr(e, _) => collect_expr_mutations(e, out),
        Stmt::VarDecl { decls, .. } => {
            for d in decls {
                let mut idents = Vec::new();
                d.pattern.collect_idents(&mut idents);
                for id in idents {
                    record_mutation(out, id, LoopMutation::Other);
                }
                if let Some(ref init) = d.init {
                    collect_expr_mutations(init, out);
                }
            }
        }
        Stmt::If {
            cond,
            then_branch,
            else_branch,
            ..
        } => {
            collect_expr_mutations(cond, out);
            collect_stmt_mutations(then_branch, out);
            if let Some(ref eb) = else_branch {
                collect_stmt_mutations(eb, out);
            }
        }
        Stmt::While { cond, body, .. } | Stmt::DoWhile { cond, body, .. } => {
            collect_expr_mutations(cond, out);
            collect_stmt_mutations(body, out);
        }
        Stmt::For {
            init,
            cond,
            update,
            body,
            ..
        } => {
            if let Some(ref fi) = init {
                match fi {
                    ForInit::VarDecl { decls, .. } => {
                        for d in decls {
                            let mut idents = Vec::new();
                            d.pattern.collect_idents(&mut idents);
                            for id in idents {
                                record_mutation(out, id, LoopMutation::Other);
                            }
                            if let Some(ref e) = d.init {
                                collect_expr_mutations(e, out);
                            }
                        }
                    }
                    ForInit::Expr(e) => collect_expr_mutations(e, out),
                }
            }
            if let Some(ref c) = cond {
                collect_expr_mutations(c, out);
            }
            if let Some(ref u) = update {
                collect_expr_mutations(u, out);
            }
            collect_stmt_mutations(body, out);
        }
        Stmt::ForOf { var, iterable, body, .. } => {
            let mut idents = Vec::new();
            var.pattern.collect_idents(&mut idents);
            for id in idents {
                record_mutation(out, id, LoopMutation::Other);
            }
            collect_expr_mutations(iterable, out);
            collect_stmt_mutations(body, out);
        }
        Stmt::Return(Some(e), _) | Stmt::Throw(e, _) => collect_expr_mutations(e, out),
        _ => {}
    }
}

fn collect_expr_mutations(expr: &Expr, out: &mut HashMap<String, LoopMutation>) {
    match expr {
        Expr::Update {
            op, expr: inner, ..
        } => {
            if let Some(name) = extract_expr_path(inner) {
                let kind = match op {
                    UpdateOp::Inc => LoopMutation::Inc,
                    UpdateOp::Dec => LoopMutation::Dec,
                };
                record_mutation(out, name, kind);
            }
            collect_expr_mutations(inner, out);
        }
        Expr::Assign {
            op, left, right, ..
        } => {
            if let Some(name) = extract_expr_path(left) {
                let kind = match (op, &**right) {
                    (AssignOp::AddAssign, Expr::Number(v, _, _)) if *v >= 0.0 => LoopMutation::Inc,
                    (AssignOp::SubAssign, Expr::Number(v, _, _)) if *v >= 0.0 => LoopMutation::Dec,
                    _ => LoopMutation::Other,
                };
                record_mutation(out, name, kind);
            }
            collect_expr_mutations(left, out);
            collect_expr_mutations(right, out);
        }
        Expr::Binary { left, right, .. } | Expr::Logical { left, right, .. } => {
            collect_expr_mutations(left, out);
            collect_expr_mutations(right, out);
        }
        Expr::Unary { expr: inner, .. }
        | Expr::TypeAssertion { expr: inner, .. }
        | Expr::Member { object: inner, .. } => {
            collect_expr_mutations(inner, out);
        }
        Expr::Index { object, index, .. } => {
            collect_expr_mutations(object, out);
            collect_expr_mutations(index, out);
        }
        Expr::Call { callee, args, .. } | Expr::New { callee, args, .. } => {
            if let Expr::Member {
                object, property, ..
            } = &**callee
            {
                if matches!(
                    property.as_str(),
                    "push" | "pop" | "shift" | "unshift" | "splice"
                ) {
                    if let Expr::Ident(arr_name, _) = &**object {
                        record_mutation(out, arr_name.clone(), LoopMutation::Other);
                    }
                }
            }
            collect_expr_mutations(callee, out);
            for a in args {
                collect_expr_mutations(a, out);
            }
        }
        Expr::Conditional {
            cond,
            then_expr,
            else_expr,
            ..
        } => {
            collect_expr_mutations(cond, out);
            collect_expr_mutations(then_expr, out);
            collect_expr_mutations(else_expr, out);
        }
        Expr::Sequence(exprs, _) => {
            for e in exprs {
                collect_expr_mutations(e, out);
            }
        }
        Expr::ArrayLit(elems, _) => {
            for elem in elems {
                match elem {
                    ArrayElem::Expr(e) | ArrayElem::Spread(e) => collect_expr_mutations(e, out),
                    ArrayElem::Hole => {}
                }
            }
        }
        Expr::ObjectLit(props, _) => {
            for prop in props {
                match prop {
                    ObjectProp::Property { value, .. } => collect_expr_mutations(value, out),
                    ObjectProp::Spread(e) => collect_expr_mutations(e, out),
                    ObjectProp::Method { .. } => {}
                }
            }
        }
        Expr::TemplateLit { expressions, .. } => {
            for e in expressions {
                collect_expr_mutations(e, out);
            }
        }
        _ => {}
    }
}

fn widen_loop_vars(update: Option<&Expr>, body: &Stmt, env: &mut Env) {
    let mut mutations: HashMap<String, LoopMutation> = HashMap::new();
    if let Some(u) = update {
        collect_expr_mutations(u, &mut mutations);
    }
    collect_stmt_mutations(body, &mut mutations);

    for (name, kind) in mutations {
        let pre_iv = env.get_interval(&name);
        env.invalidate_var(&name);
        match kind {
            LoopMutation::Inc => {
                if pre_iv.has_lower_bound() {
                    env.set_interval(&name, Interval::new(pre_iv.min, INTERVAL_UNKNOWN_MAX));
                    env.add_path_constraint(PathConstraint {
                        expr: VirExpr::Binary(
                            VirBinaryOp::Ge,
                            Box::new(VirExpr::Var(name.clone())),
                            Box::new(VirExpr::ConstInt(pre_iv.min as i128, 0)),
                        ),
                        vars: vec![name.clone()],
                        is_numeric_bound: true,
                    });
                    if pre_iv.min > 0 {
                        env.guarded_non_zero.insert(name);
                    }
                }
            }
            LoopMutation::Dec => {
                if pre_iv.has_upper_bound() {
                    env.set_interval(&name, Interval::new(INTERVAL_UNKNOWN_MIN, pre_iv.max));
                    env.add_path_constraint(PathConstraint {
                        expr: VirExpr::Binary(
                            VirBinaryOp::Le,
                            Box::new(VirExpr::Var(name.clone())),
                            Box::new(VirExpr::ConstInt(pre_iv.max as i128, 0)),
                        ),
                        vars: vec![name.clone()],
                        is_numeric_bound: true,
                    });
                    if pre_iv.max < 0 {
                        env.guarded_non_zero.insert(name);
                    }
                }
            }
            LoopMutation::Other => {}
        }
    }
}

fn widen_all_mutated(update: Option<&Expr>, body: &Stmt, env: &mut Env) {
    let mut mutations: HashMap<String, LoopMutation> = HashMap::new();
    if let Some(u) = update {
        collect_expr_mutations(u, &mut mutations);
    }
    collect_stmt_mutations(body, &mut mutations);

    for (name, _) in mutations {
        env.invalidate_var(&name);
    }
}

// ─── TS/JS to Keller-VIR Lowering ────────────────────────────────────────────

fn ts_type_to_vir(ty: Option<&TypeAnnotation>) -> VirType {
    match ty {
        Some(TypeAnnotation::Basic(name)) => match name.as_str() {
            "number" => VirType::Float(64),
            "boolean" => VirType::Bool,
            "bigint" => VirType::Int(64),
            "void" | "undefined" | "null" | "never" => VirType::Tuple(Vec::new()),
            other => VirType::Custom(other.to_string()),
        },
        Some(TypeAnnotation::Array(inner)) => {
            VirType::Array(Box::new(ts_type_to_vir(Some(inner))), 0)
        }
        Some(TypeAnnotation::Tuple(elems)) => {
            VirType::Tuple(elems.iter().map(|t| ts_type_to_vir(Some(t))).collect())
        }
        _ => VirType::Custom("any".to_string()),
    }
}

fn ts_expr_to_vir(expr: &Expr) -> VirExpr {
    match expr {
        Expr::Number(val, _, _) => {
            if is_int_f64(*val) {
                VirExpr::ConstInt(*val as i128, 0)
            } else {
                VirExpr::ConstFloat(format!("{val}"))
            }
        }
        Expr::Bool(b, _) => VirExpr::ConstBool(*b),
        Expr::StringLit(s, _) => VirExpr::Var(format!("str:{s}")),
        Expr::Ident(name, _) => VirExpr::Var(name.clone()),
        Expr::Null(_) => VirExpr::ConstInt(0, 0),
        Expr::Undefined(_) => VirExpr::Var("undefined".to_string()),
        Expr::This(_) => VirExpr::Var("this".to_string()),
        Expr::TypeAssertion { expr: inner, .. } => ts_expr_to_vir(inner),
        Expr::Unary {
            op: UnaryOp::BitNot,
            expr: inner,
            ..
        } => {
            let v_inner = ts_expr_to_vir(inner);
            VirExpr::Binary(
                VirBinaryOp::BitXor,
                Box::new(v_inner),
                Box::new(VirExpr::ConstInt(-1, 0)),
            )
        }
        Expr::Unary {
            op, expr: inner, ..
        } => {
            let v_inner = ts_expr_to_vir(inner);
            match op {
                UnaryOp::Minus => VirExpr::Unary(VirUnaryOp::Neg, Box::new(v_inner)),
                UnaryOp::Not => VirExpr::Unary(VirUnaryOp::Not, Box::new(v_inner)),
                UnaryOp::Plus => v_inner,
                _ => v_inner,
            }
        }
        Expr::Binary {
            op: BinaryOp::ShrUnsigned,
            left,
            right,
            ..
        } => {
            let l = ts_expr_to_vir(left);
            if let Expr::Number(val, _, _) = &**right {
                if is_int_f64(*val) {
                    let s = (*val as i64) & 31;
                    let masked_32 = VirExpr::Binary(
                        VirBinaryOp::BitAnd,
                        Box::new(l),
                        Box::new(VirExpr::ConstInt(0xFFFF_FFFF, 0)),
                    );
                    if s == 0 {
                        return masked_32;
                    }
                    let mask = (1_i128 << (32 - s)) - 1;
                    let shifted = VirExpr::Binary(
                        VirBinaryOp::Shr,
                        Box::new(masked_32),
                        Box::new(VirExpr::ConstInt(s as i128, 0)),
                    );
                    return VirExpr::Binary(
                        VirBinaryOp::BitAnd,
                        Box::new(shifted),
                        Box::new(VirExpr::ConstInt(mask, 0)),
                    );
                }
            }
            VirExpr::Binary(VirBinaryOp::Shr, Box::new(l), Box::new(ts_expr_to_vir(right)))
        }
        Expr::Binary {
            op, left, right, ..
        } => {
            let l = ts_expr_to_vir(left);
            let r = ts_expr_to_vir(right);
            let vop = match op {
                BinaryOp::Add => VirBinaryOp::Add,
                BinaryOp::Sub => VirBinaryOp::Sub,
                BinaryOp::Mul => VirBinaryOp::Mul,
                BinaryOp::Div => VirBinaryOp::Div,
                BinaryOp::Mod => VirBinaryOp::Rem,
                BinaryOp::BitAnd => VirBinaryOp::BitAnd,
                BinaryOp::BitOr => VirBinaryOp::BitOr,
                BinaryOp::BitXor => VirBinaryOp::BitXor,
                BinaryOp::Shl => VirBinaryOp::Shl,
                BinaryOp::Shr | BinaryOp::ShrUnsigned => VirBinaryOp::Shr,
                BinaryOp::EqEq | BinaryOp::EqEqEq => VirBinaryOp::Eq,
                BinaryOp::NotEq | BinaryOp::NotEqEq => VirBinaryOp::Ne,
                BinaryOp::Lt => VirBinaryOp::Lt,
                BinaryOp::LtEq => VirBinaryOp::Le,
                BinaryOp::Gt => VirBinaryOp::Gt,
                BinaryOp::GtEq => VirBinaryOp::Ge,
                _ => VirBinaryOp::Eq,
            };
            VirExpr::Binary(vop, Box::new(l), Box::new(r))
        }
        Expr::Logical {
            op, left, right, ..
        } => {
            let l = ts_expr_to_vir(left);
            let r = ts_expr_to_vir(right);
            let vop = match op {
                LogicalOp::And => VirBinaryOp::And,
                LogicalOp::Or | LogicalOp::NullishCoalesce => VirBinaryOp::Or,
            };
            VirExpr::Binary(vop, Box::new(l), Box::new(r))
        }
        Expr::Conditional {
            cond,
            then_expr,
            else_expr,
            ..
        } => VirExpr::Ite(
            Box::new(ts_expr_to_vir(cond)),
            Box::new(ts_expr_to_vir(then_expr)),
            Box::new(ts_expr_to_vir(else_expr)),
        ),
        Expr::Member {
            object, property, ..
        } => {
            if let Expr::Ident(base, _) = &**object {
                VirExpr::Var(format!("{base}.{property}"))
            } else {
                VirExpr::Load {
                    mem_token: property.clone(),
                    address: Box::new(ts_expr_to_vir(object)),
                    ty: VirType::Custom("any".to_string()),
                }
            }
        }
        Expr::Index { object, index, .. } => VirExpr::Load {
            mem_token: "array_elem".to_string(),
            address: Box::new(VirExpr::Binary(
                VirBinaryOp::Add,
                Box::new(ts_expr_to_vir(object)),
                Box::new(ts_expr_to_vir(index)),
            )),
            ty: VirType::Custom("any".to_string()),
        },
        Expr::Call { callee, args, .. } => {
            let target = match &**callee {
                Expr::Ident(name, _) => name.clone(),
                Expr::Member {
                    object, property, ..
                } => {
                    if let Expr::Ident(base, _) = &**object {
                        format!("{base}.{property}")
                    } else {
                        property.clone()
                    }
                }
                _ => "call".to_string(),
            };
            VirExpr::Call {
                target,
                args: args.iter().map(ts_expr_to_vir).collect(),
            }
        }
        _ => VirExpr::Var("ts_expr".to_string()),
    }
}

fn collect_ts_expr_obligations(expr: &Expr, stmts: &mut Vec<VirStatement>) {
    match expr {
        Expr::Binary {
            op, left, right, ..
        } => {
            collect_ts_expr_obligations(left, stmts);
            collect_ts_expr_obligations(right, stmts);
            if *op == BinaryOp::Div || *op == BinaryOp::Mod {
                let div_cond = VirExpr::Binary(
                    VirBinaryOp::Ne,
                    Box::new(ts_expr_to_vir(right)),
                    Box::new(VirExpr::ConstInt(0, 0)),
                );
                stmts.push(VirStatement::Assert(div_cond, DiagnosticKind::DivisionByZero));
            }
        }
        Expr::Index { object, index, .. } => {
            collect_ts_expr_obligations(object, stmts);
            collect_ts_expr_obligations(index, stmts);
            let non_neg = VirExpr::Binary(
                VirBinaryOp::Ge,
                Box::new(ts_expr_to_vir(index)),
                Box::new(VirExpr::ConstInt(0, 0)),
            );
            stmts.push(VirStatement::Assert(non_neg, DiagnosticKind::OutOfBounds));
        }
        Expr::Assign {
            op, left, right, ..
        } => {
            collect_ts_expr_obligations(left, stmts);
            collect_ts_expr_obligations(right, stmts);
            if *op == AssignOp::DivAssign || *op == AssignOp::ModAssign {
                let div_cond = VirExpr::Binary(
                    VirBinaryOp::Ne,
                    Box::new(ts_expr_to_vir(right)),
                    Box::new(VirExpr::ConstInt(0, 0)),
                );
                stmts.push(VirStatement::Assert(div_cond, DiagnosticKind::DivisionByZero));
            }
        }
        Expr::Member {
            object,
            optional: false,
            ..
        } => {
            collect_ts_expr_obligations(object, stmts);
            if matches!(**object, Expr::Null(_) | Expr::Undefined(_)) {
                stmts.push(VirStatement::Assert(
                    VirExpr::ConstBool(false),
                    DiagnosticKind::NullPointer,
                ));
            }
        }
        Expr::Call { callee, args, .. } | Expr::New { callee, args, .. } => {
            collect_ts_expr_obligations(callee, stmts);
            for a in args {
                collect_ts_expr_obligations(a, stmts);
            }
        }
        Expr::Unary { expr: inner, .. } | Expr::TypeAssertion { expr: inner, .. } => {
            collect_ts_expr_obligations(inner, stmts);
        }
        Expr::Logical { left, right, .. } => {
            collect_ts_expr_obligations(left, stmts);
            collect_ts_expr_obligations(right, stmts);
        }
        Expr::Conditional {
            cond,
            then_expr,
            else_expr,
            ..
        } => {
            collect_ts_expr_obligations(cond, stmts);
            collect_ts_expr_obligations(then_expr, stmts);
            collect_ts_expr_obligations(else_expr, stmts);
        }
        _ => {}
    }
}

fn lower_ts_expr_effects(expr: &Expr, effects: &mut EffectSet) {
    match expr {
        Expr::New { callee, args, .. } => {
            effects.add(Effect::Alloc);
            lower_ts_expr_effects(callee, effects);
            for a in args {
                lower_ts_expr_effects(a, effects);
            }
        }
        Expr::ArrayLit(elems, _) => {
            effects.add(Effect::Alloc);
            for e in elems {
                if let ArrayElem::Expr(inner) | ArrayElem::Spread(inner) = e {
                    lower_ts_expr_effects(inner, effects);
                }
            }
        }
        Expr::Call { callee, args, .. } => {
            if let Expr::Member {
                object, property, ..
            } = &**callee
            {
                if let Expr::Ident(base, _) = &**object {
                    if matches!(base.as_str(), "console" | "fs" | "process")
                        || matches!(property.as_str(), "fetch" | "readFile" | "writeFile")
                    {
                        effects.add(Effect::Io);
                    }
                }
            }
            if let Expr::Ident(name, _) = &**callee {
                if matches!(name.as_str(), "fetch" | "alert" | "prompt") {
                    effects.add(Effect::Io);
                }
            }
            lower_ts_expr_effects(callee, effects);
            for a in args {
                lower_ts_expr_effects(a, effects);
            }
        }
        Expr::Binary { left, right, .. }
        | Expr::Logical { left, right, .. }
        | Expr::Assign { left, right, .. } => {
            lower_ts_expr_effects(left, effects);
            lower_ts_expr_effects(right, effects);
        }
        Expr::Unary { expr: inner, .. }
        | Expr::Update { expr: inner, .. }
        | Expr::TypeAssertion { expr: inner, .. }
        | Expr::Member { object: inner, .. } => {
            lower_ts_expr_effects(inner, effects);
        }
        Expr::Index { object, index, .. } => {
            lower_ts_expr_effects(object, effects);
            lower_ts_expr_effects(index, effects);
        }
        Expr::Conditional {
            cond,
            then_expr,
            else_expr,
            ..
        } => {
            lower_ts_expr_effects(cond, effects);
            lower_ts_expr_effects(then_expr, effects);
            lower_ts_expr_effects(else_expr, effects);
        }
        _ => {}
    }
}

struct TsVirCtx {
    blocks: Vec<VirBasicBlock>,
    cur_label: String,
    cur_stmts: Vec<VirStatement>,
    next_id: usize,
    effects: EffectSet,
}

impl TsVirCtx {
    fn new() -> Self {
        Self {
            blocks: Vec::new(),
            cur_label: "entry".to_string(),
            cur_stmts: Vec::new(),
            next_id: 0,
            effects: EffectSet::pure(),
        }
    }

    fn fresh_label(&mut self, prefix: &str) -> String {
        self.next_id += 1;
        format!("{prefix}_{}", self.next_id)
    }

    fn seal_block(&mut self, terminator: VirTerminator) {
        let label = self.cur_label.clone();
        let statements = std::mem::take(&mut self.cur_stmts);
        self.blocks.push(VirBasicBlock {
            label,
            statements,
            terminator,
        });
    }

    fn start_block(&mut self, label: String) {
        self.cur_label = label;
        self.cur_stmts.clear();
    }
}

fn lower_ts_stmt_to_vir(stmt: &Stmt, ctx: &mut TsVirCtx) {
    match stmt {
        Stmt::Block(block) => {
            for s in &block.stmts {
                lower_ts_stmt_to_vir(s, ctx);
            }
        }
        Stmt::VarDecl { decls, .. } => {
            for d in decls {
                if let Some(ref init) = d.init {
                    collect_ts_expr_obligations(init, &mut ctx.cur_stmts);
                    lower_ts_expr_effects(init, &mut ctx.effects);
                    let mut idents = Vec::new();
                    d.pattern.collect_idents(&mut idents);
                    let val = ts_expr_to_vir(init);
                    for id in idents {
                        ctx.cur_stmts.push(VirStatement::Assign(id, val.clone()));
                    }
                }
            }
        }
        Stmt::Expr(expr, _) => {
            collect_ts_expr_obligations(expr, &mut ctx.cur_stmts);
            lower_ts_expr_effects(expr, &mut ctx.effects);
            if let Expr::Assign {
                op: AssignOp::Assign,
                left,
                right,
                ..
            } = expr
            {
                if let Expr::Ident(name, _) = &**left {
                    ctx.cur_stmts
                        .push(VirStatement::Assign(name.clone(), ts_expr_to_vir(right)));
                }
            }
        }
        Stmt::Return(opt_expr, _) => {
            let ret_vir = opt_expr.as_ref().map(|e| {
                collect_ts_expr_obligations(e, &mut ctx.cur_stmts);
                lower_ts_expr_effects(e, &mut ctx.effects);
                if let Expr::Bool(b, _) = e {
                    VirExpr::ConstInt(if *b { 1 } else { 0 }, 64)
                } else {
                    ts_expr_to_vir(e)
                }
            });
            ctx.seal_block(VirTerminator::Return(ret_vir));
            let unreachable_lbl = ctx.fresh_label("after_ret");
            ctx.start_block(unreachable_lbl);
        }
        Stmt::Throw(expr, _) => {
            ctx.effects.add(Effect::Panic);
            collect_ts_expr_obligations(expr, &mut ctx.cur_stmts);
            lower_ts_expr_effects(expr, &mut ctx.effects);
            ctx.seal_block(VirTerminator::Unreachable);
            let unreachable_lbl = ctx.fresh_label("after_throw");
            ctx.start_block(unreachable_lbl);
        }
        Stmt::If {
            cond,
            then_branch,
            else_branch,
            ..
        } => {
            collect_ts_expr_obligations(cond, &mut ctx.cur_stmts);
            lower_ts_expr_effects(cond, &mut ctx.effects);
            let then_lbl = ctx.fresh_label("if_then");
            let else_lbl = ctx.fresh_label("if_else");
            let merge_lbl = ctx.fresh_label("if_merge");

            ctx.seal_block(VirTerminator::Branch {
                guard: ts_expr_to_vir(cond),
                then_block: then_lbl.clone(),
                else_block: else_lbl.clone(),
            });

            ctx.start_block(then_lbl);
            lower_ts_stmt_to_vir(then_branch, ctx);
            ctx.seal_block(VirTerminator::Goto(merge_lbl.clone()));

            ctx.start_block(else_lbl);
            if let Some(ref eb) = else_branch {
                lower_ts_stmt_to_vir(eb, ctx);
            }
            ctx.seal_block(VirTerminator::Goto(merge_lbl.clone()));

            ctx.start_block(merge_lbl);
        }
        Stmt::While { cond, body, .. } => {
            let hdr_lbl = ctx.fresh_label("while_hdr");
            let body_lbl = ctx.fresh_label("while_body");
            let exit_lbl = ctx.fresh_label("while_exit");

            ctx.seal_block(VirTerminator::Goto(hdr_lbl.clone()));

            ctx.start_block(hdr_lbl.clone());
            collect_ts_expr_obligations(cond, &mut ctx.cur_stmts);
            lower_ts_expr_effects(cond, &mut ctx.effects);
            ctx.seal_block(VirTerminator::Branch {
                guard: ts_expr_to_vir(cond),
                then_block: body_lbl.clone(),
                else_block: exit_lbl.clone(),
            });

            ctx.start_block(body_lbl);
            lower_ts_stmt_to_vir(body, ctx);
            ctx.seal_block(VirTerminator::Goto(hdr_lbl));

            ctx.start_block(exit_lbl);
        }
        Stmt::For {
            init,
            cond,
            update,
            body,
            ..
        } => {
            if let Some(ref fi) = init {
                match fi {
                    ForInit::VarDecl { decls, .. } => {
                        for d in decls {
                            if let Some(ref e) = d.init {
                                collect_ts_expr_obligations(e, &mut ctx.cur_stmts);
                                lower_ts_expr_effects(e, &mut ctx.effects);
                                let mut idents = Vec::new();
                                d.pattern.collect_idents(&mut idents);
                                let val = ts_expr_to_vir(e);
                                for id in idents {
                                    ctx.cur_stmts.push(VirStatement::Assign(id, val.clone()));
                                }
                            }
                        }
                    }
                    ForInit::Expr(e) => {
                        collect_ts_expr_obligations(e, &mut ctx.cur_stmts);
                        lower_ts_expr_effects(e, &mut ctx.effects);
                    }
                }
            }

            let hdr_lbl = ctx.fresh_label("for_hdr");
            let body_lbl = ctx.fresh_label("for_body");
            let exit_lbl = ctx.fresh_label("for_exit");

            ctx.seal_block(VirTerminator::Goto(hdr_lbl.clone()));

            ctx.start_block(hdr_lbl.clone());
            let guard = if let Some(ref c) = cond {
                collect_ts_expr_obligations(c, &mut ctx.cur_stmts);
                lower_ts_expr_effects(c, &mut ctx.effects);
                ts_expr_to_vir(c)
            } else {
                VirExpr::ConstBool(true)
            };
            ctx.seal_block(VirTerminator::Branch {
                guard,
                then_block: body_lbl.clone(),
                else_block: exit_lbl.clone(),
            });

            ctx.start_block(body_lbl);
            lower_ts_stmt_to_vir(body, ctx);
            if let Some(ref u) = update {
                collect_ts_expr_obligations(u, &mut ctx.cur_stmts);
                lower_ts_expr_effects(u, &mut ctx.effects);
            }
            ctx.seal_block(VirTerminator::Goto(hdr_lbl));

            ctx.start_block(exit_lbl);
        }
        _ => {}
    }
}

pub fn lower_callable_to_vir(
    name: &str,
    params: &[Param],
    return_ty: Option<&TypeAnnotation>,
    body: Option<&Block>,
) -> VirFunction {
    let vir_params: Vec<VirParam> = params
        .iter()
        .map(|p| {
            let mut idents = Vec::new();
            p.pattern.collect_idents(&mut idents);
            let pname = idents
                .into_iter()
                .next()
                .unwrap_or_else(|| "_param".to_string());
            VirParam {
                name: pname,
                ty: ts_type_to_vir(p.ty.as_ref()),
            }
        })
        .collect();

    let mut ctx = TsVirCtx::new();
    if let Some(b) = body {
        for s in &b.stmts {
            lower_ts_stmt_to_vir(s, &mut ctx);
        }
    }
    ctx.seal_block(VirTerminator::Return(None));

    let raw = VirFunction {
        name: name.to_string(),
        params: vir_params,
        return_type: ts_type_to_vir(return_ty),
        effects: ctx.effects,
        blocks: ctx.blocks,
    };
    optimize_function(raw)
}

pub fn lower_function_to_vir(func: &Function) -> VirFunction {
    let name = func.name.as_deref().unwrap_or("<anonymous>");
    lower_callable_to_vir(name, &func.params, func.return_ty.as_ref(), func.body.as_ref())
}

pub fn lower_arrow_to_vir(
    name: &str,
    params: &[Param],
    return_ty: Option<&TypeAnnotation>,
    body: &ArrowBody,
) -> VirFunction {
    match body {
        ArrowBody::Block(block) => {
            lower_callable_to_vir(name, params, return_ty, Some(block))
        }
        ArrowBody::Expr(expr) => {
            let vir_params: Vec<VirParam> = params
                .iter()
                .map(|p| {
                    let mut idents = Vec::new();
                    p.pattern.collect_idents(&mut idents);
                    VirParam {
                        name: idents
                            .into_iter()
                            .next()
                            .unwrap_or_else(|| "_param".to_string()),
                        ty: ts_type_to_vir(p.ty.as_ref()),
                    }
                })
                .collect();
            let mut stmts = Vec::new();
            let mut effects = EffectSet::pure();
            collect_ts_expr_obligations(expr, &mut stmts);
            lower_ts_expr_effects(expr, &mut effects);
            let ret_vir = if let Expr::Bool(b, _) = &**expr {
                VirExpr::ConstInt(if *b { 1 } else { 0 }, 64)
            } else {
                ts_expr_to_vir(expr)
            };
            let block = VirBasicBlock {
                label: "entry".to_string(),
                statements: stmts,
                terminator: VirTerminator::Return(Some(ret_vir)),
            };
            let raw = VirFunction {
                name: name.to_string(),
                params: vir_params,
                return_type: ts_type_to_vir(return_ty),
                effects,
                blocks: vec![block],
            };
            optimize_function(raw)
        }
    }
}

pub fn lower_source_file_to_vir(file: &SourceFile) -> Vec<VirFunction> {
    let mut out = Vec::new();
    for stmt in &file.statements {
        match stmt {
            Stmt::FunctionDecl(_) | Stmt::VarDecl { .. } | Stmt::Export(_) => {
                collect_stmt_vir_functions(stmt, &mut out);
            }
            Stmt::ClassDecl(c) => {
                let cname = c.name.as_deref().unwrap_or("<anonymous_class>");
                for m in &c.members {
                    match m {
                        ClassMember::Constructor { params, body, .. } => {
                            out.push(lower_callable_to_vir(
                                &format!("{cname}::constructor"),
                                params,
                                None,
                                body.as_ref(),
                            ));
                        }
                        ClassMember::Method {
                            name,
                            params,
                            return_ty,
                            body,
                            ..
                        } => {
                            out.push(lower_callable_to_vir(
                                &format!("{cname}::{name}"),
                                params,
                                return_ty.as_ref(),
                                body.as_ref(),
                            ));
                        }
                        ClassMember::Field { .. } => {}
                    }
                }
            }
            _ => {}
        }
    }
    out
}
