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
    /// Declared type of a binding (`const reply: FastifyReply`, `(ctx: TestContext) => …`), used
    /// to resolve a member access or a callback signature structurally.
    pub decl_types: HashMap<String, TypeAnnotation>,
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
            decl_types: HashMap::new(),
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

/// One callable signature of a function, method or constructor.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Signature {
    /// Declared type of each positional parameter; `None` when the parameter is optional,
    /// variadic or unannotated.
    pub params: Vec<Option<TypeAnnotation>>,
    /// Number of leading parameters the caller must supply.
    pub required: usize,
    /// The last parameter is a rest parameter, so extra arguments are accepted.
    pub variadic: bool,
    pub return_ty: Option<TypeAnnotation>,
}

impl Signature {
    fn from_params(params: &[Param]) -> Self {
        let mut out = Vec::new();
        let mut required = 0usize;
        let mut variadic = false;
        let mut seen_optional = false;
        for param in params {
            if param.is_rest {
                variadic = true;
            }
            let optional = param.is_optional || param.default_value.is_some() || param.is_rest;
            if optional {
                seen_optional = true;
            } else if !seen_optional {
                required += 1;
            }
            // The declared type is kept even for an optional parameter: `required` records that a
            // caller may omit the argument, while an argument that *is* passed still has this
            // declared type. Dropping it here would erase the callback type of declarations like
            // `constructor(subscribe?: (subscriber: Subscriber<T>) => void)`.
            out.push(param.ty.clone());
        }
        Signature {
            params: out,
            required,
            variadic,
            return_ty: None,
        }
    }

    /// This signature's parameters read as a callable's parameter list. A position the signature
    /// may omit becomes `T | undefined`, because a caller of that signature is allowed to leave it
    /// out and the callee then sees `undefined`. `None` when a position declares no type at all.
    fn param_types(&self) -> Option<Vec<TypeAnnotation>> {
        let mut out = Vec::with_capacity(self.params.len());
        for (index, ty) in self.params.iter().enumerate() {
            let ty = ty.clone()?;
            let is_rest = self.variadic && index + 1 == self.params.len();
            if index >= self.required && !is_rest {
                out.push(TypeAnnotation::Union(vec![
                    ty,
                    TypeAnnotation::Basic("undefined".to_string()),
                ]));
            } else {
                out.push(ty);
            }
        }
        Some(out)
    }

    /// Whether a call with `argc` arguments can select this overload.
    pub fn accepts(&self, argc: usize) -> bool {
        argc >= self.required && (self.variadic || argc <= self.params.len())
    }
}

/// The structural members of a declared type.
#[derive(Debug, Clone, Default)]
pub struct TypeShape {
    pub type_params: Vec<String>,
    /// `extends` / `implements` clauses, followed when a member is not declared directly.
    pub bases: Vec<TypeAnnotation>,
    /// Call signatures: `interface Mapper { (issue: X): Y }`.
    pub calls: Vec<Signature>,
    /// Constructor signatures of a class.
    pub constructors: Vec<Signature>,
    pub methods: HashMap<String, Vec<Signature>>,
    pub props: HashMap<String, TypeAnnotation>,
    /// `type X = …` right-hand side when it is not itself a member list.
    pub alias: Option<TypeAnnotation>,
}

impl TypeShape {
    fn add_members(&mut self, members: &[InterfaceMember]) {
        for member in members {
            match member {
                InterfaceMember::Call {
                    params,
                    required,
                    variadic,
                    return_ty,
                } => self.calls.push(Signature {
                    params: params.clone(),
                    required: *required,
                    variadic: *variadic,
                    return_ty: return_ty.clone(),
                }),
                InterfaceMember::Method {
                    name,
                    params,
                    required,
                    variadic,
                    return_ty,
                    is_static,
                } => {
                    if !*is_static {
                        self.methods
                            .entry(name.clone())
                            .or_default()
                            .push(Signature {
                                params: params.clone(),
                                required: *required,
                                variadic: *variadic,
                                return_ty: return_ty.clone(),
                            });
                    }
                }
                InterfaceMember::Property { name, ty, is_static } => {
                    if !*is_static {
                        if let Some(ty) = ty {
                            self.props.insert(name.clone(), ty.clone());
                        }
                    }
                }
            }
        }
    }

    /// Declaration merging: `interface X` written twice contributes the members of both.
    fn merge(&mut self, other: TypeShape) {
        if self.type_params.is_empty() {
            self.type_params = other.type_params;
        }
        self.bases.extend(other.bases);
        self.calls.extend(other.calls);
        self.constructors.extend(other.constructors);
        for (name, mut sigs) in other.methods {
            self.methods.entry(name).or_default().append(&mut sigs);
        }
        for (name, ty) in other.props {
            self.props.entry(name).or_insert(ty);
        }
        if self.alias.is_none() {
            self.alias = other.alias;
        }
    }
}

/// Project-wide index of declared types, callable signatures and module resolution.
///
/// A callback passed to a helper that lives in another file, a method reached through a declared
/// interface, and a parameter annotated with a type from `node_modules` are all typed from the
/// declarations recorded here. Only declarations are indexed — a file is never a verification
/// target because it was pulled in as a dependency.
#[derive(Debug, Clone, Default)]
pub struct ProjectIndex {
    /// normalized file -> exported binding -> overload signatures
    exports: HashMap<String, HashMap<String, Vec<Signature>>>,
    /// normalized file -> type name -> structural shape (dotted names for `namespace N`)
    types: HashMap<String, HashMap<String, TypeShape>>,
    /// type name -> shape for ambient global declarations (`.d.ts` without module syntax)
    globals: HashMap<String, TypeShape>,
    /// normalized file -> declared type of a value binding (`declare const app: App`)
    value_types: HashMap<String, HashMap<String, TypeAnnotation>>,
    /// ambient global value bindings (`declare const app: App`)
    global_value_types: HashMap<String, TypeAnnotation>,
    /// ambient global callables (`declare function f(…)`)
    global_values: HashMap<String, Vec<Signature>>,
    /// normalized file -> local import name -> normalized target module
    imports: HashMap<String, HashMap<String, String>>,
    /// normalized file -> `export … from` re-exports (target, specifiers)
    reexports: HashMap<String, Vec<(String, Vec<String>)>>,
    /// bare specifier -> pseudo file key of a `declare module "specifier"` block
    ambient_modules: HashMap<String, String>,
    /// Imports that named no module when the importing file was recorded. A `declare module`
    /// block may be declared in a file recorded later, so they are retried in `link`.
    pending_imports: Vec<(String, String, String)>,
    /// Declaration files read from `node_modules` or a `typeRoots` directory. These are indexed
    /// for typing only and never counted as audit targets.
    pub module_files: usize,
    /// Bare specifiers that resolved to a declaration file on disk.
    pub resolved_bare: usize,
    /// Package-manager lockfiles found next to the audited corpus.
    pub lock_state: Vec<String>,
    /// Human-readable resolution diagnostics for `LangAudit::notes`.
    pub notes: Vec<String>,
}

#[derive(Default)]
struct FileDecls {
    exports: HashMap<String, Vec<Signature>>,
    types: HashMap<String, TypeShape>,
    value_types: HashMap<String, TypeAnnotation>,
    imports: HashMap<String, String>,
    reexports: Vec<(String, Vec<String>)>,
    globals: HashMap<String, TypeShape>,
    global_values: HashMap<String, Vec<Signature>>,
    global_value_types: HashMap<String, TypeAnnotation>,
    ambient_modules: Vec<(String, String)>,
}

impl ProjectIndex {
    /// Record the lockfile state next to `entry` so the audit can report which dependency
    /// installation the type index was built from.
    pub fn prime(&mut self, entry: &str) {
        let mut dir = if std::path::Path::new(entry).is_dir() {
            std::path::PathBuf::from(entry)
        } else {
            match std::path::Path::new(entry).parent() {
                Some(parent) => parent.to_path_buf(),
                None => return,
            }
        };
        for _ in 0..10 {
            for name in [
                "pnpm-lock.yaml",
                "package-lock.json",
                "npm-shrinkwrap.json",
                "yarn.lock",
                "bun.lockb",
                "bun.lock",
            ] {
                if dir.join(name).is_file() && !self.lock_state.iter().any(|s| s == name) {
                    self.lock_state.push(name.to_string());
                }
            }
            if !self.lock_state.is_empty() {
                return;
            }
            if !dir.pop() {
                return;
            }
        }
    }

    pub fn has_file(&self, file: &str) -> bool {
        self.types.contains_key(&normalize_path(file))
    }

    pub fn is_empty(&self) -> bool {
        self.types.is_empty()
    }

    /// Modules imported by `file`, so a driver can pull their declarations into the index.
    pub fn import_targets(&self, file: &str) -> Vec<String> {
        self.imports
            .get(&normalize_path(file))
            .map(|m| m.values().cloned().collect())
            .unwrap_or_default()
    }

    /// Modules this file re-exports (`export * from '…'`, `export { x } from '…'`). A package
    /// publishes its types through re-exports, so a driver that only follows imports indexes the
    /// entry declaration file and none of the declarations it actually exports.
    pub fn reexport_targets(&self, file: &str) -> Vec<String> {
        self.reexports
            .get(&normalize_path(file))
            .map(|links| links.iter().map(|(target, _)| target.clone()).collect())
            .unwrap_or_default()
    }

    pub fn record_file(&mut self, file: &str, source_file: &SourceFile) {
        let key = normalize_path(file);
        let ambient = is_declaration_file(file) && !has_module_syntax(&source_file.statements);
        let mut decls = FileDecls::default();
        self.collect_block(file, &source_file.statements, None, false, ambient, &mut decls);

        // A barrel file (`export * from './decorators'`) declares nothing of its own; dropping it
        // would lose the only record of what the package re-exports.
        if !decls.exports.is_empty()
            || !decls.types.is_empty()
            || !decls.imports.is_empty()
            || !decls.reexports.is_empty()
        {
            self.exports.insert(key.clone(), decls.exports);
            self.types.insert(key.clone(), decls.types);
            self.imports.insert(key.clone(), decls.imports);
            self.reexports.insert(key.clone(), decls.reexports);
            self.value_types.insert(key.clone(), decls.value_types);
        }
        for (name, shape) in decls.globals {
            self.globals.entry(name).or_default().merge(shape);
        }
        for (name, sigs) in decls.global_values {
            self.global_values.entry(name).or_default().extend(sigs);
        }
        for (name, ty) in decls.global_value_types {
            self.global_value_types.entry(name).or_insert(ty);
        }
        for (spec, pseudo) in decls.ambient_modules {
            self.ambient_modules.entry(spec).or_insert(pseudo);
        }
    }

    fn collect_block(
        &mut self,
        file: &str,
        stmts: &[Stmt],
        prefix: Option<&str>,
        exported: bool,
        ambient_global: bool,
        decls: &mut FileDecls,
    ) {
        for stmt in stmts {
            match stmt {
                Stmt::Import(imp) => {
                    match self.resolve_import(file, &imp.source) {
                        Some(target) => {
                            for spec in &imp.specifiers {
                                decls.imports.insert(spec.clone(), target.clone());
                            }
                        }
                        None => {
                            for spec in &imp.specifiers {
                                self.pending_imports.push((
                                    normalize_path(file),
                                    spec.clone(),
                                    imp.source.clone(),
                                ));
                            }
                        }
                    }
                }
                Stmt::ImportEquals { name, source, .. } => {
                    match self.resolve_import(file, source) {
                        Some(target) => {
                            decls.imports.insert(name.clone(), target);
                        }
                        None => self.pending_imports.push((
                            normalize_path(file),
                            name.clone(),
                            source.clone(),
                        )),
                    }
                }
                Stmt::Export(exp) => {
                    if let Some(inner) = &exp.decl {
                        self.collect_block(file, std::slice::from_ref(inner), prefix, true, ambient_global, decls);
                    } else if let Some(source) = &exp.source {
                        if let Some(target) = self.resolve_import(file, source) {
                            decls.reexports.push((target, exp.specifiers.clone()));
                        }
                    }
                }
                Stmt::ExportAssign { .. } => {
                    // `export = value` publishes an existing binding; the binding itself is
                    // already indexed from its own declaration.
                }
                Stmt::Declare { inner, .. } => {
                    self.collect_block(file, std::slice::from_ref(inner), prefix, exported, ambient_global, decls);
                }
                Stmt::TsModule {
                    name,
                    is_global,
                    is_external,
                    stmts,
                    ..
                } => {
                    if *is_global {
                        self.collect_block(file, stmts, prefix, true, true, decls);
                        continue;
                    }
                    let Some(name) = name else { continue };
                    if name.contains('*') {
                        // Wildcard module declarations (`declare module "*.css"`) stand for
                        // arbitrary files; nothing can be inferred from the pattern itself.
                        continue;
                    }
                    if *is_external {
                        // `declare module "pkg" { … }`: the block's own declarations are that
                        // module's exports. They live under a pseudo file so a bare specifier
                        // can resolve to them when no package is installed.
                        let pseudo = format!("module:{name}");
                        let mut block = FileDecls::default();
                        self.collect_block(file, stmts, None, true, false, &mut block);
                        let exports = self.exports.entry(pseudo.clone()).or_default();
                        for (key, sigs) in block.exports {
                            exports.entry(key).or_default().extend(sigs);
                        }
                        let types = self.types.entry(pseudo.clone()).or_default();
                        for (key, shape) in block.types {
                            types.entry(key).or_default().merge(shape);
                        }
                        let values = self.value_types.entry(pseudo.clone()).or_default();
                        for (key, ty) in block.value_types {
                            values.entry(key).or_insert(ty);
                        }
                        self.ambient_modules.entry(name.clone()).or_insert(pseudo);
                    } else {
                        let qualified = match prefix {
                            Some(p) => format!("{p}.{name}"),
                            None => name.clone(),
                        };
                        self.collect_block(file, stmts, Some(&qualified), exported, ambient_global, decls);
                    }
                }
                Stmt::FunctionDecl(function) => {
                    let Some(name) = &function.name else { continue };
                    let qualified = qualify(prefix, name);
                    let mut sig = Signature::from_params(&function.params);
                    sig.return_ty = function.return_ty.clone();
                    if ambient_global {
                        decls.global_values.entry(qualified.clone()).or_default().push(sig.clone());
                    }
                    if exported {
                        decls.exports.entry(qualified).or_default().push(sig);
                    }
                }
                Stmt::VarDecl { decls: vars, .. } => {
                    for decl in vars {
                        let mut names = Vec::new();
                        decl.pattern.collect_idents(&mut names);
                        // CommonJS: `const x = require("...")` / `const { a, b } = require("...")`
                        if let Some(Expr::Call { callee, args, .. }) = &decl.init {
                            if matches!(&**callee, Expr::Ident(n, _) if n == "require") {
                                if let Some(Expr::StringLit(spec, _)) = args.first() {
                                    match self.resolve_import(file, spec) {
                                        Some(target) => {
                                            for name in &names {
                                                decls.imports.insert(name.clone(), target.clone());
                                            }
                                        }
                                        None => {
                                            for name in &names {
                                                self.pending_imports.push((
                                                    normalize_path(file),
                                                    name.clone(),
                                                    spec.clone(),
                                                ));
                                            }
                                        }
                                    }
                                }
                            }
                        }
                        let sig = declared_signature(&decl.ty, &decl.init);
                        for name in names {
                            let qualified = qualify(prefix, &name);
                            if let Some(ty) = &decl.ty {
                                if ambient_global {
                                    decls.global_value_types.entry(qualified.clone()).or_insert(ty.clone());
                                }
                                decls.value_types.entry(qualified.clone()).or_insert(ty.clone());
                            }
                            if let Some(sig) = &sig {
                                if ambient_global {
                                    decls.global_values.entry(qualified.clone()).or_default().push(sig.clone());
                                }
                                if exported {
                                    decls.exports.entry(qualified).or_default().push(sig.clone());
                                }
                            }
                        }
                    }
                }
                Stmt::Expr(
                    Expr::Assign {
                        left: target,
                        right: value,
                        ..
                    },
                    _,
                ) => {
                    if let Expr::Member {
                        object, property, ..
                    } = &**target
                    {
                        if matches!(&**object, Expr::Ident(o, _) if o == "module")
                            && property == "exports"
                        {
                            if let Expr::ObjectLit(props, _) = &**value {
                                for p in props {
                                    if let ObjectProp::Property {
                                        key: Expr::Ident(k, _) | Expr::StringLit(k, _),
                                        value: v,
                                        ..
                                    } = p
                                    {
                                        if let Some(sig) =
                                            declared_signature(&None, &Some(v.clone()))
                                        {
                                            decls
                                                .exports
                                                .entry(k.clone())
                                                .or_default()
                                                .push(sig);
                                        }
                                    }
                                }
                            } else if let Some(sig) =
                                declared_signature(&None, &Some((**value).clone()))
                            {
                                decls
                                    .exports
                                    .entry("default".to_string())
                                    .or_default()
                                    .push(sig);
                            }
                        } else if matches!(&**object, Expr::Ident(o, _) if o == "exports") {
                            if let Some(sig) = declared_signature(&None, &Some((**value).clone())) {
                                decls
                                    .exports
                                    .entry(property.clone())
                                    .or_default()
                                    .push(sig);
                            }
                        }
                    }
                }
                Stmt::InterfaceDecl(interface) => {
                    let qualified = qualify(prefix, &interface.name);
                    let shape = shape_from_interface(interface);
                    if ambient_global {
                        decls.globals.entry(qualified.clone()).or_default().merge(shape.clone());
                    }
                    decls.types.entry(qualified).or_default().merge(shape);
                }
                Stmt::TypeAliasDecl(alias) => {
                    let qualified = qualify(prefix, &alias.name);
                    let shape = shape_from_alias(alias);
                    if ambient_global {
                        decls.globals.entry(qualified.clone()).or_default().merge(shape.clone());
                    }
                    decls.types.entry(qualified).or_default().merge(shape);
                }
                Stmt::ClassDecl(class) => {
                    let Some(name) = &class.name else { continue };
                    let qualified = qualify(prefix, name);
                    let shape = shape_from_class(class);
                    if ambient_global {
                        decls.globals.entry(qualified.clone()).or_default().merge(shape.clone());
                    }
                    decls.types.entry(qualified.clone()).or_default().merge(shape);
                }
                Stmt::EnumDecl(enumeration) => {
                    let qualified = qualify(prefix, &enumeration.name);
                    let shape = TypeShape {
                        props: enumeration
                            .members
                            .iter()
                            .map(|m| (m.name.clone(), TypeAnnotation::Basic("number".to_string())))
                            .collect(),
                        ..Default::default()
                    };
                    if ambient_global {
                        decls.globals.entry(qualified.clone()).or_default().merge(shape.clone());
                    }
                    decls.types.entry(qualified).or_default().merge(shape);
                }
                Stmt::Empty(_) => {}
                _ => {}
            }
        }
    }

    /// Expand `export … from` chains so an index module exposes the bindings it forwards, and
    /// retry imports that only an ambient `declare module` block in a later file can satisfy.
    pub fn link(&mut self) {
        let pending = std::mem::take(&mut self.pending_imports);
        for (file, local, spec) in pending {
            let Some(target) = self.resolve_import(&file, &spec) else {
                continue;
            };
            self.imports
                .entry(file)
                .or_default()
                .insert(local, target);
        }
        // A barrel (`export { X } from './x'`) declares nothing itself, so it may be absent from
        // `exports` while carrying the package's only re-export links.
        let mut files: Vec<String> = self.exports.keys().cloned().collect();
        files.extend(self.reexports.keys().cloned());
        files.sort();
        files.dedup();
        for file in &files {
            let mut exports = self.exports.get(file).cloned().unwrap_or_default();
            let mut types = self.types.get(file).cloned().unwrap_or_default();
            let mut seen: HashSet<String> = HashSet::new();
            seen.insert(file.clone());
            self.expand_reexports(file, &mut exports, &mut types, &mut seen, 0);
            self.exports.insert(file.clone(), exports);
            self.types.insert(file.clone(), types);
        }
    }

    fn expand_reexports(
        &self,
        file: &str,
        exports: &mut HashMap<String, Vec<Signature>>,
        types: &mut HashMap<String, TypeShape>,
        seen: &mut HashSet<String>,
        depth: usize,
    ) {
        if depth > 8 {
            return;
        }
        let Some(links) = self.reexports.get(file) else {
            return;
        };
        for (target, specs) in links.clone() {
            if !seen.insert(target.clone()) {
                continue;
            }
            let target_exports = self.exports.get(&target).cloned().unwrap_or_default();
            let target_types = self.types.get(&target).cloned().unwrap_or_default();
            if specs.len() == 1 && specs[0] == "*" {
                for (name, sig) in target_exports.iter() {
                    exports.entry(name.clone()).or_insert_with(|| sig.clone());
                }
                for (name, shape) in target_types.iter() {
                    types.entry(name.clone()).or_insert_with(|| shape.clone());
                }
                self.expand_reexports(&target, exports, types, seen, depth + 1);
            } else {
                for spec in &specs {
                    if let Some(sig) = target_exports.get(spec) {
                        exports.insert(spec.clone(), sig.clone());
                    }
                    if let Some(shape) = target_types.get(spec) {
                        types.insert(spec.clone(), shape.clone());
                    }
                }
            }
        }
    }

    /// Look a type up by name as seen from `from`: the file itself, then an imported module,
    /// then an ambient global declaration.
    fn shape_of(&self, from: &str, name: &str) -> Option<&TypeShape> {
        let key = normalize_path(from);
        if let Some(shape) = self.types.get(&key).and_then(|m| m.get(name)) {
            return Some(shape);
        }
        if let Some(shape) = self.globals.get(name) {
            return Some(shape);
        }
        let scope = name.rsplit_once('.').map(|(scope, member)| (scope, member));
        if let Some((scope, member)) = scope {
            if let Some(target) = self.imports.get(&key).and_then(|m| m.get(scope)) {
                if let Some(shape) = self.types.get(target).and_then(|m| m.get(member)) {
                    return Some(shape);
                }
                let flattened = format!("{scope}.{member}");
                if let Some(shape) = self.types.get(target).and_then(|m| m.get(&flattened)) {
                    return Some(shape);
                }
            }
            if let Some(pseudo) = self.ambient_modules.get(scope) {
                if let Some(shape) = self.types.get(pseudo).and_then(|m| m.get(member)) {
                    return Some(shape);
                }
            }
        }
        if let Some(target) = self.imports.get(&key).and_then(|m| m.get(name)) {
            if let Some(shape) = self.types.get(target).and_then(|m| m.get(name)) {
                return Some(shape);
            }
        }
        if let Some(pseudo) = self.ambient_modules.get(name) {
            if let Some(shape) = self.types.get(pseudo).and_then(|m| m.get(name)) {
                return Some(shape);
            }
        }
        None
    }

    fn substitution(&self, shape: &TypeShape, args: &[TypeAnnotation]) -> HashMap<String, TypeAnnotation> {
        let mut subst = HashMap::new();
        for (index, param) in shape.type_params.iter().enumerate() {
            match args.get(index) {
                Some(arg) => {
                    subst.insert(param.clone(), arg.clone());
                }
                // A type parameter the call did not supply stays itself. It is neither `null`
                // nor `undefined` unless the declaration said so, which substitution preserves.
                None => {}
            }
        }
        subst
    }

    /// Structural lookup of `prop` on `recv`. Returns the callable signatures of the member and
    /// its declared type.
    fn member_lookup(
        &self,
        from: &str,
        recv: &TypeAnnotation,
        prop: &str,
        depth: usize,
        seen: &mut HashSet<String>,
    ) -> (Vec<Signature>, Option<TypeAnnotation>) {
        if depth > 10 {
            return (Vec::new(), None);
        }
        match recv {
            TypeAnnotation::Basic(name) => self.member_of_named(from, name, &[], prop, depth, seen),
            TypeAnnotation::Generic(name, args) => {
                self.member_of_named(from, name, args, prop, depth, seen)
            }
            TypeAnnotation::TypeLiteral(members) => member_in_members(members, prop),
            TypeAnnotation::Function { params, return_ty } => match prop {
                "call" | "apply" | "bind" => (
                    vec![Signature {
                        params: params.iter().cloned().map(Some).collect(),
                        required: params.len(),
                        variadic: false,
                        return_ty: Some((**return_ty).clone()),
                    }],
                    None,
                ),
                _ => (Vec::new(), None),
            },
            TypeAnnotation::Array(_) | TypeAnnotation::Tuple(_) => match prop {
                "length" => (Vec::new(), Some(TypeAnnotation::Basic("number".to_string()))),
                _ => (Vec::new(), None),
            },
            TypeAnnotation::Union(parts) => {
                // A member is only proved when every arm of the union declares it the same way;
                // `Foo | null` therefore proves nothing about `Foo`'s members.
                let mut result: Option<(Vec<Signature>, Option<TypeAnnotation>)> = None;
                for part in parts {
                    let found = self.member_lookup(from, part, prop, depth + 1, seen);
                    if found.0.is_empty() && found.1.is_none() {
                        return (Vec::new(), None);
                    }
                    match &result {
                        None => result = Some(found),
                        Some(previous) if *previous == found => {}
                        Some(_) => return (Vec::new(), None),
                    }
                }
                result.unwrap_or_default()
            }
            TypeAnnotation::Intersection(parts) => {
                for part in parts {
                    let found = self.member_lookup(from, part, prop, depth + 1, seen);
                    if !found.0.is_empty() || found.1.is_some() {
                        return found;
                    }
                }
                (Vec::new(), None)
            }
            _ => (Vec::new(), None),
        }
    }

    fn member_of_named(
        &self,
        from: &str,
        name: &str,
        args: &[TypeAnnotation],
        prop: &str,
        depth: usize,
        seen: &mut HashSet<String>,
    ) -> (Vec<Signature>, Option<TypeAnnotation>) {
        let Some(shape) = self.shape_of(from, name) else {
            return (Vec::new(), None);
        };
        let marker = format!("{}::{name}", normalize_path(from));
        if !seen.insert(marker.clone()) {
            return (Vec::new(), None);
        }
        let subst = self.substitution(shape, args);
        let found = self.member_of_shape(from, shape, &subst, prop, depth, seen);
        seen.remove(&marker);
        found
    }

    fn member_of_shape(
        &self,
        from: &str,
        shape: &TypeShape,
        subst: &HashMap<String, TypeAnnotation>,
        prop: &str,
        depth: usize,
        seen: &mut HashSet<String>,
    ) -> (Vec<Signature>, Option<TypeAnnotation>) {
        if let Some(sigs) = shape.methods.get(prop) {
            return (
                sigs.iter()
                    .map(|sig| substitute_signature(sig, subst))
                    .collect(),
                None,
            );
        }
        if let Some(ty) = shape.props.get(prop) {
            let ty = substitute_type(ty, subst);
            let sigs = match &ty {
                TypeAnnotation::Function { params, return_ty } => vec![Signature {
                    params: params.iter().cloned().map(Some).collect(),
                    required: params.len(),
                    variadic: false,
                    return_ty: Some((**return_ty).clone()),
                }],
                _ => Vec::new(),
            };
            return (sigs, Some(ty));
        }
        if let Some(alias) = &shape.alias {
            let alias = substitute_type(alias, subst);
            let found = self.member_lookup(from, &alias, prop, depth + 1, seen);
            if !found.0.is_empty() || found.1.is_some() {
                return found;
            }
        }
        let mut result: Option<(Vec<Signature>, Option<TypeAnnotation>)> = None;
        for base in &shape.bases {
            let base = substitute_type(base, subst);
            let found = self.member_lookup(from, &base, prop, depth + 1, seen);
            if found.0.is_empty() && found.1.is_none() {
                continue;
            }
            match &result {
                None => result = Some(found),
                Some(previous) if *previous == found => {}
                // Two bases disagree: neither declaration is authoritative.
                Some(_) => return (Vec::new(), None),
            }
        }
        result.unwrap_or_default()
    }

    /// Declared callable signatures of `prop` on `recv`.
    pub fn member_sigs(&self, from: &str, recv: &TypeAnnotation, prop: &str) -> Vec<Signature> {
        let mut seen = HashSet::new();
        self.member_lookup(from, recv, prop, 0, &mut seen).0
    }

    /// Declared type of `prop` on `recv`, when the declaration guarantees the member exists.
    pub fn member_type(&self, from: &str, recv: &TypeAnnotation, prop: &str) -> Option<TypeAnnotation> {
        let mut seen = HashSet::new();
        self.member_lookup(from, recv, prop, 0, &mut seen).1
    }

    /// Constructor overloads of `recv` (`new X(…)`).
    pub fn constructor_sigs(&self, from: &str, recv: &TypeAnnotation) -> Vec<Signature> {
        let (name, args): (&str, &[TypeAnnotation]) = match recv {
            TypeAnnotation::Basic(name) => (name.as_str(), &[]),
            TypeAnnotation::Generic(name, args) => (name.as_str(), args.as_slice()),
            _ => return Vec::new(),
        };
        let Some(shape) = self.shape_of(from, name) else {
            return Vec::new();
        };
        let subst = self.substitution(shape, args);
        shape
            .constructors
            .iter()
            .map(|sig| substitute_signature(sig, &subst))
            .collect()
    }

    /// Resolve a type reference written in `from` (`errors.Mapper`, an imported `Handler`, or a
    /// plain name) to its declaration.
    pub fn resolve_type(&self, from: &str, ty: &TypeAnnotation) -> Option<TypeAnnotation> {
        let (name, args) = match ty {
            TypeAnnotation::Basic(name) => (name.as_str(), &[][..]),
            TypeAnnotation::Generic(name, args) => (name.as_str(), args.as_slice()),
            _ => return None,
        };
        let shape = self.shape_of(from, name)?;
        let subst = self.substitution(shape, args);
        if let Some(first) = shape.calls.first() {
            if let Some(params) = first
                .param_types()
                .map(|params| params.iter().map(|t| substitute_type(t, &subst)).collect())
            {
                return Some(TypeAnnotation::Function {
                    params,
                    return_ty: Box::new(
                        first
                            .return_ty
                            .clone()
                            .map(|t| substitute_type(&t, &subst))
                            .unwrap_or(TypeAnnotation::Void),
                    ),
                });
            }
        }
        if let Some(alias) = &shape.alias {
            return Some(substitute_type(alias, &subst));
        }
        Some(TypeAnnotation::Object)
    }

    /// Overload list of `name` imported from another module of `file`.
    pub fn imported_sigs(&self, file: &str, name: &str) -> Option<Vec<Signature>> {
        let key = normalize_path(file);
        let target = self.imports.get(&key)?.get(name)?;
        self.exports.get(target)?.get(name).cloned()
    }

    /// Overload list of `member` reached through a namespace import `ns` in `file`.
    pub fn namespace_member_sigs(
        &self,
        file: &str,
        ns: &str,
        member: &str,
    ) -> Option<Vec<Signature>> {
        let key = normalize_path(file);
        let target = self.imports.get(&key)?.get(ns)?;
        let flat = format!("{ns}.{member}");
        self.exports
            .get(target)?
            .get(member)
            .or_else(|| self.exports.get(target)?.get(&flat))
            .cloned()
    }

    /// Overload list of an ambient global callable (`declare function …`).
    pub fn global_value_sigs(&self, name: &str) -> Option<Vec<Signature>> {
        self.global_values.get(name).cloned()
    }

    /// Declared type of a value binding (`const reply: FastifyReply`).
    pub fn value_type(&self, file: &str, name: &str) -> Option<TypeAnnotation> {
        let key = normalize_path(file);
        if let Some(ty) = self.value_types.get(&key).and_then(|m| m.get(name)) {
            return Some(ty.clone());
        }
        if let Some(ty) = self.global_value_types.get(name) {
            return Some(ty.clone());
        }
        let target = self.imports.get(&key)?.get(name)?;
        self.value_types.get(target)?.get(name).cloned()
    }

    /// Resolve an import specifier: relative paths directly, bare specifiers through the nearest
    /// `tsconfig.json` `paths`/`baseUrl`, then through `node_modules` (`@types` included).
    fn resolve_import(&mut self, from: &str, spec: &str) -> Option<String> {
        if spec.starts_with('.') {
            return resolve_module(from, spec);
        }
        if spec.starts_with('/') {
            return resolve_variants(std::path::Path::new(spec));
        }
        if let Some(found) = resolve_through_tsconfig(from, spec) {
            self.resolved_bare += 1;
            return Some(found);
        }
        if let Some(found) = resolve_node_module(from, spec) {
            self.resolved_bare += 1;
            return Some(found);
        }
        self.ambient_modules.get(spec).cloned()
    }

    /// Declaration files that every compilation of `entries` includes without an import:
    /// `compilerOptions.types` and `typeRoots` (defaulting to `node_modules/@types`).
    pub fn type_root_files(&self, entries: &[String], limit: usize) -> Vec<String> {
        let mut out = Vec::new();
        let mut seen_dirs = HashSet::new();
        for entry in entries {
            let Some(cfg) = nearest_tsconfig(entry) else {
                continue;
            };
            if !seen_dirs.insert(cfg.dir.clone()) {
                continue;
            }
            if !cfg.types.is_empty() {
                // A `types` entry names an `@types` package, looked up in every
                // `node_modules/@types` between the project directory and the filesystem root, so a
                // workspace member still resolves the types hoisted to the workspace root.
                let roots = effective_type_roots(&cfg.dir);
                for name in &cfg.types {
                    let package = types_dir_name(name);
                    for root in &roots {
                        if let Some(found) = resolve_package_dir(&root.join(&package), "") {
                            out.push(found);
                            break;
                        }
                    }
                }
                continue;
            }
            // An explicit `typeRoots` list replaces the implicit `node_modules/@types` directory.
            let roots: Vec<std::path::PathBuf> = if cfg.type_roots.is_empty() {
                // A corpus without `@types` yields nothing.
                effective_type_roots(&cfg.dir)
            } else {
                cfg.type_roots
                    .iter()
                    .map(|root| std::path::Path::new(&cfg.dir).join(root))
                    .collect()
            };
            for root in roots {
                let Ok(entries) = std::fs::read_dir(&root) else {
                    continue;
                };
                for entry in entries.flatten() {
                    if out.len() >= limit {
                        return out;
                    }
                    let path = entry.path();
                    if path.is_dir() {
                        if let Some(found) = resolve_package_dir(&path, "") {
                            out.push(found);
                        }
                    }
                }
            }
        }
        out
    }
}

/// TypeScript's implicit type roots: every `node_modules/@types` directory on the path from the
/// project directory upward, nearest first. A member of a workspace does not have its own
/// `node_modules`, yet the compiler still sees the types installed at the workspace root.
fn effective_type_roots(dir: &str) -> Vec<std::path::PathBuf> {
    let mut roots = Vec::new();
    let mut current = std::path::Path::new(dir).to_path_buf();
    for _ in 0..24 {
        let candidate = current.join("node_modules").join("@types");
        if candidate.is_dir() {
            roots.push(candidate);
        }
        if !current.pop() {
            break;
        }
    }
    roots
}

fn qualify(prefix: Option<&str>, name: &str) -> String {
    match prefix {
        Some(prefix) => format!("{prefix}.{name}"),
        None => name.to_string(),
    }
}

fn is_declaration_file(path: &str) -> bool {
    let lower = path.to_lowercase();
    lower.ends_with(".d.ts") || lower.ends_with(".d.mts") || lower.ends_with(".d.cts")
}

/// Module syntax at the top level makes a declaration file a module; without it every
/// declaration in the file is ambient and global.
fn has_module_syntax(stmts: &[Stmt]) -> bool {
    stmts.iter().any(|stmt| match stmt {
        Stmt::Import(_) | Stmt::Export(_) | Stmt::ImportEquals { .. } | Stmt::ExportAssign { .. } => {
            true
        }
        Stmt::Declare { inner, .. } => has_module_syntax(std::slice::from_ref(inner)),
        _ => false,
    })
}

fn shape_from_interface(interface: &Interface) -> TypeShape {
    let mut shape = TypeShape {
        type_params: interface.type_params.clone(),
        bases: interface.extends.clone(),
        ..Default::default()
    };
    shape.add_members(&interface.members);
    shape
}

fn shape_from_alias(alias: &TypeAlias) -> TypeShape {
    let mut shape = TypeShape {
        type_params: alias.type_params.clone(),
        ..Default::default()
    };
    match &alias.ty {
        TypeAnnotation::TypeLiteral(members) => shape.add_members(members),
        TypeAnnotation::Function { params, return_ty } => shape.calls.push(Signature {
            params: params.iter().cloned().map(Some).collect(),
            required: params.len(),
            variadic: false,
            return_ty: Some((**return_ty).clone()),
        }),
        TypeAnnotation::Intersection(parts) => shape.bases.extend(parts.clone()),
        other => shape.alias = Some(other.clone()),
    }
    shape
}

fn shape_from_class(class: &Class) -> TypeShape {
    let mut shape = TypeShape {
        type_params: class.type_params.clone(),
        ..Default::default()
    };
    if let Some(Expr::Ident(name, _)) = &class.extends {
        shape.bases.push(TypeAnnotation::Basic(name.clone()));
    }
    shape.bases.extend(class.implements.clone());
    for member in &class.members {
        match member {
            ClassMember::Constructor { params, .. } => {
                shape.constructors.push(Signature::from_params(params))
            }
            ClassMember::Method {
                name,
                is_static: false,
                params,
                return_ty,
                kind,
                ..
            } => {
                // A setter has no readable value; a getter and a plain method are callable.
                if *kind == MethodKind::Setter {
                    continue;
                }
                let mut sig = Signature::from_params(params);
                sig.return_ty = return_ty.clone();
                shape.methods.entry(name.clone()).or_default().push(sig);
            }
            ClassMember::Field {
                name,
                is_static: false,
                ty: Some(ty),
                ..
            } => {
                shape.props.insert(name.clone(), ty.clone());
            }
            _ => {}
        }
    }
    shape
}

/// The callable signature a variable annotation or initializer gives a binding.
fn declared_signature(
    ty: &Option<TypeAnnotation>,
    init: &Option<Expr>,
) -> Option<Signature> {
    if let Some(TypeAnnotation::Function { params, return_ty }) = ty {
        return Some(Signature {
            params: params.iter().cloned().map(Some).collect(),
            required: params.len(),
            variadic: false,
            return_ty: Some((**return_ty).clone()),
        });
    }
    match init {
        Some(Expr::ArrowFunction { params, return_ty, .. }) => {
            let mut sig = Signature::from_params(params);
            sig.return_ty = return_ty.clone();
            Some(sig)
        }
        Some(Expr::FunctionExpr(function)) => {
            let mut sig = Signature::from_params(&function.params);
            sig.return_ty = function.return_ty.clone();
            Some(sig)
        }
        _ => None,
    }
}

fn member_in_members(
    members: &[InterfaceMember],
    prop: &str,
) -> (Vec<Signature>, Option<TypeAnnotation>) {
    let mut shape = TypeShape::default();
    shape.add_members(members);
    if let Some(sigs) = shape.methods.get(prop) {
        return (sigs.clone(), None);
    }
    if let Some(ty) = shape.props.get(prop) {
        let sigs = match ty {
            TypeAnnotation::Function { params, return_ty } => vec![Signature {
                params: params.iter().cloned().map(Some).collect(),
                required: params.len(),
                variadic: false,
                return_ty: Some((**return_ty).clone()),
            }],
            _ => Vec::new(),
        };
        return (sigs, Some(ty.clone()));
    }
    (Vec::new(), None)
}

fn substitute_signature(
    sig: &Signature,
    subst: &HashMap<String, TypeAnnotation>,
) -> Signature {
    Signature {
        params: sig
            .params
            .iter()
            .map(|p| p.as_ref().map(|t| substitute_type(t, subst)))
            .collect(),
        required: sig.required,
        variadic: sig.variadic,
        return_ty: sig.return_ty.as_ref().map(|t| substitute_type(t, subst)),
    }
}

/// Replace type parameters by their arguments. An unmapped parameter stays itself: the
/// declaration said nothing about `null`/`undefined` for it, so nothing is invented.
fn substitute_type(
    ty: &TypeAnnotation,
    subst: &HashMap<String, TypeAnnotation>,
) -> TypeAnnotation {
    match ty {
        TypeAnnotation::Basic(name) => match subst.get(name) {
            Some(replacement) => replacement.clone(),
            None => ty.clone(),
        },
        TypeAnnotation::Generic(name, args) => TypeAnnotation::Generic(
            name.clone(),
            args.iter().map(|arg| substitute_type(arg, subst)).collect(),
        ),
        TypeAnnotation::Union(parts) => {
            TypeAnnotation::Union(parts.iter().map(|p| substitute_type(p, subst)).collect())
        }
        TypeAnnotation::Intersection(parts) => TypeAnnotation::Intersection(
            parts.iter().map(|p| substitute_type(p, subst)).collect(),
        ),
        TypeAnnotation::Array(inner) => TypeAnnotation::Array(Box::new(substitute_type(inner, subst))),
        TypeAnnotation::Tuple(items) => {
            TypeAnnotation::Tuple(items.iter().map(|p| substitute_type(p, subst)).collect())
        }
        TypeAnnotation::Function { params, return_ty } => TypeAnnotation::Function {
            params: params.iter().map(|p| substitute_type(p, subst)).collect(),
            return_ty: Box::new(substitute_type(return_ty, subst)),
        },
        TypeAnnotation::TypeLiteral(members) => {
            let mut shape = TypeShape::default();
            shape.add_members(members);
            let substituted = TypeShape {
                calls: shape
                    .calls
                    .iter()
                    .map(|s| substitute_signature(s, subst))
                    .collect(),
                methods: shape
                    .methods
                    .iter()
                    .map(|(name, sigs)| {
                        (
                            name.clone(),
                            sigs.iter().map(|s| substitute_signature(s, subst)).collect(),
                        )
                    })
                    .collect(),
                props: shape
                    .props
                    .iter()
                    .map(|(name, ty)| (name.clone(), substitute_type(ty, subst)))
                    .collect(),
                ..Default::default()
            };
            let mut members = Vec::new();
            for call in &substituted.calls {
                members.push(InterfaceMember::Call {
                    params: call.params.clone(),
                    required: call.required,
                    variadic: call.variadic,
                    return_ty: call.return_ty.clone(),
                });
            }
            for (name, sigs) in &substituted.methods {
                for sig in sigs {
                    members.push(InterfaceMember::Method {
                        name: name.clone(),
                        params: sig.params.clone(),
                        required: sig.required,
                        variadic: sig.variadic,
                        return_ty: sig.return_ty.clone(),
                        is_static: false,
                    });
                }
            }
            for (name, ty) in &substituted.props {
                members.push(InterfaceMember::Property {
                    name: name.clone(),
                    ty: Some(ty.clone()),
                    is_static: false,
                });
            }
            TypeAnnotation::TypeLiteral(members)
        }
        _ => ty.clone(),
    }
}

// ─── tsconfig.json ───────────────────────────────────────────────────────────

#[derive(Debug, Clone, Default)]
struct TsConfigInfo {
    dir: String,
    base_url: Option<String>,
    paths: Vec<(String, Vec<String>)>,
    type_roots: Vec<String>,
    types: Vec<String>,
}

fn nearest_tsconfig(from: &str) -> Option<TsConfigInfo> {
    let mut dir = if std::path::Path::new(from).is_dir() {
        std::path::PathBuf::from(from)
    } else {
        std::path::Path::new(from).parent()?.to_path_buf()
    };
    for _ in 0..12 {
        let candidate = dir.join("tsconfig.json");
        if candidate.is_file() {
            if let Ok(text) = std::fs::read_to_string(&candidate) {
                if let Some(mut info) = parse_tsconfig(&text) {
                    info.dir = dir.display().to_string();
                    return Some(info);
                }
            }
        }
        if !dir.pop() {
            break;
        }
    }
    None
}

fn parse_tsconfig(text: &str) -> Option<TsConfigInfo> {
    // `tsconfig.json` is JSON with comments and trailing commas in practice.
    let cleaned = strip_json_comments(text);
    let value: serde_json::Value = serde_json::from_str(&cleaned).ok()?;
    let options = value.get("compilerOptions")?;
    let mut info = TsConfigInfo::default();
    if let Some(base) = options.get("baseUrl").and_then(|v| v.as_str()) {
        info.base_url = Some(base.to_string());
    }
    if let Some(paths) = options.get("paths").and_then(|v| v.as_object()) {
        for (key, targets) in paths {
            let list: Vec<String> = targets
                .as_array()
                .map(|a| {
                    a.iter()
                        .filter_map(|t| t.as_str().map(|s| s.to_string()))
                        .collect()
                })
                .unwrap_or_default();
            info.paths.push((key.clone(), list));
        }
    }
    if let Some(roots) = options.get("typeRoots").and_then(|v| v.as_array()) {
        info.type_roots = roots
            .iter()
            .filter_map(|r| r.as_str().map(|s| s.to_string()))
            .collect();
    }
    if let Some(types) = options.get("types").and_then(|v| v.as_array()) {
        info.types = types
            .iter()
            .filter_map(|t| t.as_str().map(|s| s.to_string()))
            .collect();
    }
    Some(info)
}

fn strip_json_comments(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut chars = text.chars().peekable();
    let mut in_string = false;
    let mut escaped = false;
    while let Some(c) = chars.next() {
        if in_string {
            out.push(c);
            if escaped {
                escaped = false;
            } else if c == '\\' {
                escaped = true;
            } else if c == '"' {
                in_string = false;
            }
            continue;
        }
        match c {
            '"' => {
                in_string = true;
                out.push(c);
            }
            '/' if chars.peek() == Some(&'/') => {
                while let Some(&next) = chars.peek() {
                    if next == '\n' {
                        break;
                    }
                    chars.next();
                }
            }
            '/' if chars.peek() == Some(&'*') => {
                chars.next();
                let mut prev = '\0';
                for next in chars.by_ref() {
                    if prev == '*' && next == '/' {
                        break;
                    }
                    prev = next;
                }
            }
            _ => out.push(c),
        }
    }
    // Trailing commas before `}` or `]`.
    let mut result = String::with_capacity(out.len());
    let bytes: Vec<char> = out.chars().collect();
    let mut index = 0usize;
    while index < bytes.len() {
        let c = bytes[index];
        if c == ',' {
            let mut look = index + 1;
            while look < bytes.len() && bytes[look].is_whitespace() {
                look += 1;
            }
            if look < bytes.len() && (bytes[look] == '}' || bytes[look] == ']') {
                index += 1;
                continue;
            }
        }
        result.push(c);
        index += 1;
    }
    result
}

fn resolve_through_tsconfig(from: &str, spec: &str) -> Option<String> {
    let config = nearest_tsconfig(from)?;
    let base_dir = match &config.base_url {
        Some(base) => std::path::Path::new(&config.dir).join(base).display().to_string(),
        None => config.dir.clone(),
    };
    let mut best: Option<(usize, String)> = None;
    for (pattern, targets) in &config.paths {
        if let Some(star) = pattern.find('*') {
            let (prefix, suffix) = (&pattern[..star], &pattern[star + 1..]);
            if spec.len() >= prefix.len() + suffix.len()
                && spec.starts_with(prefix)
                && spec.ends_with(suffix)
            {
                let middle = &spec[prefix.len()..spec.len() - suffix.len()];
                for target in targets {
                    let candidate = target.replace('*', middle);
                    if let Some(found) = resolve_relative_to(&base_dir, &candidate) {
                        if best
                            .as_ref()
                            .map(|(len, _)| prefix.len() > *len)
                            .unwrap_or(true)
                        {
                            best = Some((prefix.len(), found));
                        }
                    }
                }
            }
        } else if pattern == spec {
            for target in targets {
                if let Some(found) = resolve_relative_to(&base_dir, target) {
                    return Some(found);
                }
            }
        }
    }
    if best.is_none() {
        // `baseUrl` makes a bare specifier a path below the configured base directory.
        if config.base_url.is_some() {
            if let Some(found) = resolve_relative_to(&base_dir, spec) {
                return Some(found);
            }
        }
    }
    best.map(|(_, found)| found)
}

fn resolve_relative_to(base_dir: &str, target: &str) -> Option<String> {
    resolve_variants(&std::path::Path::new(base_dir).join(target))
}

// ─── node_modules resolution ─────────────────────────────────────────────────

/// Split `@scope/pkg/sub/path` into its package name and subpath.
fn split_package(spec: &str) -> (String, String) {
    let parts: Vec<&str> = spec.split('/').collect();
    if spec.starts_with('@') && parts.len() >= 2 {
        (
            format!("{}/{}", parts[0], parts[1]),
            parts[2..].join("/"),
        )
    } else {
        (parts[0].to_string(), parts[1..].join("/"))
    }
}

/// The `@types` package that declares `pkg` (`@scope/pkg` -> `@types/scope__pkg`).
fn types_package_name(pkg: &str) -> String {
    format!("@types/{}", types_dir_name(pkg))
}

/// The directory name an `@types` package uses for `pkg`: a scoped package is flattened
/// (`@scope/pkg` -> `scope__pkg`), everything else keeps its name.
fn types_dir_name(pkg: &str) -> String {
    match pkg.strip_prefix('@') {
        Some(rest) => match rest.split_once('/') {
            Some((scope, name)) => format!("{scope}__{name}"),
            None => rest.to_string(),
        },
        None => pkg.to_string(),
    }
}

fn resolve_node_module(from: &str, spec: &str) -> Option<String> {
    let (pkg, sub) = match spec.strip_prefix("node:") {
        Some(rest) => ("@types/node".to_string(), rest.to_string()),
        None => split_package(spec),
    };
    let mut dir = std::path::Path::new(from).parent()?.to_path_buf();
    for _ in 0..24 {
        let modules = dir.join("node_modules");
        if modules.is_dir() {
            if let Some(found) = resolve_package_dir(&modules.join(&pkg), &sub) {
                return Some(found);
            }
            if let Some(found) = resolve_pnpm_store(&modules, &pkg, &sub) {
                return Some(found);
            }
            if !pkg.starts_with("@types/") {
                let types_pkg = types_package_name(&pkg);
                if let Some(found) = resolve_package_dir(&modules.join(&types_pkg), &sub) {
                    return Some(found);
                }
            }
        }
        if !dir.pop() {
            break;
        }
    }
    None
}

/// `node_modules/.pnpm/<pkg>@<version>/node_modules/<pkg>`: pnpm keeps each package version in
/// its own directory instead of hoisting it into `node_modules`.
fn resolve_pnpm_store(modules: &std::path::Path, pkg: &str, sub: &str) -> Option<String> {
    let store = modules.join(".pnpm");
    let entries = std::fs::read_dir(&store).ok()?;
    let encoded = pkg.replace('/', "+");
    let mut best: Option<String> = None;
    for entry in entries.flatten() {
        let name = entry.file_name().to_string_lossy().to_string();
        if !name.starts_with(&format!("{encoded}@")) && !name.starts_with(&format!("{pkg}@")) {
            continue;
        }
        let package_dir = entry.path().join("node_modules").join(pkg);
        if let Some(found) = resolve_package_dir(&package_dir, sub) {
            // Prefer a shallow version label: several versions of one package can be present.
            if best.is_none() {
                best = Some(found);
            }
        }
    }
    best
}

fn resolve_package_dir(package_dir: &std::path::Path, sub: &str) -> Option<String> {
    let manifest = package_dir.join("package.json");
    if let Ok(text) = std::fs::read_to_string(&manifest) {
        if let Ok(value) = serde_json::from_str::<serde_json::Value>(&text) {
            if let Some(exports) = value.get("exports") {
                if let Some(found) = resolve_exports(exports, sub, package_dir) {
                    return Some(found);
                }
            }
            if sub.is_empty() {
                for key in ["types", "typings"] {
                    if let Some(target) = value.get(key).and_then(|v| v.as_str()) {
                        if let Some(found) = resolve_variants(&package_dir.join(target)) {
                            return Some(found);
                        }
                    }
                }
                if let Some(main) = value.get("main").and_then(|v| v.as_str()) {
                    if let Some(found) = resolve_variants(&package_dir.join(main)) {
                        return Some(found);
                    }
                }
            }
        }
    }
    if !sub.is_empty() {
        if let Some(found) = resolve_variants(&package_dir.join(sub)) {
            return Some(found);
        }
    }
    resolve_variants(&package_dir.join("index"))
}

/// Walk the `exports` map of a package manifest. `types` wins over runtime entries because the
/// index needs declarations, not the implementation.
fn resolve_exports(
    exports: &serde_json::Value,
    sub: &str,
    package_dir: &std::path::Path,
) -> Option<String> {
    let key = if sub.is_empty() {
        ".".to_string()
    } else {
        format!("./{sub}")
    };
    match exports {
        serde_json::Value::String(_) => {
            if sub.is_empty() {
                resolve_export_entry(exports, package_dir, None, 0)
            } else {
                None
            }
        }
        serde_json::Value::Object(map) => {
            if let Some(exact) = map.get(&key) {
                return resolve_export_entry(exact, package_dir, None, 0);
            }
            // Wildcard subpath exports: `"./*": { "types": "./dist/*.d.ts" }`.
            for (pattern, value) in map {
                let Some(star) = pattern.find('*') else {
                    continue;
                };
                let (prefix, suffix) = (&pattern[..star], &pattern[star + 1..]);
                if key.len() >= prefix.len() + suffix.len()
                    && key.starts_with(prefix)
                    && key.ends_with(suffix)
                {
                    let middle = &key[prefix.len()..key.len() - suffix.len()];
                    if let Some(found) = resolve_export_entry(value, package_dir, Some(middle), 0) {
                        return Some(found);
                    }
                }
            }
            None
        }
        _ => None,
    }
}

fn resolve_export_entry(
    entry: &serde_json::Value,
    package_dir: &std::path::Path,
    wildcard: Option<&str>,
    depth: usize,
) -> Option<String> {
    if depth > 6 {
        return None;
    }
    match entry {
        serde_json::Value::String(target) => {
            let target = match wildcard {
                Some(middle) => target.replace('*', middle),
                None => target.clone(),
            };
            resolve_variants(&package_dir.join(target))
        }
        serde_json::Value::Array(items) => {
            for item in items {
                if let Some(found) = resolve_export_entry(item, package_dir, wildcard, depth + 1) {
                    return Some(found);
                }
            }
            None
        }
        serde_json::Value::Object(map) => {
            for key in ["types", "typings", "import", "require", "node", "default", "browser"] {
                if let Some(value) = map.get(key) {
                    if let Some(found) =
                        resolve_export_entry(value, package_dir, wildcard, depth + 1)
                    {
                        return Some(found);
                    }
                }
            }
            None
        }
        _ => None,
    }
}

fn resolve_variants(path: &std::path::Path) -> Option<String> {
    let mut candidates: Vec<std::path::PathBuf> = Vec::new();
    if path.extension().is_some() {
        candidates.push(path.to_path_buf());
        if let Some(ext) = path.extension().and_then(|e| e.to_str()) {
            let decl = match ext {
                "js" => Some("d.ts"),
                "mjs" => Some("d.mts"),
                "cjs" => Some("d.cts"),
                _ => None,
            };
            if let Some(decl) = decl {
                let mut declaration = path.to_path_buf();
                declaration.set_extension(decl);
                candidates.push(declaration);
            }
        }
        candidates.push(std::path::PathBuf::from(format!("{}.d.ts", path.display())));
    } else {
        for ext in ["d.ts", "ts", "tsx", "mts", "cts", "js"] {
            let mut candidate = path.to_path_buf();
            candidate.set_extension(ext);
            candidates.push(candidate);
        }
    }
    for name in ["index.d.ts", "index.ts", "index.tsx", "index.js"] {
        candidates.push(path.join(name));
    }
    candidates
        .into_iter()
        .find(|candidate| candidate.is_file())
        .map(|candidate| normalize_path(&candidate.display().to_string()))
}

/// Resolve a relative import specifier (`./x.js`, `../x`) against the importing file.
fn resolve_module(from: &str, spec: &str) -> Option<String> {
    let base = std::path::Path::new(from).parent()?.join(spec);
    let mut stem = base.clone();
    if let Some(ext) = stem.extension().and_then(|e| e.to_str()) {
        if matches!(ext, "js" | "jsx" | "mjs" | "cjs") {
            stem.set_extension("");
        }
    }
    let mut candidates = Vec::new();
    for ext in ["ts", "tsx", "mts", "cts", "js", "jsx", "d.ts"] {
        let mut candidate = stem.clone();
        candidate.set_extension(ext);
        candidates.push(candidate);
    }
    candidates.push(stem.join("index.ts"));
    candidates.push(stem.join("index.tsx"));
    candidates
        .into_iter()
        .find(|candidate| candidate.is_file())
        .map(|candidate| normalize_path(&candidate.display().to_string()))
}

/// Compare paths by component: collapse `..`, unify separators, ignore case (Windows volumes).
pub(crate) fn normalize_path(p: &str) -> String {
    let mut out: Vec<String> = Vec::new();
    for comp in std::path::Path::new(p).components() {
        match comp {
            std::path::Component::ParentDir => {
                match out.last() {
                    // A `..` that cannot be resolved (a relative path that starts with one, or
                    // one that follows another `..`) has to stay: dropping it would turn
                    // `../corpus/file.ts` into `corpus/file.ts`, a path that does not exist.
                    Some(last) if last != ".." && !last.ends_with(':') && last != "\\" => {
                        out.pop();
                    }
                    _ => out.push("..".to_string()),
                }
            }
            std::path::Component::CurDir => {}
            other => out.push(other.as_os_str().to_string_lossy().to_string()),
        }
    }
    out.join("/").to_lowercase()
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
    /// Declared overload lists of function-like bindings in this source file, used for
    /// contextual typing.
    pub local_sigs: HashMap<String, Vec<Signature>>,
    /// Type aliases that resolve to callback signatures in this source file.
    pub type_aliases: HashMap<String, TypeAnnotation>,
    /// Parameter types supplied by a call/variable annotation to the next arrow expression.
    pub contextual_param_types: Option<Vec<TypeAnnotation>>,
    /// Return type supplied by a call/variable annotation to the next arrow expression.
    pub contextual_return_ty: Option<TypeAnnotation>,
    /// Declared return type of the function currently being verified, used to type a function
    /// it returns (`const error: () => errors.$ZodErrorMap = () => (issue) => …`).
    pub expected_return_ty: Option<TypeAnnotation>,
    /// Promise executor parameters are guaranteed callable by the Promise constructor contract.
    pub promise_executor_context: bool,
    /// Callable signatures of sibling files, used for callbacks typed by imported helpers.
    pub project: Option<std::sync::Arc<ProjectIndex>>,
    /// Intra-file call-site parameter facts for non-exported functions.
    pub call_param_facts: HashMap<String, CallParamSummary>,
    /// Parameter facts supplied by an IIFE call or VarDecl call summary to the next function/arrow.
    pub pending_param_facts: Option<Vec<CallParamFact>>,
    /// True while checking a styled-components tagged template (`styled.div`...``, `css`...``).
    pub styled_template_context: bool,
    /// True while checking a test-runner callback (`QUnit.test`, `test`, `it`, `describe`).
    pub test_runner_context: bool,
}

#[derive(Debug, Clone)]
pub struct CallParamFact {
    pub non_null: bool,
    pub callable: bool,
    pub numeric: bool,
}

#[derive(Debug, Clone, Default)]
pub struct CallParamSummary {
    pub call_count: usize,
    pub params: Vec<CallParamFact>,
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
            contextual_return_ty: None,
            expected_return_ty: None,
            promise_executor_context: false,
            project: None,
            call_param_facts: HashMap::new(),
            pending_param_facts: None,
            styled_template_context: false,
            test_runner_context: false,
        }
    }

    pub fn with_project(file_path: &str, project: std::sync::Arc<ProjectIndex>) -> Self {
        let mut verifier = Self::new(file_path);
        verifier.project = Some(project);
        verifier
    }

    pub fn verify_source_file(&mut self, file: &SourceFile) {
        let mut base_env = Env::new();

        // Pass 0: Compute interprocedural VIR summaries & TS guard predicates over all functions in the file
        let pre_vir_functions = lower_source_file_to_vir(file);
        self.summaries = ProgramSummaries::from_functions(&pre_vir_functions);
        base_env.summaries = Arc::new(self.summaries.clone());
        base_env.guard_predicates = Arc::new(collect_ts_guard_predicates(file));
        if let Some(ref proj) = self.project {
            let key = normalize_path(&self.file_path);
            if let Some(imp_map) = proj.imports.get(&key) {
                for spec in imp_map.keys() {
                    base_env
                        .null_states
                        .entry(spec.clone())
                        .or_insert(NullState::DefinitelyNonNull);
                    base_env.guarded_non_null.insert(spec.clone());
                }
            }
        }

        // Pass 1: Collect top-level functions, classes, and exported bindings
        for stmt in &file.statements {
            self.collect_declarations(stmt, &mut base_env);
        }

        // Pass 1b: collect local callable signatures so callback parameters can use
        // TypeScript's contextual typing when the signature is available in this file.
        self.local_sigs.clear();
        self.type_aliases.clear();
        for stmt in &file.statements {
            self.collect_signatures(stmt);
        }

        // Pass 1c: collect call-site parameter facts for non-exported functions in this file.
        self.call_param_facts = collect_file_call_facts(file, &base_env.known_functions);

        // Pass 2: Verify statements and functions
        for stmt in &file.statements {
            self.verify_stmt(stmt, &mut base_env);
        }
    }

    fn collect_signatures(&mut self, stmt: &Stmt) {
        match stmt {
            Stmt::TypeAliasDecl(alias) => {
                self.type_aliases.insert(alias.name.clone(), alias.ty.clone());
            }
            Stmt::FunctionDecl(function) => {
                if let Some(name) = &function.name {
                    let mut signature = Signature::from_params(&function.params);
                    signature.return_ty = function.return_ty.clone();
                    let entry = self.local_sigs.entry(name.clone()).or_default();
                    if function.body.is_none() {
                        // A body-less declaration is one overload of a set.
                        if !entry.contains(&signature) {
                            entry.push(signature);
                        }
                    } else if entry.is_empty() {
                        // The implementation signature is not consulted by overload resolution
                        // when declared overloads exist.
                        entry.push(signature);
                    }
                }
            }
            Stmt::VarDecl { decls, .. } => {
                for decl in decls {
                    let declared = decl.ty.as_ref().and_then(|ty| {
                        match self.resolve_alias(ty) {
                            TypeAnnotation::Function { params, return_ty } => {
                                let required = params.len();
                                Some(Signature {
                                    params: params.into_iter().map(Some).collect(),
                                    required,
                                    variadic: false,
                                    return_ty: Some(*return_ty),
                                })
                            }
                            _ => None,
                        }
                    });
                    let inferred = match &decl.init {
                        Some(Expr::ArrowFunction { params, return_ty, .. }) => {
                            let mut sig = Signature::from_params(params);
                            sig.return_ty = return_ty.clone();
                            Some(sig)
                        }
                        Some(Expr::FunctionExpr(function)) => {
                            let mut sig = Signature::from_params(&function.params);
                            sig.return_ty = function.return_ty.clone();
                            Some(sig)
                        }
                        _ => None,
                    };
                    if let Some(signature) = declared.or(inferred) {
                        let mut names = Vec::new();
                        decl.pattern.collect_idents(&mut names);
                        for name in names {
                            self.local_sigs.entry(name).or_default().push(signature.clone());
                        }
                    }
                }
            }
            Stmt::Declare { inner, .. } | Stmt::Export(ExportDecl { decl: Some(inner), .. }) => {
                self.collect_signatures(inner);
            }
            Stmt::Export(_) => {}
            Stmt::Block(block) => {
                for stmt in &block.stmts {
                    self.collect_signatures(stmt);
                }
            }
            Stmt::If { then_branch, else_branch, .. } => {
                self.collect_signatures(then_branch);
                if let Some(branch) = else_branch {
                    self.collect_signatures(branch);
                }
            }
            Stmt::While { body, .. }
            | Stmt::DoWhile { body, .. }
            | Stmt::For { body, .. }
            | Stmt::ForOf { body, .. }
            | Stmt::ForIn { body, .. } => self.collect_signatures(body),
            Stmt::Try { body, catch_clause, finally_block, .. } => {
                for stmt in &body.stmts {
                    self.collect_signatures(stmt);
                }
                if let Some(catch) = catch_clause {
                    for stmt in &catch.body.stmts {
                        self.collect_signatures(stmt);
                    }
                }
                if let Some(finally) = finally_block {
                    for stmt in &finally.stmts {
                        self.collect_signatures(stmt);
                    }
                }
            }
            _ => {}
        }
    }

    fn resolve_alias(&self, ty: &TypeAnnotation) -> TypeAnnotation {
        let mut current = ty.clone();
        let mut seen = HashSet::new();
        for _ in 0..8 {
            let TypeAnnotation::Basic(name) = &current else {
                return current;
            };
            if !seen.insert(name.clone()) {
                return current;
            }
            match self.type_aliases.get(name) {
                Some(alias) => current = alias.clone(),
                None => return current,
            }
        }
        current
    }

    fn returned_callable_params(&self, returned: &Expr) -> Option<Vec<TypeAnnotation>> {
        if !matches!(returned, Expr::ArrowFunction { .. } | Expr::FunctionExpr(_)) {
            return None;
        }
        let declared = self.expected_return_ty.as_ref()?;
        let local = self.resolve_alias(declared);
        let resolved = self
            .project
            .as_ref()
            .and_then(|p| p.resolve_type(&self.file_path, &local))
            .unwrap_or(local);
        match self.resolve_alias(&resolved) {
            TypeAnnotation::Function { params, .. } => Some(params),
            _ => None,
        }
    }

    /// Overload lists of the function a call targets, from this file or from the declarations
    /// recorded in the project index.
    fn callee_signatures(&self, callee: &Expr, env: &Env) -> Vec<Signature> {
        match callee {
            Expr::Ident(name, _) => {
                if let Some(signatures) = self.local_sigs.get(name) {
                    if !signatures.is_empty() {
                        return signatures.clone();
                    }
                }
                let Some(project) = self.project.as_ref() else {
                    return Vec::new();
                };
                project
                    .imported_sigs(&self.file_path, name)
                    .or_else(|| project.global_value_sigs(name))
                    .unwrap_or_default()
            }
            Expr::Member {
                object, property, ..
            } => {
                let Some(project) = self.project.as_ref() else {
                    return Vec::new();
                };
                if let Expr::Ident(namespace, _) = &**object {
                    if let Some(signatures) =
                        project.namespace_member_sigs(&self.file_path, namespace, property)
                    {
                        return signatures;
                    }
                }
                match self.expr_static_type(object, env) {
                    Some(receiver) => project.member_sigs(&self.file_path, &receiver, property),
                    None => Vec::new(),
                }
            }
            _ => Vec::new(),
        }
    }

    /// The declared type of an expression, when the declarations in this file and the project
    /// index determine it. `None` means "not known", never "no type".
    fn expr_static_type(&self, expr: &Expr, env: &Env) -> Option<TypeAnnotation> {
        match expr {
            Expr::Ident(name, _) => env.decl_types.get(name).cloned().or_else(|| {
                self.project
                    .as_ref()
                    .and_then(|p| p.value_type(&self.file_path, name))
            }),
            Expr::Member {
                object, property, ..
            } => {
                let receiver = self.expr_static_type(object, env)?;
                self.project
                    .as_ref()?
                    .member_type(&self.file_path, &receiver, property)
            }
            Expr::Call { callee, .. } => self.call_return_type(callee, env),
            Expr::New {
                callee, type_args, ..
            } => match &**callee {
                Expr::Ident(name, _) => Some(if type_args.is_empty() {
                    TypeAnnotation::Basic(name.clone())
                } else {
                    TypeAnnotation::Generic(name.clone(), type_args.clone())
                }),
                Expr::Member { property, .. } => Some(TypeAnnotation::Basic(property.clone())),
                _ => None,
            },
            Expr::TypeAssertion {
                ty: Some(ty), ..
            } => Some(ty.clone()),
            _ => None,
        }
    }

    /// The return type of a call when every overload of the callee agrees on it.
    fn call_return_type(&self, callee: &Expr, env: &Env) -> Option<TypeAnnotation> {
        let signatures = self.callee_signatures(callee, env);
        common_return_type(&signatures)
    }

    fn apply_contextual_param_types(
        &self,
        params: &[Param],
        types: &[TypeAnnotation],
        env: &mut Env,
    ) {
        for (index, param) in params.iter().enumerate() {
            if param.ty.is_some() || param.is_optional || param.default_value.is_some() {
                continue;
            }
            let Some(raw_ty) = types.get(index) else { continue };
            let ty = self.resolve_alias(raw_ty);
            if ty.is_nullable_or_optional() {
                continue;
            }
            let mut names = Vec::new();
            param.pattern.collect_idents(&mut names);
            for name in names {
                if ty.is_function_type() {
                    env.types.insert(name.clone(), InferredType::Function);
                    env.guarded_callable.insert(name.clone());
                } else if matches!(&ty, TypeAnnotation::Basic(t) if t == "number") {
                    env.types.insert(name.clone(), InferredType::Number);
                    env.guarded_non_nan.insert(name.clone());
                } else if matches!(&ty, TypeAnnotation::Basic(t) if t == "string") {
                    env.types.insert(name.clone(), InferredType::String);
                    env.guarded_safe_keys.insert(name.clone());
                } else if matches!(&ty, TypeAnnotation::Basic(t) if t == "boolean") {
                    env.types.insert(name.clone(), InferredType::Boolean);
                } else if matches!(&ty, TypeAnnotation::Array(_))
                    || matches!(&ty, TypeAnnotation::Generic(t, _) if t == "Array")
                {
                    env.types.insert(name.clone(), InferredType::Array);
                }
                // The callback parameter is typed by the declaration that accepts it, exactly like
                // an explicitly annotated parameter: member accesses on it resolve through the
                // structural index.
                env.decl_types.insert(name.clone(), ty.clone());
                env.null_states.insert(name.clone(), NullState::DefinitelyNonNull);
                env.guarded_non_null.insert(name);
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
                        if let Some(ref ty) = d.ty {
                            env.decl_types.insert(id.clone(), ty.clone());
                        }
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
            Stmt::Declare { inner, .. } => self.collect_declarations(inner, env),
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
                    // A function returned from a function whose declared return type is a
                    // callable signature is typed by that signature, even when the signature is
                    // declared in another file (`errors.$ZodErrorMap`).
                    let contextual = self.returned_callable_params(e);
                    let previous = std::mem::replace(&mut self.contextual_param_types, contextual);
                    self.check_expr(e, env);
                    self.contextual_param_types = previous;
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

            // `if (!x) continue;` / `if (!x) break;` leave the rest of this block only through
            // the negated guard, so — like `return` — the branch terminates the statements that
            // follow it in the block. The enclosing loop discards the body environment, so
            // nothing leaks past the loop.
            Stmt::Break(_, _) | Stmt::Continue(_, _) => true,

            Stmt::Empty(_) => false,

            Stmt::Import(_) => false,

            // Ambient declarations describe types; there is no body to verify.
            Stmt::Declare { .. } => false,
            Stmt::ImportEquals { .. } => false,
            Stmt::TsModule { stmts, .. } => {
                for inner in stmts {
                    self.verify_stmt(inner, env);
                }
                false
            }
            Stmt::ExportAssign { expr, .. } => {
                self.check_expr(expr, env);
                false
            }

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
        // Callable signatures declared in this block are visible to the block's own statements.
        // Without this a helper declared inside a function body or a `describe(...)` block is
        // missing from `local_sigs`, so a callback passed to it loses the contextual type of the
        // helper's parameter and its own parameters look untyped. Scoped like a lexical binding:
        // the enclosing index is restored when the block ends.
        let saved_sigs = self.local_sigs.clone();
        for s in &block.stmts {
            self.collect_signatures(s);
        }
        let terminates = self.verify_block_body(block, env);
        self.local_sigs = saved_sigs;
        terminates
    }

    fn verify_block_body(&mut self, block: &Block, env: &mut Env) -> bool {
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
            let (contextual, contextual_ret) = match d.ty.as_ref().map(|ty| self.resolve_alias(ty)) {
                Some(TypeAnnotation::Function { params, return_ty }) => (Some(params), Some(*return_ty)),
                _ => (None, None),
            };
            let previous = std::mem::replace(&mut self.contextual_param_types, contextual);
            let previous_ret = std::mem::replace(&mut self.contextual_return_ty, contextual_ret);
            let mut pnames = Vec::new();
            d.pattern.collect_idents(&mut pnames);
            let var_facts = if pnames.len() == 1 {
                self.call_param_facts
                    .get(&pnames[0])
                    .filter(|s| s.call_count > 0)
                    .map(|s| s.params.clone())
            } else {
                None
            };
            let previous_facts = std::mem::replace(&mut self.pending_param_facts, var_facts);
            self.check_expr(init, env);
            self.pending_param_facts = previous_facts;
            self.contextual_param_types = previous;
            self.contextual_return_ty = previous_ret;

            let mut idents = Vec::new();
            d.pattern.collect_idents(&mut idents);

            for id in idents {
                env.invalidate_var(&id);
                env.invalidate_subprops(&id);
                apply_value_facts(env, &id, init);
                if d.ty.is_none() {
                    if let Some(raw_ty) = self.expr_static_type(init, env) {
                        if self.resolve_alias(&raw_ty).is_nullable_or_optional() {
                            env.null_states.insert(id.clone(), NullState::Unknown);
                            env.guarded_non_null.remove(&id);
                            env.guarded_callable.remove(&id);
                        }
                    }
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
        let inline_facts = self.pending_param_facts.take();
        let file_facts = f
            .name
            .as_ref()
            .and_then(|n| self.call_param_facts.get(n))
            .filter(|s| s.call_count > 0)
            .map(|s| s.params.clone());
        if let Some(facts) = inline_facts.or(file_facts) {
            apply_call_param_facts(&f.params, &facts, &mut env);
        }
        if self.styled_template_context {
            apply_styled_template_params(&f.params, &mut env);
        }
        if self.test_runner_context {
            apply_test_runner_params(&f.params, &mut env);
        }
        if let Some(types) = self.contextual_param_types.take() {
            self.apply_contextual_param_types(&f.params, &types, &mut env);
        }
        let declared_ret = self
            .contextual_return_ty
            .take()
            .or_else(|| f.return_ty.as_ref().map(|t| self.resolve_alias(t)));
        let previous_ret = std::mem::replace(&mut self.expected_return_ty, declared_ret);
        self.verify_block(body, &mut env);
        self.expected_return_ty = previous_ret;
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
                    if let Some(ref default_expr) = p.default_value {
                        env.null_states.insert(id.clone(), NullState::DefinitelyNonNull);
                        env.guarded_non_null.insert(id.clone());
                        apply_value_facts(env, &id, default_expr);
                    } else {
                        env.null_states.insert(id.clone(), NullState::Unknown);
                    }
                } else if let Some(ref ty) = p.ty {
                    // Remember the declared type: a member access on this parameter is typed by
                    // its declaration (`(ctx: TestContext) => ctx.assert.strictEqual(…)`).
                    env.decl_types.insert(id.clone(), ty.clone());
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
                if let Some(facts) = self.pending_param_facts.take() {
                    apply_call_param_facts(params, &facts, &mut arrow_env);
                }
                if self.styled_template_context {
                    apply_styled_template_params(params, &mut arrow_env);
                }
                if self.test_runner_context {
                    apply_test_runner_params(params, &mut arrow_env);
                }
                if let Some(types) = self.contextual_param_types.take() {
                    self.apply_contextual_param_types(params, &types, &mut arrow_env);
                }
                let declared_ret = self
                    .contextual_return_ty
                    .take()
                    .or_else(|| return_ty.as_ref().map(|t| self.resolve_alias(t)));
                let previous_ret = std::mem::replace(&mut self.expected_return_ty, declared_ret);
                if self.promise_executor_context {
                    self.promise_executor_context = false;
                    for param in params {
                        let mut names = Vec::new();
                        param.pattern.collect_idents(&mut names);
                        for name in names {
                            arrow_env.known_functions.insert(name.clone());
                            arrow_env.types.insert(name.clone(), InferredType::Function);
                            arrow_env.null_states.insert(name.clone(), NullState::DefinitelyNonNull);
                            arrow_env.guarded_non_null.insert(name);
                        }
                    }
                }
                match body {
                    ArrowBody::Expr(e) => self.check_expr(e, &mut arrow_env),
                    ArrowBody::Block(b) => {
                        self.verify_block(b, &mut arrow_env);
                    }
                }
                self.expected_return_ty = previous_ret;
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

                let iife_facts = if matches!(
                    &**callee,
                    Expr::FunctionExpr(_) | Expr::ArrowFunction { .. }
                ) {
                    Some(
                        args.iter()
                            .map(|a| arg_call_fact_with_env(a, env))
                            .collect::<Vec<_>>(),
                    )
                } else {
                    None
                };
                let prev_iife = std::mem::replace(&mut self.pending_param_facts, iife_facts);
                self.check_expr(callee, env);
                self.pending_param_facts = prev_iife;

                let is_styled = is_styled_callee(callee);
                let is_test_runner = is_test_runner_callee(callee);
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
                                | "findLast"
                                | "findLastIndex"
                                | "some"
                                | "every"
                                | "flatMap"
                                | "toSorted"
                        )
                );
                let callee_sigs = self.callee_signatures(callee, env);
                let matching = pick_overloads(&callee_sigs, args.len());
                for (arg_index, arg) in args.iter().enumerate() {
                    let previous_callback = self.callback_param_context;
                    self.callback_param_context = previous_callback
                        || (array_callback
                            && matches!(
                                arg,
                                Expr::ArrowFunction { .. } | Expr::FunctionExpr(_)
                            ));
                    let contextual = contextual_argument(&matching, arg_index)
                        .map(|ty| self.resolve_alias(&ty))
                        .and_then(|ty| match ty {
                            TypeAnnotation::Function { params, .. } => Some(params),
                            _ => None,
                        });
                    let previous_types = std::mem::replace(&mut self.contextual_param_types, contextual);
                    let previous_styled = self.styled_template_context;
                    let previous_test = self.test_runner_context;
                    self.styled_template_context =
                        previous_styled || (is_styled && matches!(arg, Expr::TemplateLit { .. }));
                    self.test_runner_context = previous_test
                        || (is_test_runner
                            && matches!(
                                arg,
                                Expr::ArrowFunction { .. } | Expr::FunctionExpr(_)
                            ));
                    self.check_expr(arg, env);
                    self.styled_template_context = previous_styled;
                    self.test_runner_context = previous_test;
                    self.contextual_param_types = previous_types;
                    self.callback_param_context = previous_callback;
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

            Expr::New {
                callee,
                type_args,
                args,
                loc,
            } => {
                self.check_null_deref_obligation(callee, false, *loc, env);
                self.check_expr(callee, env);
                let is_promise = matches!(&**callee, Expr::Ident(name, _) if name == "Promise");
                // `new Observable<number>(…)`: the constructed type carries the type arguments,
                // so the constructor's callback parameter is `Subscriber<number>`.
                let constructed = match &**callee {
                    Expr::Ident(name, _) => Some(if type_args.is_empty() {
                        TypeAnnotation::Basic(name.clone())
                    } else {
                        TypeAnnotation::Generic(name.clone(), type_args.clone())
                    }),
                    _ => None,
                };
                let ctor_sigs = match (&constructed, self.project.as_ref()) {
                    (Some(ty), Some(project)) => project.constructor_sigs(&self.file_path, ty),
                    _ => Vec::new(),
                };
                let matching = pick_overloads(&ctor_sigs, args.len());
                for (index, arg) in args.iter().enumerate() {
                    let previous = self.promise_executor_context;
                    self.promise_executor_context = is_promise
                        && index == 0
                        && matches!(arg, Expr::ArrowFunction { .. } | Expr::FunctionExpr(_));
                    let contextual = contextual_argument(&matching, index)
                        .map(|ty| self.resolve_alias(&ty))
                        .and_then(|ty| match ty {
                            TypeAnnotation::Function { params, .. } => Some(params),
                            _ => None,
                        });
                    let previous_types = std::mem::replace(&mut self.contextual_param_types, contextual);
                    self.check_expr(arg, env);
                    self.contextual_param_types = previous_types;
                    self.promise_executor_context = previous;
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
                    if *op != AssignOp::AddAssign
                        || (!is_definitely_string(left, env) && !is_definitely_string(right, env))
                    {
                        self.check_nan_propagation_obligation(left, right, *loc, env);
                    }
                }

                // `a[5] = x` on an array of length 3 is legal JavaScript: the write extends the
                // array (or defines a property) and reads nothing, so a plain assignment target
                // is no out-of-bounds *read*. A compound assignment (`a[5] += x`) reads the
                // element first and keeps the check.
                if *op == AssignOp::Assign {
                    if let Expr::Index {
                        object,
                        index,
                        optional,
                        loc,
                    } = &**left
                    {
                        self.check_null_deref_obligation(object, *optional, *loc, env);
                        self.check_expr(object, env);
                        self.check_expr(index, env);
                    } else {
                        self.check_expr(left, env);
                    }
                } else {
                    self.check_expr(left, env);
                }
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
                            env.invalidate_var(&target_path);
                            env.invalidate_subprops(&target_path);
                            env.guarded_callable.remove(&target_path);
                            apply_value_facts(env, &target_path, right);
                            if let Some(raw_ty) = self.expr_static_type(right, env) {
                                if self.resolve_alias(&raw_ty).is_nullable_or_optional() {
                                    env.null_states.insert(target_path.clone(), NullState::Unknown);
                                    env.guarded_non_null.remove(&target_path);
                                    env.guarded_callable.remove(&target_path);
                                }
                            }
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
        env: &mut Env,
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
                        // Post-deref dominance: surviving this property access means
                        // `name` was neither null nor undefined on this path.
                        env.guarded_non_null.insert(name.clone());
                        env.null_states.insert(name.clone(), NullState::DefinitelyNonNull);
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

                    // A member declared on the base's type exists on every value of that type;
                    // `ctx.assert.strictEqual` is not an unverified dereference when the
                    // declaration of `ctx`'s type declares `assert`. A union arm that lacks the
                    // member (or is `null`) makes the lookup fail, so nothing is proved there.
                    if let Some(receiver) = self.expr_static_type(object, env) {
                        let declared = self
                            .project
                            .as_ref()
                            .and_then(|p| p.member_type(&self.file_path, &receiver, property));
                        // Only a required member whose declared type excludes `null`/`undefined`
                        // proves the read. An optional member (`prop?: T`) may be absent, and an
                        // `any`/`unknown` member says nothing at all.
                        if let Some(ty) = declared {
                            if ty.is_nullable_or_optional() {
                                self.findings.push(Finding {
                                    file: self.file_path.clone(),
                                    line: loc.line,
                                    class: "ts-null-undefined-deref".to_string(),
                                    verdict: "possible-defect".to_string(),
                                    message: format!(
                                        "Dereference on '{path}' whose declared type includes null or undefined"
                                    ),
                                });
                                return;
                            }
                            self.obligations_proved_safe += 1;
                            return;
                        }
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
                            env.guarded_non_null.insert(path.clone());
                            env.null_states.insert(path, NullState::DefinitelyNonNull);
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
        env: &mut Env,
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
                    Some(NullState::Unknown) => {
                        self.findings.push(Finding {
                            file: self.file_path.clone(),
                            line: loc.line,
                            class: "ts-type-error-call".to_string(),
                            verdict: "possible-defect".to_string(),
                            message: format!(
                                "Calling unverified property or function '{name}' without typeof === 'function' check"
                            ),
                        });
                        env.guarded_callable.insert(name.clone());
                        env.guarded_non_null.insert(name.clone());
                    }
                    Some(NullState::DefinitelyUndefined) => {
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
                // Guarded length checks (`arr.length === 1`, `arr.length > 0`, `idx < arr.length`)
                // win over a stale initial `array_sizes` (e.g. `const buf = []` pushed in a callback).
                let len_iv = env.get_interval(&format!("{arr_name}.length"));
                if len_iv.has_lower_bound() && len_iv.min > idx_val as i64 {
                    self.obligations_proved_safe += 1;
                    return;
                }
                if idx_val == 0
                    && (env
                        .guarded_bounds
                        .contains(&("0".to_string(), arr_name.clone()))
                        || env.guarded_non_zero.contains(&format!("{arr_name}.length")))
                {
                    self.obligations_proved_safe += 1;
                    return;
                }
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

/// `Array.isArray(x)` spells the standard array test. A different receiver spelled
/// `Array` would be a local rebinding, so the receiver must be exactly the identifier.
fn is_array_is_array_callee(callee: &Expr) -> bool {
    matches!(
        callee,
        Expr::Member {
            object,
            property,
            optional: false,
            ..
        } if property == "isArray"
            && matches!(&**object, Expr::Ident(name, _) if name == "Array")
    )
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
        // `Array.isArray(x)` is the standard array test: it returns false for `null`,
        // `undefined` and non-arrays, so on the true side `x` is a real array — neither null
        // nor undefined. General language semantics, not a property of the surrounding code.
        Expr::Call { callee, args, .. } if is_true && is_array_is_array_callee(callee) => {
            if let Some(arg) = args.first() {
                mark_expr_non_null(arg, env);
                if let Some(path) = extract_expr_path(arg) {
                    env.types.insert(path.clone(), InferredType::Array);
                    env.guarded_non_null.insert(path);
                }
            }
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
                            // No value whose `typeof` is anything but "object" (which `null`
                            // reports) or "undefined" can be null or undefined, so this branch —
                            // whichever side of the comparison it is — cannot dereference one.
                            if !matches!(s, "object" | "undefined") {
                                env.null_states
                                    .insert(name.clone(), NullState::DefinitelyNonNull);
                                env.guarded_non_null.insert(name.clone());
                            }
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
                            if !matches!(s, "object" | "undefined") {
                                env.null_states
                                    .insert(name.clone(), NullState::DefinitelyNonNull);
                                env.guarded_non_null.insert(name.clone());
                            }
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

            // Number.isFinite(x) or isFinite(x)
            let is_finite_check = match &**callee {
                Expr::Ident(name, _) if name == "isFinite" => true,
                Expr::Member { object, property, .. }
                    if property == "isFinite"
                        && matches!(&**object, Expr::Ident(o, _) if o == "Number") =>
                {
                    true
                }
                _ => false,
            };

            if is_finite_check && is_true {
                if let Some(arg) = args.first() {
                    if let Some(arg_name) = extract_expr_path(arg) {
                        env.types.insert(arg_name.clone(), InferredType::Number);
                        env.guarded_non_nan.insert(arg_name.clone());
                        env.null_states
                            .insert(arg_name.clone(), NullState::DefinitelyNonNull);
                        env.guarded_non_null.insert(arg_name);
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
        // `a + b` with a definitely-string operand is itself a string, so a chain such as
        // `"prefix:" + a + b` stays concatenation and never carries NaN.
        Expr::Binary {
            op: BinaryOp::Add,
            left,
            right,
            ..
        } => is_definitely_string(left, env) || is_definitely_string(right, env),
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
        Expr::Call { callee, .. } => {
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
            // Only explicit numeric conversion calls turn arbitrary/string arguments into NaN;
            // ordinary calls like `this.getText(flag, 'default')` must not inherit NaN from a string arg.
            conversion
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
        | Expr::TemplateLit { .. }
        | Expr::Number(_, _, _)
        | Expr::Bool(_, _)
        | Expr::RegexLit(_, _, _)
        | Expr::ArrayLit(_, _)
        | Expr::ObjectLit(_, _)
        | Expr::New { .. }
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

/// The overloads a call with `argc` arguments can select. When none accepts the argument count
/// (a call the frontend cannot see the full signature of), every overload is considered and the
/// contextual type is only used when all of them agree.
fn pick_overloads(signatures: &[Signature], argc: usize) -> Vec<&Signature> {
    let matching: Vec<&Signature> = signatures
        .iter()
        .filter(|signature| signature.accepts(argc))
        .collect();
    if matching.is_empty() {
        signatures.iter().collect()
    } else {
        matching
    }
}

/// The declared type of argument `index` when every candidate overload agrees on it. A single
/// agreeable overload is enough; a disagreement yields `None` rather than a guessed type.
fn contextual_argument(signatures: &[&Signature], index: usize) -> Option<TypeAnnotation> {
    let mut found: Option<TypeAnnotation> = None;
    for signature in signatures {
        let ty = signature.params.get(index)?.as_ref()?.clone();
        match &found {
            None => found = Some(ty),
            Some(previous) if *previous == ty => {}
            Some(_) => return None,
        }
    }
    found
}

fn common_return_type(signatures: &[Signature]) -> Option<TypeAnnotation> {
    let mut iter = signatures.iter();
    let first = iter.next()?.return_ty.clone()?;
    if iter.all(|signature| signature.return_ty.as_ref() == Some(&first)) {
        Some(first)
    } else {
        None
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


fn collect_file_call_facts(
    file: &SourceFile,
    known_functions: &HashSet<String>,
) -> HashMap<String, CallParamSummary> {
    let mut exported = HashSet::new();
    let mut local_fns = HashSet::new();
    for stmt in &file.statements {
        match stmt {
            Stmt::FunctionDecl(f) => {
                if let Some(ref name) = f.name {
                    local_fns.insert(name.clone());
                }
            }
            Stmt::VarDecl { decls, .. } => {
                for d in decls {
                    if matches!(
                        d.init,
                        Some(Expr::ArrowFunction { .. } | Expr::FunctionExpr(_))
                    ) {
                        let mut pnames = Vec::new();
                        d.pattern.collect_idents(&mut pnames);
                        if pnames.len() == 1 {
                            local_fns.insert(pnames.into_iter().next().unwrap());
                        }
                    }
                }
            }
            Stmt::Export(exp) => {
                for s in &exp.specifiers {
                    exported.insert(s.clone());
                }
                if let Some(inner) = &exp.decl {
                    if let Stmt::FunctionDecl(f) = &**inner {
                        if let Some(ref name) = f.name {
                            exported.insert(name.clone());
                        }
                    }
                }
            }
            Stmt::ExportAssign {
                expr: Expr::Ident(name, _),
                ..
            } => {
                exported.insert(name.clone());
            }
            Stmt::Expr(
                Expr::Assign {
                    left:
                        box Expr::Member {
                            object, property, ..
                        },
                    right: value,
                    ..
                },
                _,
            ) => {
                if matches!(&**object, Expr::Ident(o, _) if o == "module")
                    && property == "exports"
                {
                    if let Expr::Ident(name, _) = &**value {
                        exported.insert(name.clone());
                    } else if let Expr::ObjectLit(props, _) = &**value {
                        for p in props {
                            if let ObjectProp::Property {
                                value: Expr::Ident(name, _),
                                ..
                            } = p
                            {
                                exported.insert(name.clone());
                            }
                        }
                    }
                } else if matches!(&**object, Expr::Ident(o, _) if o == "exports") {
                    if let Expr::Ident(name, _) = &**value {
                        exported.insert(name.clone());
                    }
                }
            }
            _ => {}
        }
    }

    let mut out: HashMap<String, CallParamSummary> = HashMap::new();
    for stmt in &file.statements {
        walk_stmt_calls(stmt, &local_fns, &exported, known_functions, &mut out);
    }
    out
}

fn arg_call_fact(arg: &Expr, local_fns: &HashSet<String>, known_functions: &HashSet<String>) -> CallParamFact {
    match arg {
        Expr::Number(_, _, _) => CallParamFact {
            non_null: true,
            callable: false,
            numeric: true,
        },
        Expr::StringLit(_, _)
        | Expr::Bool(_, _)
        | Expr::TemplateLit { .. }
        | Expr::ArrayLit(_, _)
        | Expr::ObjectLit(_, _)
        | Expr::New { .. } => CallParamFact {
            non_null: true,
            callable: false,
            numeric: false,
        },
        Expr::ArrowFunction { .. } | Expr::FunctionExpr(_) => CallParamFact {
            non_null: true,
            callable: true,
            numeric: false,
        },
        Expr::This(_) => CallParamFact {
            non_null: true,
            callable: false,
            numeric: false,
        },
        Expr::Ident(name, _) => {
            let is_fn = local_fns.contains(name) || known_functions.contains(name);
            CallParamFact {
                non_null: is_fn,
                callable: is_fn,
                numeric: false,
            }
        }
        Expr::Unary { op, .. } => CallParamFact {
            non_null: !matches!(op, UnaryOp::Await | UnaryOp::Void),
            callable: false,
            numeric: matches!(op, UnaryOp::Minus | UnaryOp::Plus | UnaryOp::BitNot),
        },
        Expr::Binary { op, .. } => CallParamFact {
            non_null: true,
            callable: false,
            numeric: matches!(
                op,
                BinaryOp::Sub
                    | BinaryOp::Mul
                    | BinaryOp::Div
                    | BinaryOp::Mod
                    | BinaryOp::Exp
                    | BinaryOp::BitAnd
                    | BinaryOp::BitOr
                    | BinaryOp::BitXor
                    | BinaryOp::Shl
                    | BinaryOp::Shr
                    | BinaryOp::ShrUnsigned
            ),
        },
        _ => CallParamFact {
            non_null: false,
            callable: false,
            numeric: false,
        },
    }
}

fn walk_stmt_calls(
    stmt: &Stmt,
    local_fns: &HashSet<String>,
    exported: &HashSet<String>,
    known_functions: &HashSet<String>,
    out: &mut HashMap<String, CallParamSummary>,
) {
    match stmt {
        Stmt::FunctionDecl(f) => {
            if let Some(ref b) = f.body {
                for s in &b.stmts {
                    walk_stmt_calls(s, local_fns, exported, known_functions, out);
                }
            }
        }
        Stmt::VarDecl { decls, .. } => {
            for d in decls {
                if let Some(ref init) = d.init {
                    walk_expr_calls(init, local_fns, exported, known_functions, out);
                }
            }
        }
        Stmt::Expr(e, _) => walk_expr_calls(e, local_fns, exported, known_functions, out),
        Stmt::Return(Some(e), _) => walk_expr_calls(e, local_fns, exported, known_functions, out),
        Stmt::Block(b) => {
            for s in &b.stmts {
                walk_stmt_calls(s, local_fns, exported, known_functions, out);
            }
        }
        Stmt::If {
            cond,
            then_branch,
            else_branch,
            ..
        } => {
            walk_expr_calls(cond, local_fns, exported, known_functions, out);
            walk_stmt_calls(then_branch, local_fns, exported, known_functions, out);
            if let Some(eb) = else_branch {
                walk_stmt_calls(eb, local_fns, exported, known_functions, out);
            }
        }
        Stmt::While { cond, body, .. } | Stmt::DoWhile { body, cond, .. } => {
            walk_expr_calls(cond, local_fns, exported, known_functions, out);
            walk_stmt_calls(body, local_fns, exported, known_functions, out);
        }
        Stmt::For {
            init,
            cond,
            update,
            body,
            ..
        } => {
            if let Some(i) = init {
                match i {
                    ForInit::Expr(e) => {
                        walk_expr_calls(e, local_fns, exported, known_functions, out);
                    }
                    ForInit::VarDecl { decls, .. } => {
                        for d in decls {
                            if let Some(ref e) = d.init {
                                walk_expr_calls(e, local_fns, exported, known_functions, out);
                            }
                        }
                    }
                }
            }
            if let Some(c) = cond {
                walk_expr_calls(c, local_fns, exported, known_functions, out);
            }
            if let Some(u) = update {
                walk_expr_calls(u, local_fns, exported, known_functions, out);
            }
            walk_stmt_calls(body, local_fns, exported, known_functions, out);
        }
        Stmt::ForOf { iterable, body, .. } | Stmt::ForIn { object: iterable, body, .. } => {
            walk_expr_calls(iterable, local_fns, exported, known_functions, out);
            walk_stmt_calls(body, local_fns, exported, known_functions, out);
        }
        Stmt::Try {
            body,
            catch_clause,
            finally_block,
            ..
        } => {
            for s in &body.stmts {
                walk_stmt_calls(s, local_fns, exported, known_functions, out);
            }
            if let Some(h) = catch_clause {
                for s in &h.body.stmts {
                    walk_stmt_calls(s, local_fns, exported, known_functions, out);
                }
            }
            if let Some(f) = finally_block {
                for s in &f.stmts {
                    walk_stmt_calls(s, local_fns, exported, known_functions, out);
                }
            }
        }
        Stmt::Export(exp) => {
            if let Some(inner) = &exp.decl {
                walk_stmt_calls(inner, local_fns, exported, known_functions, out);
            }
        }
        _ => {}
    }
}

fn walk_expr_calls(
    expr: &Expr,
    local_fns: &HashSet<String>,
    exported: &HashSet<String>,
    known_functions: &HashSet<String>,
    out: &mut HashMap<String, CallParamSummary>,
) {
    match expr {
        Expr::Call { callee, args, .. } | Expr::New { callee, args, .. } => {
            if let Expr::Ident(fn_name, _) = &**callee {
                if local_fns.contains(fn_name) && !exported.contains(fn_name) {
                    let entry = out.entry(fn_name.clone()).or_default();
                    if entry.call_count == 0 {
                        entry.params = args
                            .iter()
                            .map(|a| arg_call_fact(a, local_fns, known_functions))
                            .collect();
                    } else {
                        for (i, p) in entry.params.iter_mut().enumerate() {
                            if let Some(arg) = args.get(i) {
                                let f = arg_call_fact(arg, local_fns, known_functions);
                                p.non_null &= f.non_null;
                                p.callable &= f.callable;
                                p.numeric &= f.numeric;
                            } else {
                                p.non_null = false;
                                p.callable = false;
                                p.numeric = false;
                            }
                        }
                    }
                    entry.call_count += 1;
                }
            }
            walk_expr_calls(callee, local_fns, exported, known_functions, out);
            for a in args {
                walk_expr_calls(a, local_fns, exported, known_functions, out);
            }
        }
        Expr::ArrowFunction { body, .. } => match body {
            ArrowBody::Block(b) => {
                for s in &b.stmts {
                    walk_stmt_calls(s, local_fns, exported, known_functions, out);
                }
            }
            ArrowBody::Expr(e) => walk_expr_calls(e, local_fns, exported, known_functions, out),
        },
        Expr::FunctionExpr(f) => {
            if let Some(ref b) = f.body {
                for s in &b.stmts {
                    walk_stmt_calls(s, local_fns, exported, known_functions, out);
                }
            }
        }
        Expr::Binary { left, right, .. } | Expr::Logical { left, right, .. } => {
            walk_expr_calls(left, local_fns, exported, known_functions, out);
            walk_expr_calls(right, local_fns, exported, known_functions, out);
        }
        Expr::Assign { left, right, .. } => {
            walk_expr_calls(left, local_fns, exported, known_functions, out);
            walk_expr_calls(right, local_fns, exported, known_functions, out);
        }
        Expr::Unary { expr: inner, .. } | Expr::TypeAssertion { expr: inner, .. } => {
            walk_expr_calls(inner, local_fns, exported, known_functions, out);
        }
        Expr::Member { object, .. } => {
            walk_expr_calls(object, local_fns, exported, known_functions, out);
        }
        Expr::Index { object, index, .. } => {
            walk_expr_calls(object, local_fns, exported, known_functions, out);
            walk_expr_calls(index, local_fns, exported, known_functions, out);
        }
        Expr::Conditional {
            cond,
            then_expr,
            else_expr,
            ..
        } => {
            walk_expr_calls(cond, local_fns, exported, known_functions, out);
            walk_expr_calls(then_expr, local_fns, exported, known_functions, out);
            walk_expr_calls(else_expr, local_fns, exported, known_functions, out);
        }
        Expr::ArrayLit(elems, _) => {
            for e in elems {
                match e {
                    ArrayElem::Expr(inner) | ArrayElem::Spread(inner) => {
                        walk_expr_calls(inner, local_fns, exported, known_functions, out);
                    }
                    ArrayElem::Hole => {}
                }
            }
        }
        Expr::ObjectLit(props, _) => {
            for p in props {
                if let ObjectProp::Property { value, .. } = p {
                    walk_expr_calls(value, local_fns, exported, known_functions, out);
                }
            }
        }
        _ => {}
    }
}


fn arg_call_fact_with_env(arg: &Expr, env: &Env) -> CallParamFact {
    let base = arg_call_fact(arg, &env.known_functions, &env.known_functions);
    if base.non_null && base.callable && base.numeric {
        return base;
    }
    if let Some(path) = extract_expr_path(arg) {
        let non_null = base.non_null
            || env.guarded_non_null.contains(&path)
            || matches!(env.null_states.get(&path), Some(NullState::DefinitelyNonNull));
        let callable = base.callable
            || env.guarded_callable.contains(&path)
            || env.types.get(&path) == Some(&InferredType::Function);
        let numeric = base.numeric
            || env.guarded_non_nan.contains(&path)
            || env.types.get(&path) == Some(&InferredType::Number);
        return CallParamFact {
            non_null,
            callable,
            numeric,
        };
    }
    base
}

fn apply_call_param_facts(params: &[Param], facts: &[CallParamFact], env: &mut Env) {
    for (idx, p) in params.iter().enumerate() {
        if p.ty.is_some() || p.is_optional || p.default_value.is_some() {
            continue;
        }
        let Some(fact) = facts.get(idx) else {
            continue;
        };
        let mut idents = Vec::new();
        p.pattern.collect_idents(&mut idents);
        for id in idents {
            if fact.non_null {
                env.null_states
                    .insert(id.clone(), NullState::DefinitelyNonNull);
                env.guarded_non_null.insert(id.clone());
            }
            if fact.callable {
                env.types.insert(id.clone(), InferredType::Function);
                env.guarded_callable.insert(id.clone());
            }
            if fact.numeric {
                env.types.insert(id.clone(), InferredType::Number);
                env.guarded_non_nan.insert(id);
            }
        }
    }
}

fn apply_styled_template_params(params: &[Param], env: &mut Env) {
    if let Some(first) = params.first() {
        let mut idents = Vec::new();
        first.pattern.collect_idents(&mut idents);
        for id in idents {
            env.null_states
                .insert(id.clone(), NullState::DefinitelyNonNull);
            env.guarded_non_null.insert(id.clone());
            let theme_path = format!("{id}.theme");
            env.null_states
                .insert(theme_path.clone(), NullState::DefinitelyNonNull);
            env.guarded_non_null.insert(theme_path);
        }
    }
}

fn apply_test_runner_params(params: &[Param], env: &mut Env) {
    for p in params {
        let mut idents = Vec::new();
        p.pattern.collect_idents(&mut idents);
        for id in idents {
            if matches!(id.as_str(), "assert" | "t") {
                env.null_states
                    .insert(id.clone(), NullState::DefinitelyNonNull);
                env.guarded_non_null.insert(id);
            }
        }
    }
}

fn is_styled_callee(callee: &Expr) -> bool {
    match callee {
        Expr::Ident(name, _) => {
            matches!(
                name.as_str(),
                "styled" | "css" | "createGlobalStyle" | "keyframes"
            )
        }
        Expr::Member { object, .. } => is_styled_callee(object),
        Expr::Call { callee: inner, .. } => is_styled_callee(inner),
        _ => false,
    }
}

fn is_test_runner_callee(callee: &Expr) -> bool {
    match callee {
        Expr::Ident(name, _) => {
            matches!(
                name.as_str(),
                "test" | "it" | "describe" | "beforeEach" | "afterEach" | "beforeAll" | "afterAll"
            )
        }
        Expr::Member {
            object, property, ..
        } => {
            (matches!(&**object, Expr::Ident(o, _) if o == "QUnit")
                && matches!(property.as_str(), "test" | "only" | "skip" | "todo" | "module"))
                || matches!(property.as_str(), "beforeEach" | "afterEach")
        }
        _ => false,
    }
}
