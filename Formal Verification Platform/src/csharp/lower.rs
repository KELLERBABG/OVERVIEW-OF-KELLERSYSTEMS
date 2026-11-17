//! Lowering and formal verification analysis for C# source code.
//!
//! Verifies 5 critical defect classes in C#:
//! 1. `cs-null-reference`: Dereferencing nullable `T?` or unverified null without null-check (`if (x != null)`) or null-coalescing (`??`)
//! 2. `cs-index-out-of-range`: Array indexing `arr[i]` where index is not provably within `0 <= i < arr.Length`
//! 3. `cs-span-oob`: `Span<T>` or `ReadOnlySpan<T>` slicing/indexing beyond length
//! 4. `cs-div-by-zero`: Division/modulo by integer variable that can be zero
//! 5. `cs-invalid-cast`: Explicit casting without preceding `is` or `as` check

use crate::csharp::ast::*;
use crate::langaudit::Finding;
use crate::python::solver::SolverVerdict;
use crate::vir::ast::{
    DiagnosticKind, VirBasicBlock, VirBinaryOp, VirExpr, VirFunction, VirParam, VirStatement,
    VirTerminator, VirType, VirUnaryOp,
};
use crate::vir::effect::EffectSet;
use std::collections::{HashMap, HashSet};

const UNBOUNDED_MIN: i64 = -1_000_000_000;
const UNBOUNDED_MAX: i64 = 1_000_000_000;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NullState {
    DefinitelyNull,
    DefinitelyNonNull,
    NullableAnnotated,
    Unknown,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Interval {
    pub min: i64,
    pub max: i64,
}

impl Interval {
    pub fn new(min: i64, max: i64) -> Self {
        Self { min, max }
    }
    pub fn point(v: i64) -> Self {
        Self { min: v, max: v }
    }
    pub fn non_negative() -> Self {
        Self {
            min: 0,
            max: UNBOUNDED_MAX,
        }
    }
    pub fn unknown() -> Self {
        Self {
            min: UNBOUNDED_MIN,
            max: UNBOUNDED_MAX,
        }
    }
    pub fn is_constant(&self) -> bool {
        self.min == self.max
    }
    pub fn has_lower_bound(&self) -> bool {
        self.min > UNBOUNDED_MIN
    }
    pub fn has_upper_bound(&self) -> bool {
        self.max < UNBOUNDED_MAX
    }
    pub fn has_nontrivial_bound(&self) -> bool {
        self.has_lower_bound() || self.has_upper_bound()
    }
    pub fn contains_zero(&self) -> bool {
        self.min <= 0 && self.max >= 0
    }
    pub fn neg(&self) -> Self {
        let min = if self.max >= UNBOUNDED_MAX {
            UNBOUNDED_MIN
        } else {
            self.max.saturating_neg().max(UNBOUNDED_MIN)
        };
        let max = if self.min <= UNBOUNDED_MIN {
            UNBOUNDED_MAX
        } else {
            self.min.saturating_neg().min(UNBOUNDED_MAX)
        };
        Self { min, max }
    }
    pub fn add(&self, other: &Self) -> Self {
        let min = if self.min <= UNBOUNDED_MIN || other.min <= UNBOUNDED_MIN {
            UNBOUNDED_MIN
        } else {
            self.min.saturating_add(other.min).max(UNBOUNDED_MIN)
        };
        let max = if self.max >= UNBOUNDED_MAX || other.max >= UNBOUNDED_MAX {
            UNBOUNDED_MAX
        } else {
            self.max.saturating_add(other.max).min(UNBOUNDED_MAX)
        };
        Self { min, max }
    }
    pub fn sub(&self, other: &Self) -> Self {
        self.add(&other.neg())
    }
    pub fn mul(&self, other: &Self) -> Self {
        if !self.has_lower_bound()
            || !self.has_upper_bound()
            || !other.has_lower_bound()
            || !other.has_upper_bound()
        {
            if (self.is_constant() && self.min == 0) || (other.is_constant() && other.min == 0) {
                return Self::point(0);
            }
            return Self::unknown();
        }
        let p1 = self.min.saturating_mul(other.min);
        let p2 = self.min.saturating_mul(other.max);
        let p3 = self.max.saturating_mul(other.min);
        let p4 = self.max.saturating_mul(other.max);
        let min = p1.min(p2).min(p3).min(p4).max(UNBOUNDED_MIN);
        let max = p1.max(p2).max(p3).max(p4).min(UNBOUNDED_MAX);
        Self { min, max }
    }
    pub fn union(&self, other: &Self) -> Self {
        Self {
            min: self.min.min(other.min),
            max: self.max.max(other.max),
        }
    }
}

#[derive(Debug, Clone)]
pub struct Env {
    pub null_states: HashMap<String, NullState>,
    pub intervals: HashMap<String, Interval>,
    pub array_sizes: HashMap<String, Option<usize>>,
    pub span_sizes: HashMap<String, Option<usize>>,
    pub length_intervals: HashMap<String, Interval>,
    pub is_span: HashSet<String>,
    pub is_array: HashSet<String>,
    pub var_types: HashMap<String, CSharpType>,
    pub loop_bounds: HashMap<String, String>, // loop_var -> collection_name
    pub guarded_bounds: HashSet<(String, String)>, // (index_var, collection_name)
    pub is_guards: HashSet<(String, String)>, // (var_name, TargetType)
    pub as_guards: HashSet<(String, String)>, // (var_name, TargetType)
    pub guarded_non_zero: HashSet<String>,
    pub guarded_non_null: HashSet<String>,
    pub guarded_non_neg: HashSet<String>,
    pub known_classes: HashSet<String>,
    pub class_members: HashSet<String>,
    pub local_vars: HashSet<String>,
    pub path_assumptions: Vec<(VirExpr, Vec<String>, bool)>, // (expr, orig_vars, has_const)
    pub length_rel_assumptions: Vec<(String, VirExpr, Vec<String>)>, // (col_name, expr, orig_vars)
}

impl Env {
    pub fn new() -> Self {
        let mut known_classes = HashSet::new();
        for c in &[
            "Math",
            "Console",
            "Convert",
            "Array",
            "String",
            "Environment",
            "File",
            "Directory",
            "Path",
            "Task",
            "Thread",
            "GC",
            "DateTime",
            "TimeSpan",
            "Guid",
            "Regex",
            "BigInteger",
            "Assert",
            "Is",
            "Does",
            "Throws",
            "Has",
            "NUnit",
            "System",
            "Debug",
            "Trace",
            "BitConverter",
            "MemoryMarshal",
            "Unsafe",
            "MemoryExtensions",
            "Enumerable",
            "Buffer",
            "Int32",
            "Int64",
            "Double",
            "Single",
            "Boolean",
            "Char",
            "Byte",
            "ArgumentNullException",
            "ArgumentException",
            "ArgumentOutOfRangeException",
            "InvalidOperationException",
            "IndexOutOfRangeException",
            "string",
            "int",
            "long",
            "short",
            "byte",
            "sbyte",
            "uint",
            "ulong",
            "ushort",
            "float",
            "double",
            "decimal",
            "bool",
            "char",
            "object",
        ] {
            known_classes.insert(c.to_string());
        }

        Self {
            null_states: HashMap::new(),
            intervals: HashMap::new(),
            array_sizes: HashMap::new(),
            span_sizes: HashMap::new(),
            length_intervals: HashMap::new(),
            is_span: HashSet::new(),
            is_array: HashSet::new(),
            var_types: HashMap::new(),
            loop_bounds: HashMap::new(),
            guarded_bounds: HashSet::new(),
            is_guards: HashSet::new(),
            as_guards: HashSet::new(),
            guarded_non_zero: HashSet::new(),
            guarded_non_null: HashSet::new(),
            guarded_non_neg: HashSet::new(),
            known_classes,
            class_members: HashSet::new(),
            local_vars: HashSet::new(),
            path_assumptions: Vec::new(),
            length_rel_assumptions: Vec::new(),
        }
    }
}

#[derive(Debug, Clone)]
pub struct LowerResult {
    pub functions_lowered: usize,
    pub obligations_total: usize,
    pub obligations_proved_safe: usize,
    pub findings: Vec<Finding>,
    pub vir_functions: Vec<VirFunction>,
}

pub struct Verifier {
    file_path: String,
    pub functions_lowered: usize,
    pub obligations_total: usize,
    pub obligations_proved_safe: usize,
    pub findings: Vec<Finding>,
    pub vir_functions: Vec<VirFunction>,
    pub summaries: crate::vir::interproc::ProgramSummaries,
    pub per_type_summaries: HashMap<String, crate::vir::interproc::ProgramSummaries>,
    pub bool_guards: HashMap<(Option<String>, String, usize), (Vec<String>, Expr)>,
    pub member_types: HashMap<(String, String), CSharpType>,
    pub method_owners: HashMap<(String, usize), Vec<String>>,
    pub current_type: Option<String>,
    pub next_call_id: std::cell::Cell<usize>,
}

impl Verifier {
    pub fn new(file_path: &str) -> Self {
        Self {
            file_path: file_path.to_string(),
            functions_lowered: 0,
            obligations_total: 0,
            obligations_proved_safe: 0,
            findings: Vec::new(),
            vir_functions: Vec::new(),
            summaries: crate::vir::interproc::ProgramSummaries::default(),
            per_type_summaries: HashMap::new(),
            bool_guards: HashMap::new(),
            member_types: HashMap::new(),
            method_owners: HashMap::new(),
            current_type: None,
            next_call_id: std::cell::Cell::new(0),
        }
    }

    pub fn verify_unit(&mut self, unit: &CompilationUnit) -> LowerResult {
        let mut base_env = Env::new();

        // Compute interprocedural summaries over all methods in the compilation unit
        let all_vir_funcs = lower_unit_to_vir(unit);
        self.summaries = crate::vir::interproc::ProgramSummaries::from_functions(&all_vir_funcs);

        // Collect declared type names & metadata into known_classes and summary tables
        for t in &unit.types {
            self.collect_type_names(t, &mut base_env);
            self.index_type_metadata(t);
        }

        for t in &unit.types {
            self.verify_type(t, &base_env);
        }

        LowerResult {
            functions_lowered: self.functions_lowered,
            obligations_total: self.obligations_total,
            obligations_proved_safe: self.obligations_proved_safe,
            findings: self.findings.clone(),
            vir_functions: self.vir_functions.clone(),
        }
    }

    fn collect_type_names(&self, ty: &TypeDecl, env: &mut Env) {
        env.known_classes.insert(ty.name.clone());
        for nested in &ty.nested_types {
            self.collect_type_names(nested, env);
        }
    }

    fn index_type_metadata(&mut self, ty: &TypeDecl) {
        let mut type_vir_funcs = Vec::new();
        for f in &ty.fields {
            self.member_types
                .insert((ty.name.clone(), f.name.clone()), f.ty.clone());
        }
        for p in &ty.properties {
            self.member_types
                .insert((ty.name.clone(), p.name.clone()), p.ty.clone());
            if let Some(ref getter) = p.getter {
                type_vir_funcs.push(lower_property_accessor_to_vir(
                    &format!("get_{}", p.name),
                    &[],
                    Some(&p.ty),
                    getter,
                ));
            }
            if let Some(ref setter) = p.setter {
                let value_param = vec![Param {
                    name: "value".to_string(),
                    ty: p.ty.clone(),
                    modifiers: vec![],
                    default_val: None,
                    loc: p.loc,
                }];
                type_vir_funcs.push(lower_property_accessor_to_vir(
                    &format!("set_{}", p.name),
                    &value_param,
                    None,
                    setter,
                ));
            }
        }
        for m in &ty.methods {
            type_vir_funcs.push(lower_method_to_vir(m));
            let owners = self
                .method_owners
                .entry((m.name.clone(), m.params.len()))
                .or_default();
            if !owners.contains(&ty.name) {
                owners.push(ty.name.clone());
            }
            if let Some(guard_info) = extract_method_bool_guard(m) {
                self.bool_guards.insert(
                    (Some(ty.name.clone()), m.name.clone(), m.params.len()),
                    guard_info.clone(),
                );
                self.bool_guards
                    .entry((None, m.name.clone(), m.params.len()))
                    .or_insert(guard_info);
            }
        }
        for c in &ty.constructors {
            type_vir_funcs.push(lower_constructor_to_vir(c));
        }
        let type_summaries =
            crate::vir::interproc::ProgramSummaries::from_functions(&type_vir_funcs);
        self.per_type_summaries
            .insert(ty.name.clone(), type_summaries);

        for nested in &ty.nested_types {
            self.index_type_metadata(nested);
        }
    }

    fn setup_type_members(&self, ty: &TypeDecl, env: &mut Env) {
        for f in &ty.fields {
            env.class_members.insert(f.name.clone());
            let key = format!("this.{}", f.name);
            env.var_types.insert(key.clone(), f.ty.clone());
            if f.ty.is_span {
                env.is_span.insert(key.clone());
                env.span_sizes.insert(key.clone(), None);
            } else if f.ty.array_dims > 0 {
                env.is_array.insert(key.clone());
                let init_sz = match &f.init {
                    Some(Expr::NewArray {
                        dims, initializer, ..
                    }) => {
                        if let Some(Expr::Int(n, _)) = dims.first() {
                            if *n >= 0 {
                                Some(*n as usize)
                            } else {
                                None
                            }
                        } else {
                            initializer.as_ref().map(|inits| inits.len())
                        }
                    }
                    _ => None,
                };
                env.array_sizes.insert(key.clone(), init_sz);
            }
            match &f.init {
                Some(Expr::Null(_)) => {
                    env.null_states.insert(key, NullState::DefinitelyNull);
                }
                Some(
                    Expr::NewObject { .. } | Expr::NewArray { .. } | Expr::StringLit(..),
                ) => {
                    env.guarded_non_null.insert(key.clone());
                    env.null_states.insert(key, NullState::DefinitelyNonNull);
                }
                Some(Expr::Int(n, _)) if !f.ty.is_reference() => {
                    env.intervals.insert(key, Interval::point(*n));
                }
                Some(Expr::MethodCall { method, .. }) if cs_total_result_method(method) => {
                    env.guarded_non_null.insert(key.clone());
                    env.null_states.insert(key, NullState::DefinitelyNonNull);
                }
                Some(other) if cs_expr_never_null(other) => {
                    env.guarded_non_null.insert(key.clone());
                    env.null_states.insert(key, NullState::DefinitelyNonNull);
                }
                _ => {
                    if f.ty.is_nullable {
                        env.null_states
                            .insert(key, NullState::NullableAnnotated);
                    } else if f.ty.is_reference() {
                        env.null_states.insert(key, NullState::Unknown);
                    } else {
                        env.intervals.insert(key, Interval::unknown());
                    }
                }
            }
        }
        for p in &ty.properties {
            env.class_members.insert(p.name.clone());
            let key = format!("this.{}", p.name);
            env.var_types.insert(key.clone(), p.ty.clone());
            if p.ty.is_span {
                env.is_span.insert(key.clone());
                env.span_sizes.insert(key.clone(), None);
            } else if p.ty.array_dims > 0 {
                env.is_array.insert(key.clone());
                env.array_sizes.insert(key.clone(), None);
            }
            if p.ty.is_nullable {
                env.null_states
                    .insert(key, NullState::NullableAnnotated);
            } else if p.ty.is_reference() {
                env.null_states.insert(key, NullState::Unknown);
            } else {
                env.intervals.insert(key, Interval::unknown());
            }
        }
    }

    fn infer_receiver_type(&self, target: &Option<Box<Expr>>, env: &Env) -> Option<String> {
        match target {
            None => self.current_type.clone(),
            Some(expr) => match expr.as_ref() {
                Expr::This(_) => self.current_type.clone(),
                Expr::Ident(name, _) if cs_static_receiver(name, env) => Some(name.clone()),
                _ => {
                    if let Some(key) = canonical_access_key(expr, env) {
                        if let Some(ty) = env.var_types.get(&key) {
                            return Some(ty.name.clone());
                        }
                    }
                    None
                }
            },
        }
    }

    fn resolve_method_summary(
        &self,
        target: &Option<Box<Expr>>,
        method_name: &str,
        arity: usize,
        env: &Env,
    ) -> Option<&crate::vir::interproc::FunctionSummary> {
        if let Some(recv_ty) = self.infer_receiver_type(target, env) {
            if let Some(ts) = self.per_type_summaries.get(&recv_ty) {
                if let Some(s) = ts.get(method_name) {
                    if s.params.len() == arity {
                        return Some(s);
                    }
                }
            }
        }
        if let Some(owners) = self.method_owners.get(&(method_name.to_string(), arity)) {
            if owners.len() == 1 {
                if let Some(ts) = self.per_type_summaries.get(&owners[0]) {
                    if let Some(s) = ts.get(method_name) {
                        if s.params.len() == arity {
                            return Some(s);
                        }
                    }
                }
            }
        }
        self.summaries
            .get(method_name)
            .filter(|s| s.params.len() == arity)
    }

    fn resolve_bool_guard(
        &self,
        target: &Option<Box<Expr>>,
        method_name: &str,
        arity: usize,
        env: &Env,
    ) -> Option<&(Vec<String>, Expr)> {
        if let Some(recv_ty) = self.infer_receiver_type(target, env) {
            if let Some(g) =
                self.bool_guards
                    .get(&(Some(recv_ty), method_name.to_string(), arity))
            {
                return Some(g);
            }
        }
        if let Some(owners) = self.method_owners.get(&(method_name.to_string(), arity)) {
            if owners.len() == 1 {
                if let Some(g) = self.bool_guards.get(&(
                    Some(owners[0].clone()),
                    method_name.to_string(),
                    arity,
                )) {
                    return Some(g);
                }
            }
        }
        self.bool_guards
            .get(&(None, method_name.to_string(), arity))
    }

    /// Fields that every constructor and every framework setup method (`[SetUp]`,
    /// `[TestInitialize]`, `[OneTimeSetUp]`, or an xUnit-style `SetUp`) assigns a
    /// non-null value to are non-null inside the type's other members.
    fn apply_initializer_facts(&mut self, ty: &TypeDecl, type_env: &mut Env) {
        let mut envs: Vec<Env> = Vec::new();
        let saved_total = self.obligations_total;
        let saved_proved = self.obligations_proved_safe;
        let saved_findings = self.findings.len();

        let mut seed = |params: &[Param], type_env: &Env| {
            let mut env = type_env.clone();
            for p in params {
                env.local_vars.insert(p.name.clone());
                env.var_types.insert(p.name.clone(), p.ty.clone());
                if p.ty.array_dims > 0 {
                    env.is_array.insert(p.name.clone());
                    env.array_sizes.insert(p.name.clone(), None);
                }
                if p.ty.is_nullable {
                    env.null_states
                        .insert(p.name.clone(), NullState::NullableAnnotated);
                } else if p.ty.is_reference() {
                    env.null_states.insert(p.name.clone(), NullState::Unknown);
                } else {
                    env.intervals.insert(p.name.clone(), Interval::unknown());
                }
            }
            env
        };

        for c in &ty.constructors {
            let Some(ref body) = c.body else { continue };
            let mut cenv = seed(&c.params, type_env);
            self.verify_block(body, &mut cenv);
            envs.push(cenv);
        }

        for m in &ty.methods {
            let is_setup = m.modifiers.iter().any(|x| {
                matches!(
                    x.as_str(),
                    "@SetUp" | "@OneTimeSetUp" | "@TestInitialize" | "@ClassInitialize" | "@BeforeEach"
                )
            }) || m.name.eq_ignore_ascii_case("setup")
                || m.name.eq_ignore_ascii_case("initialize");
            if !is_setup {
                continue;
            }
            let Some(ref body) = m.body else { continue };
            let mut senv = seed(&m.params, type_env);
            self.verify_block(body, &mut senv);
            envs.push(senv);
        }

        // The setup/constructor runs were only there to learn field facts.
        self.obligations_total = saved_total;
        self.obligations_proved_safe = saved_proved;
        self.findings.truncate(saved_findings);

        if envs.is_empty() {
            return;
        }
        for f in &ty.fields {
            if !f.ty.is_reference() || f.ty.is_nullable {
                continue;
            }
            let key = format!("this.{}", f.name);
            let all_non_null = envs.iter().all(|e| {
                e.guarded_non_null.contains(&key)
                    || e.null_states.get(&key) == Some(&NullState::DefinitelyNonNull)
            });
            if all_non_null {
                type_env
                    .null_states
                    .insert(key.clone(), NullState::DefinitelyNonNull);
                type_env.guarded_non_null.insert(key);
            }
        }
    }

    fn verify_type(&mut self, ty: &TypeDecl, base_env: &Env) {
        let prev_type = self.current_type.replace(ty.name.clone());
        let mut type_env = base_env.clone();
        self.setup_type_members(ty, &mut type_env);
        self.apply_initializer_facts(ty, &mut type_env);

        for m in &ty.methods {
            self.verify_method(m, &type_env);
        }
        for c in &ty.constructors {
            self.verify_constructor(c, &type_env);
        }
        for p in &ty.properties {
            self.verify_property(p, &type_env);
        }
        for nested in &ty.nested_types {
            self.verify_type(nested, base_env);
        }
        self.current_type = prev_type;
    }

    fn verify_method(&mut self, method: &MethodDecl, base_env: &Env) {
        self.functions_lowered += 1;
        self.vir_functions.push(lower_method_to_vir(method));
        let Some(ref body) = method.body else {
            return;
        };

        let mut env = base_env.clone();

        for p in &method.params {
            env.local_vars.insert(p.name.clone());
            env.var_types.insert(p.name.clone(), p.ty.clone());
            if p.ty.is_span || p.name.to_lowercase().contains("span") {
                env.is_span.insert(p.name.clone());
                env.span_sizes.insert(p.name.clone(), None);
            } else if p.ty.array_dims > 0 {
                env.is_array.insert(p.name.clone());
                env.array_sizes.insert(p.name.clone(), None);
            }

            if p.ty.is_nullable {
                env.null_states
                    .insert(p.name.clone(), NullState::NullableAnnotated);
            } else if p.ty.is_reference() {
                env.null_states.insert(p.name.clone(), NullState::Unknown);
            } else {
                env.intervals.insert(p.name.clone(), Interval::unknown());
            }
        }

        self.verify_block(body, &mut env);
    }

    fn verify_constructor(&mut self, ctor: &ConstructorDecl, base_env: &Env) {
        self.functions_lowered += 1;
        self.vir_functions.push(lower_constructor_to_vir(ctor));
        let Some(ref body) = ctor.body else {
            return;
        };

        let mut env = base_env.clone();

        for p in &ctor.params {
            env.local_vars.insert(p.name.clone());
            env.var_types.insert(p.name.clone(), p.ty.clone());
            if p.ty.is_span || p.name.to_lowercase().contains("span") {
                env.is_span.insert(p.name.clone());
                env.span_sizes.insert(p.name.clone(), None);
            } else if p.ty.array_dims > 0 {
                env.is_array.insert(p.name.clone());
                env.array_sizes.insert(p.name.clone(), None);
            }

            if p.ty.is_nullable {
                env.null_states
                    .insert(p.name.clone(), NullState::NullableAnnotated);
            } else if p.ty.is_reference() {
                env.null_states.insert(p.name.clone(), NullState::Unknown);
            } else {
                env.intervals.insert(p.name.clone(), Interval::unknown());
            }
        }

        self.verify_block(body, &mut env);
    }

    fn verify_property(&mut self, prop: &PropertyDecl, base_env: &Env) {
        if let Some(ref getter) = prop.getter {
            self.functions_lowered += 1;
            self.vir_functions.push(lower_property_accessor_to_vir(
                &format!("get_{}", prop.name),
                &[],
                Some(&prop.ty),
                getter,
            ));
            let mut env = base_env.clone();
            self.verify_block(getter, &mut env);
        }
        if let Some(ref setter) = prop.setter {
            self.functions_lowered += 1;
            let value_param = vec![Param {
                name: "value".to_string(),
                ty: prop.ty.clone(),
                modifiers: vec![],
                default_val: None,
                loc: prop.loc,
            }];
            self.vir_functions.push(lower_property_accessor_to_vir(
                &format!("set_{}", prop.name),
                &value_param,
                None,
                setter,
            ));
            let mut env = base_env.clone();
            env.local_vars.insert("value".into());
            env.var_types.insert("value".into(), prop.ty.clone());
            if prop.ty.is_reference() {
                env.null_states
                    .insert("value".into(), NullState::Unknown);
            } else {
                env.intervals.insert("value".into(), Interval::unknown());
            }
            self.verify_block(setter, &mut env);
        }
    }

    fn verify_block(&mut self, block: &Block, env: &mut Env) -> bool {
        for stmt in &block.stmts {
            let terminates = self.verify_stmt(stmt, env);
            if terminates {
                return true;
            }
        }
        false
    }

    fn verify_stmt(&mut self, stmt: &Stmt, env: &mut Env) -> bool {
        match stmt {
            Stmt::Block(b) => self.verify_block(b, env),

            Stmt::Expr(e, _) => {
                self.check_expr(e, env);
                false
            }

            Stmt::VarDecl { ty, vars, .. } => {
                for (name, init) in vars {
                    invalidate_var(name, env);
                    env.local_vars.insert(name.clone());
                    env.var_types.insert(name.clone(), ty.clone());
                    let var_is_span = ty.is_span || name.to_lowercase().contains("span");
                    if var_is_span {
                        env.is_span.insert(name.clone());
                        env.span_sizes.insert(name.clone(), None);
                    } else if ty.array_dims > 0 {
                        env.is_array.insert(name.clone());
                        env.array_sizes.insert(name.clone(), None);
                    }

                    if let Some(init_expr) = init {
                        self.check_expr(init_expr, env);

                        match init_expr {
                            Expr::Null(_) => {
                                env.null_states
                                    .insert(name.clone(), NullState::DefinitelyNull);
                                env.guarded_non_null.remove(name);
                            }
                            Expr::NewObject { ty: obj_ty, args, .. } => {
                                if ty.name == "var" {
                                    env.var_types.insert(name.clone(), obj_ty.clone());
                                }
                                env.null_states
                                    .insert(name.clone(), NullState::DefinitelyNonNull);
                                env.guarded_non_null.insert(name.clone());
                                if obj_ty.is_span || var_is_span {
                                    env.is_span.insert(name.clone());
                                    if args.len() == 1 {
                                        if let Some(src) = canonical_access_key(&args[0], env) {
                                            if let Some(sz) = collection_known_size(&src, env) {
                                                env.span_sizes.insert(name.clone(), Some(sz));
                                            }
                                            if let Some(liv) = env.length_intervals.get(&src).cloned() {
                                                env.length_intervals.insert(name.clone(), liv);
                                            }
                                        }
                                    } else if args.len() >= 3 {
                                        let len_iv = self.eval_expr_interval(&args[2], env);
                                        if len_iv.is_constant() && len_iv.min >= 0 {
                                            env.span_sizes
                                                .insert(name.clone(), Some(len_iv.min as usize));
                                        } else {
                                            record_collection_len_relation(name, &args[2], env);
                                        }
                                    }
                                }
                            }
                            Expr::NewArray {
                                element_ty: elem_ty,
                                dims,
                                initializer,
                                ..
                            } => {
                                if ty.name == "var" {
                                    env.var_types.insert(
                                        name.clone(),
                                        CSharpType {
                                            name: elem_ty.name.clone(),
                                            is_nullable: false,
                                            array_dims: dims.len().max(1),
                                            generic_args: elem_ty.generic_args.clone(),
                                            is_primitive: elem_ty.is_primitive,
                                            is_span: false,
                                        },
                                    );
                                }
                                env.null_states
                                    .insert(name.clone(), NullState::DefinitelyNonNull);
                                env.guarded_non_null.insert(name.clone());
                                if var_is_span {
                                    env.is_span.insert(name.clone());
                                } else {
                                    env.is_array.insert(name.clone());
                                }
                                if let Some(first_dim) = dims.first() {
                                    let dim_iv = self.eval_expr_interval(first_dim, env);
                                    if dim_iv.is_constant() && dim_iv.min >= 0 {
                                        let sz = dim_iv.min as usize;
                                        if var_is_span {
                                            env.span_sizes.insert(name.clone(), Some(sz));
                                        }
                                        env.array_sizes.insert(name.clone(), Some(sz));
                                    } else {
                                        record_collection_len_relation(name, first_dim, env);
                                    }
                                } else if let Some(inits) = initializer {
                                    let sz = inits.len();
                                    if var_is_span {
                                        env.span_sizes.insert(name.clone(), Some(sz));
                                    }
                                    env.array_sizes.insert(name.clone(), Some(sz));
                                }
                            }
                            Expr::MethodCall {
                                target: Some(t),
                                method,
                                args,
                                ..
                            } if method == "AsSpan" || method == "Slice" => {
                                env.null_states
                                    .insert(name.clone(), NullState::DefinitelyNonNull);
                                env.guarded_non_null.insert(name.clone());
                                env.is_span.insert(name.clone());
                                if method == "AsSpan" && args.is_empty() {
                                    if let Some(src) = canonical_access_key(t, env) {
                                        if let Some(sz) = collection_known_size(&src, env) {
                                            env.span_sizes.insert(name.clone(), Some(sz));
                                        } else {
                                            record_collection_len_alias(name, &src, env);
                                        }
                                    }
                                } else if args.len() >= 2 {
                                    let len_iv = self.eval_expr_interval(&args[1], env);
                                    if len_iv.is_constant() && len_iv.min >= 0 {
                                        env.span_sizes
                                            .insert(name.clone(), Some(len_iv.min as usize));
                                    } else {
                                        record_collection_len_relation(name, &args[1], env);
                                    }
                                }
                            }
                            Expr::MethodCall {
                                target,
                                method,
                                args,
                                ..
                            } => {
                                if let Some(summary) =
                                    self.resolve_method_summary(target, method, args.len(), env)
                                {
                                    if summary.non_zero_return {
                                        env.guarded_non_zero.insert(name.clone());
                                    }
                                }
                                let iv = self.eval_expr_interval(init_expr, env);
                                if iv.has_nontrivial_bound() || !ty.is_reference() || ty.name == "var" {
                                    set_var_interval(name, iv, env);
                                }
                                if cs_total_result_method(method) {
                                    env.null_states
                                        .insert(name.clone(), NullState::DefinitelyNonNull);
                                    env.guarded_non_null.insert(name.clone());
                                } else if ty.is_reference() && ty.name != "var" {
                                    if ty.is_nullable {
                                        env.null_states
                                            .insert(name.clone(), NullState::NullableAnnotated);
                                    } else {
                                        env.null_states.insert(name.clone(), NullState::Unknown);
                                    }
                                }
                            }
                            Expr::StringLit(..) => {
                                if ty.name == "var" {
                                    env.var_types.insert(
                                        name.clone(),
                                        CSharpType {
                                            name: "string".to_string(),
                                            is_nullable: false,
                                            array_dims: 0,
                                            generic_args: vec![],
                                            is_primitive: false,
                                            is_span: false,
                                        },
                                    );
                                }
                                env.null_states
                                    .insert(name.clone(), NullState::DefinitelyNonNull);
                                env.guarded_non_null.insert(name.clone());
                            }
                            Expr::NullCoalescing { rhs, .. } => {
                                if !matches!(**rhs, Expr::Null(_)) {
                                    env.null_states
                                        .insert(name.clone(), NullState::DefinitelyNonNull);
                                    env.guarded_non_null.insert(name.clone());
                                }
                            }
                            _ if get_length_target(init_expr, env).is_none()
                                && canonical_access_key(init_expr, env).is_some() =>
                            {
                                let other = canonical_access_key(init_expr, env).unwrap();
                                if ty.name == "var" {
                                    if let Some(ot) = env.var_types.get(&other).cloned() {
                                        env.var_types.insert(name.clone(), ot);
                                    } else if let Expr::MemberAccess {
                                        target: base,
                                        member,
                                        ..
                                    } = init_expr
                                    {
                                        if let Some(mt) = self.lookup_member_type(base, member, env)
                                        {
                                            env.var_types.insert(name.clone(), mt);
                                        }
                                    }
                                }
                                if env.guarded_non_null.contains(&other) {
                                    env.guarded_non_null.insert(name.clone());
                                    env.null_states
                                        .insert(name.clone(), NullState::DefinitelyNonNull);
                                } else if let Some(st) = env.null_states.get(&other).cloned() {
                                    env.null_states.insert(name.clone(), st);
                                } else if let Expr::MemberAccess {
                                    target: base,
                                    member,
                                    ..
                                } = init_expr
                                {
                                    if let Some(mt) = self.lookup_member_type(base, member, env) {
                                        if mt.is_nullable {
                                            env.null_states
                                                .insert(name.clone(), NullState::NullableAnnotated);
                                        }
                                    }
                                }
                                if env.is_array.contains(&other) {
                                    env.is_array.insert(name.clone());
                                }
                                if env.is_span.contains(&other) {
                                    env.is_span.insert(name.clone());
                                }
                                if let Some(sz) = env.array_sizes.get(&other).cloned() {
                                    env.array_sizes.insert(name.clone(), sz);
                                }
                                if let Some(sz) = env.span_sizes.get(&other).cloned() {
                                    env.span_sizes.insert(name.clone(), sz);
                                }
                                if let Some(liv) = env.length_intervals.get(&other).cloned() {
                                    env.length_intervals.insert(name.clone(), liv);
                                }
                                if env.guarded_non_zero.contains(&other) {
                                    env.guarded_non_zero.insert(name.clone());
                                }
                                let iv = self.eval_expr_interval(init_expr, env);
                                set_var_interval(name, iv, env);
                            }
                            _ if cs_expr_never_null(init_expr) => {
                                env.null_states
                                    .insert(name.clone(), NullState::DefinitelyNonNull);
                                env.guarded_non_null.insert(name.clone());
                                let iv = self.eval_expr_interval(init_expr, env);
                                if iv.has_nontrivial_bound() {
                                    set_var_interval(name, iv, env);
                                }
                            }
                            _ => {
                                if ty.is_reference() && ty.name != "var" {
                                    if ty.is_nullable {
                                        env.null_states
                                            .insert(name.clone(), NullState::NullableAnnotated);
                                    } else {
                                        env.null_states.insert(name.clone(), NullState::Unknown);
                                    }
                                } else {
                                    let iv = self.eval_expr_interval(init_expr, env);
                                    set_var_interval(name, iv, env);
                                }
                            }
                        }

                        // Record symbolic equality if initializer uses bitwise operators
                        let mut bw_vars = HashMap::new();
                        let mut bw_cols = Vec::new();
                        if let Some(rhs_vir) =
                            cs_int_expr_to_vir(init_expr, &mut bw_vars, &mut bw_cols, env)
                        {
                            if vir_uses_bitwise(&rhs_vir)
                                && !bw_vars.values().any(|v| v == name)
                            {
                                let mut orig_vars: Vec<String> =
                                    bw_vars.values().cloned().collect();
                                orig_vars.push(name.clone());
                                orig_vars.sort();
                                orig_vars.dedup();
                                let eq_vir = VirExpr::Binary(
                                    VirBinaryOp::Eq,
                                    Box::new(VirExpr::Var(smt_safe_ident(name))),
                                    Box::new(rhs_vir),
                                );
                                env.path_assumptions.push((eq_vir, orig_vars, true));
                            }
                        }
                    } else if ty.is_nullable {
                        env.null_states
                            .insert(name.clone(), NullState::NullableAnnotated);
                    } else if ty.is_reference() {
                        env.null_states.insert(name.clone(), NullState::Unknown);
                    } else if !var_is_span {
                        env.intervals.insert(name.clone(), Interval::unknown());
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
                self.check_expr(cond, env);

                let mut then_env = env.clone();
                self.extract_guards(cond, true, &mut then_env, 0);
                let then_terminates = self.verify_stmt(then_branch, &mut then_env);

                let mut else_terminates = false;
                let mut else_env = env.clone();
                self.extract_guards(cond, false, &mut else_env, 0);
                if let Some(eb) = else_branch {
                    else_terminates = self.verify_stmt(eb, &mut else_env);
                }

                if then_terminates && !else_terminates {
                    *env = else_env;
                } else if !then_terminates && else_terminates {
                    *env = then_env;
                } else if !then_terminates && !else_terminates {
                    let mut modified = collect_modified_vars_stmt(then_branch, env);
                    if let Some(eb) = else_branch {
                        for (v, kind) in collect_modified_vars_stmt(eb, env) {
                            modified.entry(v).or_insert(kind);
                        }
                    }
                    for v in modified.keys() {
                        invalidate_numeric_var(v, env);
                        let t_iv = then_env
                            .intervals
                            .get(v)
                            .cloned()
                            .unwrap_or_else(Interval::unknown);
                        let e_iv = else_env
                            .intervals
                            .get(v)
                            .cloned()
                            .unwrap_or_else(Interval::unknown);
                        set_var_interval(v, t_iv.union(&e_iv), env);
                    }

                    // Join nullability states across both non-terminating branches
                    let mut null_keys: HashSet<String> = modified.keys().cloned().collect();
                    null_keys.extend(then_env.null_states.keys().cloned());
                    null_keys.extend(else_env.null_states.keys().cloned());
                    null_keys.extend(then_env.guarded_non_null.iter().cloned());
                    null_keys.extend(else_env.guarded_non_null.iter().cloned());
                    for k in null_keys {
                        let t_non_null = then_env.guarded_non_null.contains(&k)
                            || matches!(
                                then_env.null_states.get(&k),
                                Some(NullState::DefinitelyNonNull)
                            );
                        let e_non_null = else_env.guarded_non_null.contains(&k)
                            || matches!(
                                else_env.null_states.get(&k),
                                Some(NullState::DefinitelyNonNull)
                            );
                        if t_non_null && e_non_null {
                            env.guarded_non_null.insert(k.clone());
                            env.null_states.insert(k, NullState::DefinitelyNonNull);
                        } else if modified.contains_key(&k) {
                            env.guarded_non_null.remove(&k);
                            let t_st = then_env
                                .null_states
                                .get(&k)
                                .copied()
                                .unwrap_or(NullState::Unknown);
                            let e_st = else_env
                                .null_states
                                .get(&k)
                                .copied()
                                .unwrap_or(NullState::Unknown);
                            let joined = if t_st == NullState::DefinitelyNull
                                && e_st == NullState::DefinitelyNull
                            {
                                NullState::DefinitelyNull
                            } else if t_st == NullState::DefinitelyNull
                                || e_st == NullState::DefinitelyNull
                                || t_st == NullState::NullableAnnotated
                                || e_st == NullState::NullableAnnotated
                            {
                                NullState::NullableAnnotated
                            } else {
                                NullState::Unknown
                            };
                            env.null_states.insert(k, joined);
                        }
                    }
                }

                then_terminates && else_terminates
            }

            Stmt::While { cond, body, .. } => {
                let modified = collect_modified_vars_stmt(body, env);
                let mut loop_env = env.clone();
                widen_modified_vars(&modified, &mut loop_env);
                self.check_expr(cond, &mut loop_env);
                extract_loop_bounds(cond, &mut loop_env);
                self.extract_guards(cond, true, &mut loop_env, 0);
                self.verify_stmt(body, &mut loop_env);
                widen_after_loop(&modified, &loop_env, env);
                if !stmt_has_break(body) {
                    self.extract_guards(cond, false, env, 0);
                }
                false
            }

            Stmt::DoWhile { body, cond, .. } => {
                let modified = collect_modified_vars_stmt(body, env);
                let mut loop_env = env.clone();
                widen_modified_vars(&modified, &mut loop_env);
                self.verify_stmt(body, &mut loop_env);
                self.check_expr(cond, &mut loop_env);
                widen_after_loop(&modified, &loop_env, env);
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
                let mut init_locals = HashSet::new();
                if let Some(inits) = init {
                    for s in inits {
                        if let Stmt::VarDecl { vars, .. } = s {
                            for (name, _) in vars {
                                init_locals.insert(name.clone());
                            }
                        }
                        self.verify_stmt(s, &mut for_env);
                    }
                }

                let mut modified = collect_modified_vars_stmt(body, &for_env);
                if let Some(updates) = update {
                    for u in updates {
                        collect_modified_vars_expr(u, &for_env, &mut modified);
                    }
                }
                widen_modified_vars(&modified, &mut for_env);

                if let Some(ref c) = cond {
                    self.check_expr(c, &mut for_env);
                    extract_loop_bounds(c, &mut for_env);
                    self.extract_guards(c, true, &mut for_env, 0);
                }

                if let Some(ref c) = cond {
                    // `for (var i = 0; i != arr.Length; i++)` — with a non-negative
                    // constant start and a unit step `i != len` keeps `i < len`. Recorded
                    // after the widening above, which drops facts about the stepped index.
                    apply_neq_loop_bound(init, c, update, body, &mut for_env);
                }

                self.verify_stmt(body, &mut for_env);

                if let Some(updates) = update {
                    for u in updates {
                        self.check_expr(u, &mut for_env);
                    }
                }

                modified.retain(|k, _| !init_locals.contains(k));
                widen_after_loop(&modified, &for_env, env);
                if let Some(ref c) = cond {
                    if !stmt_has_break(body) {
                        self.extract_guards(c, false, env, 0);
                    }
                }
                false
            }

            Stmt::ForEach {
                var_name,
                var_ty,
                iterable,
                body,
                loc,
            } => {
                self.check_null_obligation(iterable, *loc, env);
                self.check_expr(iterable, env);

                let mut body_env = env.clone();
                body_env.local_vars.insert(var_name.clone());
                body_env.var_types.insert(var_name.clone(), var_ty.clone());
                if var_ty.is_reference() {
                    body_env
                        .null_states
                        .insert(var_name.clone(), NullState::DefinitelyNonNull);
                    body_env.guarded_non_null.insert(var_name.clone());
                }
                self.verify_stmt(body, &mut body_env);
                false
            }

            Stmt::Switch {
                selector, cases, ..
            } => {
                self.check_expr(selector, env);
                for c in cases {
                    for l in &c.labels {
                        self.check_expr(l, env);
                    }
                    let mut case_env = env.clone();
                    for s in &c.stmts {
                        self.verify_stmt(s, &mut case_env);
                    }
                }
                false
            }

            Stmt::Return(opt_expr, _) => {
                if let Some(e) = opt_expr {
                    self.check_expr(e, env);
                }
                true
            }

            Stmt::Throw(e, _) => {
                self.check_expr(e, env);
                true
            }

            Stmt::Try {
                body,
                catches,
                finally_body,
                ..
            } => {
                let mut try_env = env.clone();
                self.verify_block(body, &mut try_env);

                for c in catches {
                    let mut catch_env = env.clone();
                    if let Some(ref p) = c.param_name {
                        catch_env
                            .null_states
                            .insert(p.clone(), NullState::DefinitelyNonNull);
                        catch_env.guarded_non_null.insert(p.clone());
                    }
                    self.verify_block(&c.body, &mut catch_env);
                }

                if let Some(fin) = finally_body {
                    self.verify_block(fin, env);
                }
                false
            }

            Stmt::Using {
                init, expr, body, ..
            } => {
                let mut using_env = env.clone();
                if let Some(i) = init {
                    self.verify_stmt(i, &mut using_env);
                }
                if let Some(e) = expr {
                    self.check_expr(e, &mut using_env);
                }
                self.verify_stmt(body, &mut using_env);
                false
            }

            Stmt::Lock {
                lock_expr, body, ..
            } => {
                self.check_null_obligation(lock_expr, lock_expr.loc(), env);
                self.check_expr(lock_expr, env);
                self.verify_block(body, env);
                false
            }

            Stmt::LocalFunction(m) => {
                self.verify_method(m, env);
                false
            }

            Stmt::Break(_) | Stmt::Continue(_) | Stmt::Empty(_) => false,
        }
    }

    // ─── EXPRESSION CHECKING & OBLIGATION DISPATCH ───────────────────────────

    pub fn lookup_member_type(
        &self,
        base: &Expr,
        member: &str,
        env: &Env,
    ) -> Option<CSharpType> {
        let recv_ty = match base {
            Expr::This(_) => self.current_type.clone(),
            Expr::Ident(name, _)
                if env.known_classes.contains(name)
                    && !env.local_vars.contains(name)
                    && !env.class_members.contains(name) =>
            {
                Some(name.clone())
            }
            _ => {
                if let Some(key) = canonical_access_key(base, env) {
                    if let Some(ty) = env.var_types.get(&key) {
                        Some(ty.name.clone())
                    } else if let Expr::MemberAccess {
                        target: inner_base,
                        member: inner_member,
                        ..
                    } = base
                    {
                        self.lookup_member_type(inner_base, inner_member, env)
                            .map(|t| t.name)
                    } else {
                        None
                    }
                } else {
                    None
                }
            }
        }?;
        self.member_types
            .get(&(recv_ty, member.to_string()))
            .cloned()
    }

    fn check_expr_as_null_guard_target(&mut self, expr: &Expr, env: &mut Env) {
        if let Expr::MemberAccess {
            target,
            is_null_conditional,
            loc,
            ..
        } = expr
        {
            if !*is_null_conditional {
                let is_def_null = canonical_access_key(target, env)
                    .and_then(|k| env.null_states.get(&k).copied())
                    == Some(NullState::DefinitelyNull);
                if is_def_null {
                    self.check_null_obligation(target, *loc, env);
                } else {
                    self.obligations_total += 1;
                    self.obligations_proved_safe += 1;
                }
            } else {
                self.obligations_total += 1;
                self.obligations_proved_safe += 1;
            }
            self.check_expr_as_null_guard_target(target, env);
        } else {
            self.check_expr(expr, env);
        }
    }

    pub fn check_expr(&mut self, expr: &Expr, env: &mut Env) {
        match expr {
            Expr::Null(_)
            | Expr::Bool(_, _)
            | Expr::Int(_, _)
            | Expr::Float(_, _)
            | Expr::StringLit(_, _)
            | Expr::CharLit(_, _)
            | Expr::This(_)
            | Expr::Base(_)
            | Expr::Default(_, _)
            | Expr::Ident(_, _) => {}

            Expr::MemberAccess {
                target,
                member: _,
                is_null_conditional,
                loc,
            } => {
                if !*is_null_conditional {
                    self.check_null_obligation(target, *loc, env);
                } else {
                    self.obligations_total += 1;
                    self.obligations_proved_safe += 1;
                }
                self.check_expr(target, env);
            }

            Expr::MethodCall {
                target,
                method,
                args,
                is_null_conditional,
                loc,
            } => {
                let is_null_guard_call = matches!(
                    method.as_str(),
                    "ThrowIfNull"
                        | "ThrowIfNullOrEmpty"
                        | "ThrowIfNullOrWhiteSpace"
                        | "IsNullOrEmpty"
                        | "IsNullOrWhiteSpace"
                ) && target
                    .as_ref()
                    .map_or(false, |t| is_null_helper_class(t));

                if let Some(t) = target {
                    // Check if Target is Span and method is Slice
                    let is_span_target = canonical_access_key(t, env).map_or(false, |k| {
                        env.is_span.contains(&k) || k.to_lowercase().contains("span")
                    });

                    if is_span_target && method == "Slice" {
                        self.check_span_slice_obligation(t, args, *loc, env);
                    } else if !*is_null_conditional {
                        self.check_null_obligation(t, *loc, env);
                    } else {
                        self.obligations_total += 1;
                        self.obligations_proved_safe += 1;
                    }

                    self.check_expr(t, env);
                }

                for (idx, arg) in args.iter().enumerate() {
                    if idx == 0 && is_null_guard_call {
                        self.check_expr_as_null_guard_target(arg, env);
                    } else {
                        self.check_expr(arg, env);
                    }
                }

                // ArgumentNullException.ThrowIfNull(x) / ArgumentException.ThrowIfNullOrEmpty(x)
                if let Some(t) = target {
                    if is_throw_if_null_target(t, method) {
                        if let Some(first_arg) = args.first() {
                            for key in expr_null_check_keys(first_arg, env) {
                                env.guarded_non_null.insert(key.clone());
                                env.null_states
                                    .insert(key, NullState::DefinitelyNonNull);
                            }
                            if method == "ThrowIfNullOrEmpty"
                                || method == "ThrowIfNullOrWhiteSpace"
                            {
                                if let Some(key) = canonical_access_key(first_arg, env) {
                                    refine_len_min(&key, 1, env);
                                }
                            }
                        }
                    }
                }
            }

            Expr::ElementAccess {
                target,
                index,
                is_null_conditional,
                loc,
            } => {
                if !*is_null_conditional {
                    self.check_null_obligation(target, *loc, env);
                } else {
                    self.obligations_total += 1;
                    self.obligations_proved_safe += 1;
                }

                // Check if target is Span or Array
                let is_span = canonical_access_key(target, env).map_or(false, |k| {
                    env.is_span.contains(&k) || k.to_lowercase().contains("span")
                });

                if is_span {
                    self.check_span_index_obligation(target, index, *loc, env);
                } else {
                    self.check_array_oob_obligation(target, index, *loc, env);
                }

                self.check_expr(target, env);
                self.check_expr(index, env);
            }

            Expr::NewObject { args, .. } => {
                for arg in args {
                    self.check_expr(arg, env);
                }
            }

            Expr::NewArray {
                dims, initializer, ..
            } => {
                for dim in dims {
                    self.check_expr(dim, env);
                }
                if let Some(inits) = initializer {
                    for init in inits {
                        self.check_expr(init, env);
                    }
                }
            }

            Expr::Cast {
                target_ty,
                expr: inner,
                loc,
            } => {
                self.check_expr(inner, env);
                self.check_cast_obligation(inner, target_ty, *loc, env);
            }

            Expr::IsPattern {
                expr: inner,
                pattern_ty,
                pattern_var,
                is_negated,
                ..
            } => {
                if pattern_ty.name == "null" {
                    self.check_expr_as_null_guard_target(inner, env);
                } else {
                    self.check_expr(inner, env);
                }
                if !*is_negated && pattern_ty.name != "null" {
                    if let Some(id) = canonical_access_key(inner, env) {
                        env.is_guards.insert((id, pattern_ty.name.clone()));
                    }
                }
                if let Some(ref pv) = pattern_var {
                    env.local_vars.insert(pv.clone());
                    env.guarded_non_null.insert(pv.clone());
                    env.null_states
                        .insert(pv.clone(), NullState::DefinitelyNonNull);
                    env.var_types.insert(pv.clone(), pattern_ty.clone());
                }
            }

            Expr::AsCast {
                expr: inner,
                target_ty,
                ..
            } => {
                self.check_expr(inner, env);
                if let Some(id) = canonical_access_key(inner, env) {
                    env.as_guards.insert((id, target_ty.name.clone()));
                }
            }

            Expr::NullCoalescing { lhs, rhs, .. } => {
                self.check_expr(lhs, env);
                self.check_expr(rhs, env);
            }

            Expr::Unary {
                op, expr: inner, ..
            } => {
                self.check_expr(inner, env);
                let delta = match op {
                    UnaryOp::PreInc | UnaryOp::PostInc => Some(1i64),
                    UnaryOp::PreDec | UnaryOp::PostDec => Some(-1i64),
                    _ => None,
                };
                if let (Some(d), Some(name)) = (delta, canonical_access_key(inner, env)) {
                    let cur = env
                        .intervals
                        .get(&name)
                        .cloned()
                        .unwrap_or_else(Interval::unknown);
                    let next = cur.add(&Interval::point(d));
                    invalidate_numeric_var(&name, env);
                    set_var_interval(&name, next, env);
                }
            }

            Expr::Binary {
                op,
                left,
                right,
                loc,
            } => {
                if *op == BinaryOp::Div || *op == BinaryOp::Rem {
                    self.check_div_by_zero_obligation(right, *loc, env);
                }

                if *op == BinaryOp::And {
                    self.check_expr(left, env);
                    let mut right_env = env.clone();
                    self.extract_guards(left, true, &mut right_env, 0);
                    self.check_expr(right, &mut right_env);
                } else if *op == BinaryOp::Or {
                    self.check_expr(left, env);
                    let mut right_env = env.clone();
                    self.extract_guards(left, false, &mut right_env, 0);
                    self.check_expr(right, &mut right_env);
                } else if (*op == BinaryOp::Eq || *op == BinaryOp::Ne)
                    && (matches!(**left, Expr::Null(_)) || matches!(**right, Expr::Null(_)))
                {
                    self.check_expr_as_null_guard_target(left, env);
                    self.check_expr_as_null_guard_target(right, env);
                } else {
                    self.check_expr(left, env);
                    self.check_expr(right, env);
                }
            }

            Expr::Ternary {
                cond,
                then_expr,
                else_expr,
                ..
            } => {
                self.check_expr(cond, env);
                let mut then_env = env.clone();
                self.extract_guards(cond, true, &mut then_env, 0);
                self.check_expr(then_expr, &mut then_env);

                let mut else_env = env.clone();
                self.extract_guards(cond, false, &mut else_env, 0);
                self.check_expr(else_expr, &mut else_env);
            }

            Expr::Assign {
                op,
                target,
                value,
                loc,
            } => {
                if *op == AssignOp::DivAssign || *op == AssignOp::RemAssign {
                    self.check_div_by_zero_obligation(value, *loc, env);
                }
                self.check_expr(target, env);
                self.check_expr(value, env);

                if let Some(name) = canonical_access_key(target, env) {
                    let rhs_iv = self.eval_expr_interval(value, env);
                    match op {
                        AssignOp::Assign => {
                            if !name.contains('.') {
                                invalidate_member_prefix(&name, env);
                            }
                            invalidate_numeric_var(&name, env);
                            env.array_sizes.remove(&name);
                            env.span_sizes.remove(&name);
                            env.length_intervals.remove(&name);
                            env.guarded_non_zero.remove(&name);
                            let name_is_span = env.is_span.contains(&name)
                                || env.var_types.get(&name).map_or(false, |t| t.is_span);
                            match &**value {
                                Expr::Null(_) => {
                                    env.null_states
                                        .insert(name.clone(), NullState::DefinitelyNull);
                                    env.guarded_non_null.remove(&name);
                                }
                                Expr::NewObject { ty: obj_ty, args, .. } => {
                                    env.null_states
                                        .insert(name.clone(), NullState::DefinitelyNonNull);
                                    env.guarded_non_null.insert(name.clone());
                                    if obj_ty.is_span || name_is_span {
                                        env.is_span.insert(name.clone());
                                        if args.len() == 1 {
                                            if let Some(src) = canonical_access_key(&args[0], env) {
                                                if let Some(sz) = collection_known_size(&src, env) {
                                                    env.span_sizes.insert(name.clone(), Some(sz));
                                                }
                                            }
                                        } else if args.len() >= 3 {
                                            let len_iv = self.eval_expr_interval(&args[2], env);
                                            if len_iv.is_constant() && len_iv.min >= 0 {
                                                env.span_sizes.insert(
                                                    name.clone(),
                                                    Some(len_iv.min as usize),
                                                );
                                            } else {
                                                record_collection_len_relation(&name, &args[2], env);
                                            }
                                        }
                                    }
                                }
                                Expr::NewArray {
                                    dims, initializer, ..
                                } => {
                                    env.null_states
                                        .insert(name.clone(), NullState::DefinitelyNonNull);
                                    env.guarded_non_null.insert(name.clone());
                                    if !name_is_span {
                                        env.is_array.insert(name.clone());
                                    }
                                    if let Some(first_dim) = dims.first() {
                                        let dim_iv = self.eval_expr_interval(first_dim, env);
                                        if dim_iv.is_constant() && dim_iv.min >= 0 {
                                            let sz = dim_iv.min as usize;
                                            if name_is_span {
                                                env.span_sizes.insert(name.clone(), Some(sz));
                                            }
                                            env.array_sizes.insert(name.clone(), Some(sz));
                                        } else {
                                            record_collection_len_relation(&name, first_dim, env);
                                        }
                                    } else if let Some(inits) = initializer {
                                        let sz = inits.len();
                                        if name_is_span {
                                            env.span_sizes.insert(name.clone(), Some(sz));
                                        }
                                        env.array_sizes.insert(name.clone(), Some(sz));
                                    }
                                }
                                Expr::MethodCall {
                                    target: Some(t),
                                    method,
                                    args,
                                    ..
                                } if method == "AsSpan" || method == "Slice" => {
                                    env.null_states
                                        .insert(name.clone(), NullState::DefinitelyNonNull);
                                    env.guarded_non_null.insert(name.clone());
                                    env.is_span.insert(name.clone());
                                    if method == "AsSpan" && args.is_empty() {
                                        if let Some(src) = canonical_access_key(t, env) {
                                            if let Some(sz) = collection_known_size(&src, env) {
                                                env.span_sizes.insert(name.clone(), Some(sz));
                                            } else {
                                                record_collection_len_alias(&name, &src, env);
                                            }
                                        }
                                    } else if args.len() >= 2 {
                                        let len_iv = self.eval_expr_interval(&args[1], env);
                                        if len_iv.is_constant() && len_iv.min >= 0 {
                                            env.span_sizes
                                                .insert(name.clone(), Some(len_iv.min as usize));
                                        } else {
                                            record_collection_len_relation(&name, &args[1], env);
                                        }
                                    }
                                }
                                Expr::MethodCall {
                                    target: call_target,
                                    method,
                                    args,
                                    ..
                                } => {
                                    if let Some(summary) = self.resolve_method_summary(
                                        call_target,
                                        method,
                                        args.len(),
                                        env,
                                    ) {
                                        if summary.non_zero_return {
                                            env.guarded_non_zero.insert(name.clone());
                                        }
                                    }
                                    if cs_total_result_method(method) {
                                        env.null_states
                                            .insert(name.clone(), NullState::DefinitelyNonNull);
                                        env.guarded_non_null.insert(name.clone());
                                    } else if env
                                        .var_types
                                        .get(&name)
                                        .map_or(true, |t| t.is_reference())
                                    {
                                        // Reassigned from a call we cannot model: earlier
                                        // non-null facts about this variable no longer hold.
                                        env.null_states
                                            .insert(name.clone(), NullState::Unknown);
                                        env.guarded_non_null.remove(&name);
                                    }
                                    set_var_interval(&name, rhs_iv, env);
                                }
                                Expr::StringLit(..) => {
                                    env.null_states
                                        .insert(name.clone(), NullState::DefinitelyNonNull);
                                    env.guarded_non_null.insert(name.clone());
                                }
                                Expr::NullCoalescing { rhs, .. } => {
                                    if !matches!(**rhs, Expr::Null(_)) {
                                        env.null_states
                                            .insert(name.clone(), NullState::DefinitelyNonNull);
                                        env.guarded_non_null.insert(name.clone());
                                    }
                                    set_var_interval(&name, rhs_iv, env);
                                }
                                _ if get_length_target(value, env).is_none()
                                    && canonical_access_key(value, env).is_some() =>
                                {
                                    let other = canonical_access_key(value, env).unwrap();
                                    if env.guarded_non_null.contains(&other) {
                                        env.guarded_non_null.insert(name.clone());
                                        env.null_states
                                            .insert(name.clone(), NullState::DefinitelyNonNull);
                                    } else if let Some(st) = env.null_states.get(&other).cloned() {
                                        if st != NullState::DefinitelyNonNull {
                                            env.guarded_non_null.remove(&name);
                                        }
                                        env.null_states.insert(name.clone(), st);
                                    }
                                    if let Some(sz) = env.array_sizes.get(&other).cloned() {
                                        env.array_sizes.insert(name.clone(), sz);
                                    }
                                    if let Some(sz) = env.span_sizes.get(&other).cloned() {
                                        env.span_sizes.insert(name.clone(), sz);
                                    }
                                    if let Some(liv) = env.length_intervals.get(&other).cloned() {
                                        env.length_intervals.insert(name.clone(), liv);
                                    }
                                    if env.guarded_non_zero.contains(&other) {
                                        env.guarded_non_zero.insert(name.clone());
                                    }
                                    set_var_interval(&name, rhs_iv, env);
                                }
                                _ if cs_expr_never_null(value) => {
                                    env.null_states
                                        .insert(name.clone(), NullState::DefinitelyNonNull);
                                    env.guarded_non_null.insert(name.clone());
                                    set_var_interval(&name, rhs_iv, env);
                                }
                                _ => {
                                    set_var_interval(&name, rhs_iv, env);
                                }
                            }

                            let mut bw_vars = HashMap::new();
                            let mut bw_cols = Vec::new();
                            if let Some(rhs_vir) =
                                cs_int_expr_to_vir(value, &mut bw_vars, &mut bw_cols, env)
                            {
                                if vir_uses_bitwise(&rhs_vir)
                                    && !bw_vars.values().any(|v| v == &name)
                                {
                                    let mut orig_vars: Vec<String> =
                                        bw_vars.values().cloned().collect();
                                    orig_vars.push(name.clone());
                                    orig_vars.sort();
                                    orig_vars.dedup();
                                    let eq_vir = VirExpr::Binary(
                                        VirBinaryOp::Eq,
                                        Box::new(VirExpr::Var(smt_safe_ident(&name))),
                                        Box::new(rhs_vir),
                                    );
                                    env.path_assumptions.push((eq_vir, orig_vars, true));
                                }
                            }
                        }
                        AssignOp::AddAssign => {
                            let cur = env
                                .intervals
                                .get(&name)
                                .cloned()
                                .unwrap_or_else(Interval::unknown);
                            let next = cur.add(&rhs_iv);
                            invalidate_numeric_var(&name, env);
                            set_var_interval(&name, next, env);
                        }
                        AssignOp::SubAssign => {
                            let cur = env
                                .intervals
                                .get(&name)
                                .cloned()
                                .unwrap_or_else(Interval::unknown);
                            let next = cur.sub(&rhs_iv);
                            invalidate_numeric_var(&name, env);
                            set_var_interval(&name, next, env);
                        }
                        AssignOp::MulAssign => {
                            let cur = env
                                .intervals
                                .get(&name)
                                .cloned()
                                .unwrap_or_else(Interval::unknown);
                            let next = cur.mul(&rhs_iv);
                            invalidate_numeric_var(&name, env);
                            set_var_interval(&name, next, env);
                        }
                        AssignOp::BitAndAssign
                        | AssignOp::BitOrAssign
                        | AssignOp::BitXorAssign
                        | AssignOp::ShlAssign
                        | AssignOp::ShrAssign => {
                            let cur = env
                                .intervals
                                .get(&name)
                                .cloned()
                                .unwrap_or_else(Interval::unknown);
                            let bw_op = match op {
                                AssignOp::BitAndAssign => BinaryOp::BitAnd,
                                AssignOp::BitOrAssign => BinaryOp::BitOr,
                                AssignOp::BitXorAssign => BinaryOp::BitXor,
                                AssignOp::ShlAssign => BinaryOp::Shl,
                                _ => BinaryOp::Shr,
                            };
                            let next = eval_bitwise_interval(bw_op, &cur, &rhs_iv);
                            invalidate_numeric_var(&name, env);
                            set_var_interval(&name, next, env);
                        }
                        AssignOp::NullCoalescingAssign => {
                            if !matches!(**value, Expr::Null(_)) {
                                env.null_states
                                    .insert(name.clone(), NullState::DefinitelyNonNull);
                                env.guarded_non_null.insert(name.clone());
                            }
                        }
                        _ => {
                            invalidate_numeric_var(&name, env);
                            set_var_interval(&name, Interval::unknown(), env);
                        }
                    }
                }
            }

            Expr::Lambda {
                body_expr,
                body_block,
                ..
            } => {
                if let Some(be) = body_expr {
                    self.check_expr(be, env);
                }
                if let Some(bb) = body_block {
                    self.verify_block(bb, env);
                }
            }

            Expr::Tuple(parts, _) => {
                for p in parts {
                    self.check_expr(p, env);
                }
            }

            Expr::Range { start, end, .. } => {
                if let Some(s) = start {
                    self.check_expr(s, env);
                }
                if let Some(e) = end {
                    self.check_expr(e, env);
                }
            }

            Expr::ThrowExpr(e, _) => {
                self.check_expr(e, env);
            }
        }
    }

    // ─── OBLIGATION 1: cs-null-reference ─────────────────────────────────────

    fn check_null_obligation(&mut self, target: &Expr, loc: SourceLoc, env: &Env) {
        match target {
            Expr::This(_) | Expr::Base(_) => {
                self.obligations_total += 1;
                self.obligations_proved_safe += 1;
            }
            Expr::StringLit(..) => {
                self.obligations_total += 1;
                self.obligations_proved_safe += 1;
            }
            Expr::NewObject { .. } | Expr::NewArray { .. } => {
                self.obligations_total += 1;
                self.obligations_proved_safe += 1;
            }
            Expr::NullCoalescing { rhs, .. } => {
                if !matches!(**rhs, Expr::Null(_)) {
                    self.obligations_total += 1;
                    self.obligations_proved_safe += 1;
                } else {
                    self.obligations_total += 1;
                    self.findings.push(Finding {
                        file: self.file_path.clone(),
                        line: loc.line,
                        class: "cs-null-reference".into(),
                        verdict: "possible-defect".into(),
                        message: "Potential null reference: null-coalescing fallback is null"
                            .into(),
                    });
                }
            }
            Expr::Unary {
                op: UnaryOp::NullForgiving,
                ..
            } => {
                self.obligations_total += 1;
                self.obligations_proved_safe += 1;
            }
            Expr::Ident(name, _) => {
                if cs_static_receiver(name, env) {
                    // Static access: a type name is never a null instance.
                    self.obligations_total += 1;
                    self.obligations_proved_safe += 1;
                    return;
                }

                let key = canonical_access_key(target, env).unwrap_or_else(|| name.clone());
                // A field referenced without `this.` inside a method: its state lives under
                // `this.<name>`. A local or parameter of the same name shadows the field, so
                // the fallback only applies when nothing declares that name.
                let member_key = if env.class_members.contains(name)
                    && !env.local_vars.contains(name)
                    && !env.var_types.contains_key(name)
                {
                    Some(format!("this.{name}"))
                } else {
                    None
                };
                self.obligations_total += 1;

                if env.guarded_non_null.contains(&key)
                    || env.guarded_non_null.contains(name)
                    || member_key
                        .as_ref()
                        .map_or(false, |mk| env.guarded_non_null.contains(mk))
                {
                    self.obligations_proved_safe += 1;
                    return;
                }

                let null_state = env
                    .null_states
                    .get(&key)
                    .or_else(|| env.null_states.get(name))
                    .or_else(|| {
                        member_key
                            .as_ref()
                            .and_then(|mk| env.null_states.get(mk))
                    })
                    .copied();
                match null_state {
                    Some(NullState::DefinitelyNonNull) => {
                        self.obligations_proved_safe += 1;
                    }
                    Some(NullState::DefinitelyNull) => {
                        self.findings.push(Finding {
                            file: self.file_path.clone(),
                            line: loc.line,
                            class: "cs-null-reference".into(),
                            verdict: "proved-defect".into(),
                            message: format!(
                                "Null reference dereference: '{name}' is definitely null"
                            ),
                        });
                    }
                    Some(NullState::NullableAnnotated) => {
                        self.findings.push(Finding {
                            file: self.file_path.clone(),
                            line: loc.line,
                            class: "cs-null-reference".into(),
                            verdict: "possible-defect".into(),
                            message: format!(
                                "Nullable reference dereference: '{name}' dereferenced without null check or null-coalescing"
                            ),
                        });
                    }
                    Some(NullState::Unknown) | None => {
                        let is_ref = env
                            .var_types
                            .get(&key)
                            .or_else(|| env.var_types.get(name))
                            .or_else(|| {
                                member_key
                                    .as_ref()
                                    .and_then(|mk| env.var_types.get(mk))
                            })
                            .map_or(true, |t| t.is_reference());
                        if is_ref {
                            self.findings.push(Finding {
                                file: self.file_path.clone(),
                                line: loc.line,
                                class: "cs-null-reference".into(),
                                verdict: "possible-defect".into(),
                                message: format!(
                                    "Null reference dereference: '{name}' dereferenced without preceding null check"
                                ),
                            });
                        } else {
                            self.obligations_proved_safe += 1;
                        }
                    }
                }
            }
            Expr::MemberAccess {
                target: base,
                member,
                is_null_conditional,
                ..
            } => {
                if *is_null_conditional {
                    self.obligations_total += 1;
                    self.obligations_proved_safe += 1;
                    return;
                }
                if let Expr::Ident(cls, _) = base.as_ref() {
                    if cs_static_receiver(cls, env) {
                        self.obligations_total += 1;
                        self.obligations_proved_safe += 1;
                        return;
                    }
                }

                self.obligations_total += 1;
                let Some(key) = canonical_access_key(target, env) else {
                    self.obligations_proved_safe += 1;
                    return;
                };

                if env.guarded_non_null.contains(&key) {
                    self.obligations_proved_safe += 1;
                    return;
                }

                let state = env.null_states.get(&key).copied().or_else(|| {
                    self.lookup_member_type(base, member, env).and_then(|mt| {
                        if mt.is_nullable {
                            Some(NullState::NullableAnnotated)
                        } else if mt.is_reference() {
                            Some(NullState::Unknown)
                        } else {
                            None
                        }
                    })
                });

                match state {
                    Some(NullState::DefinitelyNonNull) => {
                        self.obligations_proved_safe += 1;
                    }
                    Some(NullState::DefinitelyNull) => {
                        self.findings.push(Finding {
                            file: self.file_path.clone(),
                            line: loc.line,
                            class: "cs-null-reference".into(),
                            verdict: "proved-defect".into(),
                            message: format!(
                                "Null reference dereference: '{key}' is definitely null"
                            ),
                        });
                    }
                    Some(NullState::NullableAnnotated) => {
                        self.findings.push(Finding {
                            file: self.file_path.clone(),
                            line: loc.line,
                            class: "cs-null-reference".into(),
                            verdict: "possible-defect".into(),
                            message: format!(
                                "Nullable reference dereference: '{key}' dereferenced without null check or null-coalescing"
                            ),
                        });
                    }
                    Some(NullState::Unknown) => {
                        let is_ref = env
                            .var_types
                            .get(&key)
                            .cloned()
                            .or_else(|| self.lookup_member_type(base, member, env))
                            .map_or(false, |t| t.is_reference());
                        if is_ref {
                            self.findings.push(Finding {
                                file: self.file_path.clone(),
                                line: loc.line,
                                class: "cs-null-reference".into(),
                                verdict: "possible-defect".into(),
                                message: format!(
                                    "Null reference dereference: '{key}' dereferenced without preceding null check"
                                ),
                            });
                        } else {
                            self.obligations_proved_safe += 1;
                        }
                    }
                    None => {
                        self.obligations_proved_safe += 1;
                    }
                }
            }
            _ => {
                self.obligations_total += 1;
                self.obligations_proved_safe += 1;
            }
        }
    }

    // ─── OBLIGATION 2: cs-index-out-of-range ─────────────────────────────────

    fn check_array_oob_obligation(
        &mut self,
        target: &Expr,
        index: &Expr,
        loc: SourceLoc,
        env: &Env,
    ) {
        let arr_opt = canonical_access_key(target, env);
        let arr_name = arr_opt.as_deref().unwrap_or("array").to_string();

        self.obligations_total += 1;

        // A `byte` value lies in `0..=255`, so it indexes any array of at least 256
        // elements. `sbyte` is signed and `ushort` reaches 65535 — neither is covered, and
        // arithmetic on bytes is only trusted for the bit operators, which keep the range.
        if expr_in_byte_range(index, env) {
            if let Some(sz) = collection_known_size(&arr_name, env) {
                if sz >= 256 {
                    self.obligations_proved_safe += 1;
                    return;
                }
            }
        }

        // An established loop bound (`for (var i = 0; i < arr.Length; i++)`,
        // `i != arr.Length`) or an explicit `0 <= i < arr.Length` guard settles the
        // obligation before the solver runs: the solver does not know the loop condition
        // and would otherwise report an index the loop can never take.
        if let Some(idx_name) = canonical_access_key(index, env) {
            // `loop_bounds` is only recorded together with a proven `i >= 0`; a bare
            // `guarded_bounds` entry is not enough (`i >= -1 && i < arr.Length` keeps the
            // lower bound open), so it needs its own non-negativity fact.
            let non_neg = env.guarded_non_neg.contains(&idx_name)
                || env
                    .intervals
                    .get(&idx_name)
                    .map_or(false, |iv| iv.min >= 0);
            if env.loop_bounds.get(&idx_name) == Some(&arr_name)
                || (non_neg
                    && env
                        .guarded_bounds
                        .contains(&(idx_name.clone(), arr_name.clone())))
            {
                self.obligations_proved_safe += 1;
                return;
            }
        }

        if let Some(c) = eval_const_int(index) {
            if c < 0 {
                self.findings.push(Finding {
                    file: self.file_path.clone(),
                    line: loc.line,
                    class: "cs-index-out-of-range".into(),
                    verdict: "proved-defect".into(),
                    message: format!("Array index '{c}' is negative"),
                });
                return;
            }

            if let Some(sz) = collection_known_size(&arr_name, env) {
                if (c as usize) < sz {
                    self.obligations_proved_safe += 1;
                } else {
                    self.findings.push(Finding {
                        file: self.file_path.clone(),
                        line: loc.line,
                        class: "cs-index-out-of-range".into(),
                        verdict: "proved-defect".into(),
                        message: format!(
                            "Array index '{c}' exceeds known array size {sz}"
                        ),
                    });
                }
                return;
            }

            if let Some(ref name) = arr_opt {
                let idx_vir = VirExpr::ConstInt(c as i128, 64);
                let len_expr = VirExpr::Var(len_smt_var(name));
                let violation = VirExpr::Binary(
                    VirBinaryOp::Or,
                    Box::new(VirExpr::Binary(
                        VirBinaryOp::Lt,
                        Box::new(idx_vir.clone()),
                        Box::new(VirExpr::ConstInt(0, 64)),
                    )),
                    Box::new(VirExpr::Binary(
                        VirBinaryOp::Ge,
                        Box::new(idx_vir),
                        Box::new(len_expr),
                    )),
                );
                let empty_vars = HashMap::new();
                let cols = vec![name.clone()];
                if let Some((verdict, display_map)) =
                    self.verify_with_vir_smt(&empty_vars, &cols, &violation, env)
                {
                    match verdict {
                        SolverVerdict::Pass => {
                            self.obligations_proved_safe += 1;
                            return;
                        }
                        SolverVerdict::Fail { model } => {
                            let witness = format_z3_witness(&model, &display_map);
                            self.findings.push(Finding {
                                file: self.file_path.clone(),
                                line: loc.line,
                                class: "cs-index-out-of-range".into(),
                                verdict: "proved-defect".into(),
                                message: format!(
                                    "Array index '{name}[{c}]' out of range [Z3 witness: {witness}]"
                                ),
                            });
                            return;
                        }
                        SolverVerdict::Warn { .. } => {}
                    }
                }
            }

            if env.guarded_bounds.contains(&("0".into(), arr_name.clone()))
                || env.guarded_bounds.contains(&(c.to_string(), arr_name.clone()))
            {
                self.obligations_proved_safe += 1;
            } else {
                self.findings.push(Finding {
                    file: self.file_path.clone(),
                    line: loc.line,
                    class: "cs-index-out-of-range".into(),
                    verdict: "possible-defect".into(),
                    message: format!(
                        "Array index '{arr_name}[{c}]' without check that {arr_name}.Length > {c}"
                    ),
                });
            }
            return;
        }

        let mut idx_vars = HashMap::new();
        let mut idx_cols = Vec::new();
        if let Some(idx_vir) = cs_int_expr_to_vir(index, &mut idx_vars, &mut idx_cols, env) {
            if let Some(ref name) = arr_opt {
                if !idx_cols.contains(name) {
                    idx_cols.push(name.clone());
                }
                let len_expr = VirExpr::Var(len_smt_var(name));
                let violation = VirExpr::Binary(
                    VirBinaryOp::Or,
                    Box::new(VirExpr::Binary(
                        VirBinaryOp::Lt,
                        Box::new(idx_vir.clone()),
                        Box::new(VirExpr::ConstInt(0, 64)),
                    )),
                    Box::new(VirExpr::Binary(
                        VirBinaryOp::Ge,
                        Box::new(idx_vir),
                        Box::new(len_expr),
                    )),
                );
                if let Some((verdict, display_map)) =
                    self.verify_with_vir_smt(&idx_vars, &idx_cols, &violation, env)
                {
                    match verdict {
                        SolverVerdict::Pass => {
                            self.obligations_proved_safe += 1;
                            return;
                        }
                        SolverVerdict::Fail { model } => {
                            let witness = format_z3_witness(&model, &display_map);
                            self.findings.push(Finding {
                                file: self.file_path.clone(),
                                line: loc.line,
                                class: "cs-index-out-of-range".into(),
                                verdict: "proved-defect".into(),
                                message: format!(
                                    "Array index out of range on '{name}' [Z3 witness: {witness}]"
                                ),
                            });
                            return;
                        }
                        SolverVerdict::Warn { .. } => {}
                    }
                }
            }
        }

        let idx_iv = self.eval_expr_interval(index, env);
        if idx_iv.max < 0 {
            self.findings.push(Finding {
                file: self.file_path.clone(),
                line: loc.line,
                class: "cs-index-out-of-range".into(),
                verdict: "proved-defect".into(),
                message: "Array index expression is always negative".into(),
            });
            return;
        }
        if let Some(sz) = collection_known_size(&arr_name, env) {
            if idx_iv.min >= (sz as i64) {
                self.findings.push(Finding {
                    file: self.file_path.clone(),
                    line: loc.line,
                    class: "cs-index-out-of-range".into(),
                    verdict: "proved-defect".into(),
                    message: format!(
                        "Array index minimum {} exceeds known array size {sz}",
                        idx_iv.min
                    ),
                });
                return;
            }
            if idx_iv.min >= 0 && idx_iv.max < (sz as i64) {
                self.obligations_proved_safe += 1;
                return;
            }
        }
        if let Some(liv) = env.length_intervals.get(&arr_name) {
            if idx_iv.min >= 0 && idx_iv.has_upper_bound() && idx_iv.max < liv.min {
                self.obligations_proved_safe += 1;
                return;
            }
        }

        if let Some(idx_name) = canonical_access_key(index, env) {
            if env.loop_bounds.get(&idx_name) == Some(&arr_name)
                || env
                    .guarded_bounds
                    .contains(&(idx_name.clone(), arr_name.clone()))
            {
                self.obligations_proved_safe += 1;
            } else {
                let disp_idx = match index {
                    Expr::Ident(n, _) => n.as_str(),
                    _ => idx_name.as_str(),
                };
                self.findings.push(Finding {
                    file: self.file_path.clone(),
                    line: loc.line,
                    class: "cs-index-out-of-range".into(),
                    verdict: "possible-defect".into(),
                    message: format!(
                        "Array index '{arr_name}[{disp_idx}]' without check that 0 <= index < {arr_name}.Length"
                    ),
                });
            }
        } else {
            self.findings.push(Finding {
                file: self.file_path.clone(),
                line: loc.line,
                class: "cs-index-out-of-range".into(),
                verdict: "possible-defect".into(),
                message: format!(
                    "Array index access into '{arr_name}' without provable bounds check"
                ),
            });
        }
    }

    // ─── OBLIGATION 3: cs-span-oob ───────────────────────────────────────────

    fn check_span_index_obligation(
        &mut self,
        target: &Expr,
        index: &Expr,
        loc: SourceLoc,
        env: &Env,
    ) {
        let span_opt = canonical_access_key(target, env);
        let span_name = span_opt.as_deref().unwrap_or("span").to_string();

        self.obligations_total += 1;

        if let Some(c) = eval_const_int(index) {
            if c < 0 {
                self.findings.push(Finding {
                    file: self.file_path.clone(),
                    line: loc.line,
                    class: "cs-span-oob".into(),
                    verdict: "proved-defect".into(),
                    message: format!("Span index '{c}' is negative"),
                });
                return;
            }

            if let Some(sz) = collection_known_size(&span_name, env) {
                if (c as usize) < sz {
                    self.obligations_proved_safe += 1;
                } else {
                    self.findings.push(Finding {
                        file: self.file_path.clone(),
                        line: loc.line,
                        class: "cs-span-oob".into(),
                        verdict: "proved-defect".into(),
                        message: format!(
                            "Span index '{c}' exceeds known span size {sz}"
                        ),
                    });
                }
                return;
            }

            if let Some(ref name) = span_opt {
                let idx_vir = VirExpr::ConstInt(c as i128, 64);
                let len_expr = VirExpr::Var(len_smt_var(name));
                let violation = VirExpr::Binary(
                    VirBinaryOp::Or,
                    Box::new(VirExpr::Binary(
                        VirBinaryOp::Lt,
                        Box::new(idx_vir.clone()),
                        Box::new(VirExpr::ConstInt(0, 64)),
                    )),
                    Box::new(VirExpr::Binary(
                        VirBinaryOp::Ge,
                        Box::new(idx_vir),
                        Box::new(len_expr),
                    )),
                );
                let empty_vars = HashMap::new();
                let cols = vec![name.clone()];
                if let Some((verdict, display_map)) =
                    self.verify_with_vir_smt(&empty_vars, &cols, &violation, env)
                {
                    match verdict {
                        SolverVerdict::Pass => {
                            self.obligations_proved_safe += 1;
                            return;
                        }
                        SolverVerdict::Fail { model } => {
                            let witness = format_z3_witness(&model, &display_map);
                            self.findings.push(Finding {
                                file: self.file_path.clone(),
                                line: loc.line,
                                class: "cs-span-oob".into(),
                                verdict: "proved-defect".into(),
                                message: format!(
                                    "Span index '{name}[{c}]' out of bounds [Z3 witness: {witness}]"
                                ),
                            });
                            return;
                        }
                        SolverVerdict::Warn { .. } => {}
                    }
                }
            }

            if env.guarded_bounds.contains(&(c.to_string(), span_name.clone()))
                || env.guarded_bounds.contains(&("0".into(), span_name.clone()))
            {
                self.obligations_proved_safe += 1;
            } else {
                self.findings.push(Finding {
                    file: self.file_path.clone(),
                    line: loc.line,
                    class: "cs-span-oob".into(),
                    verdict: "possible-defect".into(),
                    message: format!(
                        "Span index '{span_name}[{c}]' without check against {span_name}.Length"
                    ),
                });
            }
            return;
        }

        let mut idx_vars = HashMap::new();
        let mut idx_cols = Vec::new();
        if let Some(idx_vir) = cs_int_expr_to_vir(index, &mut idx_vars, &mut idx_cols, env) {
            if let Some(ref name) = span_opt {
                if !idx_cols.contains(name) {
                    idx_cols.push(name.clone());
                }
                let len_expr = VirExpr::Var(len_smt_var(name));
                let violation = VirExpr::Binary(
                    VirBinaryOp::Or,
                    Box::new(VirExpr::Binary(
                        VirBinaryOp::Lt,
                        Box::new(idx_vir.clone()),
                        Box::new(VirExpr::ConstInt(0, 64)),
                    )),
                    Box::new(VirExpr::Binary(
                        VirBinaryOp::Ge,
                        Box::new(idx_vir),
                        Box::new(len_expr),
                    )),
                );
                if let Some((verdict, display_map)) =
                    self.verify_with_vir_smt(&idx_vars, &idx_cols, &violation, env)
                {
                    match verdict {
                        SolverVerdict::Pass => {
                            self.obligations_proved_safe += 1;
                            return;
                        }
                        SolverVerdict::Fail { model } => {
                            let witness = format_z3_witness(&model, &display_map);
                            self.findings.push(Finding {
                                file: self.file_path.clone(),
                                line: loc.line,
                                class: "cs-span-oob".into(),
                                verdict: "proved-defect".into(),
                                message: format!(
                                    "Span index out of bounds on '{name}' [Z3 witness: {witness}]"
                                ),
                            });
                            return;
                        }
                        SolverVerdict::Warn { .. } => {}
                    }
                }
            }
        }

        let idx_iv = self.eval_expr_interval(index, env);
        if idx_iv.max < 0 {
            self.findings.push(Finding {
                file: self.file_path.clone(),
                line: loc.line,
                class: "cs-span-oob".into(),
                verdict: "proved-defect".into(),
                message: "Span index expression is always negative".into(),
            });
            return;
        }
        if let Some(sz) = collection_known_size(&span_name, env) {
            if idx_iv.min >= (sz as i64) {
                self.findings.push(Finding {
                    file: self.file_path.clone(),
                    line: loc.line,
                    class: "cs-span-oob".into(),
                    verdict: "proved-defect".into(),
                    message: format!(
                        "Span index minimum {} exceeds known span size {sz}",
                        idx_iv.min
                    ),
                });
                return;
            }
            if idx_iv.min >= 0 && idx_iv.max < (sz as i64) {
                self.obligations_proved_safe += 1;
                return;
            }
        }
        if let Some(liv) = env.length_intervals.get(&span_name) {
            if idx_iv.min >= 0 && idx_iv.has_upper_bound() && idx_iv.max < liv.min {
                self.obligations_proved_safe += 1;
                return;
            }
        }

        if let Some(idx_name) = canonical_access_key(index, env) {
            if env.loop_bounds.get(&idx_name) == Some(&span_name)
                || env
                    .guarded_bounds
                    .contains(&(idx_name.clone(), span_name.clone()))
            {
                self.obligations_proved_safe += 1;
            } else {
                let disp_idx = match index {
                    Expr::Ident(n, _) => n.as_str(),
                    _ => idx_name.as_str(),
                };
                self.findings.push(Finding {
                    file: self.file_path.clone(),
                    line: loc.line,
                    class: "cs-span-oob".into(),
                    verdict: "possible-defect".into(),
                    message: format!(
                        "Span index '{span_name}[{disp_idx}]' without check that 0 <= index < {span_name}.Length"
                    ),
                });
            }
        } else {
            self.findings.push(Finding {
                file: self.file_path.clone(),
                line: loc.line,
                class: "cs-span-oob".into(),
                verdict: "possible-defect".into(),
                message: format!(
                    "Span index access into '{span_name}' without provable bounds check"
                ),
            });
        }
    }

    fn check_span_slice_obligation(
        &mut self,
        target: &Expr,
        args: &[Expr],
        loc: SourceLoc,
        env: &Env,
    ) {
        let span_opt = canonical_access_key(target, env);
        let span_name = span_opt.as_deref().unwrap_or("span").to_string();

        self.obligations_total += 1;

        if let Some(ref name) = span_opt {
            if args.len() == 1 {
                if let Some(c0) = eval_const_int(&args[0]) {
                    if c0 < 0 {
                        self.findings.push(Finding {
                            file: self.file_path.clone(),
                            line: loc.line,
                            class: "cs-span-oob".into(),
                            verdict: "proved-defect".into(),
                            message: format!("Span slice start '{c0}' is negative"),
                        });
                        return;
                    }
                    if let Some(sz) = collection_known_size(name, env) {
                        if (c0 as usize) <= sz {
                            self.obligations_proved_safe += 1;
                        } else {
                            self.findings.push(Finding {
                                file: self.file_path.clone(),
                                line: loc.line,
                                class: "cs-span-oob".into(),
                                verdict: "proved-defect".into(),
                                message: format!(
                                    "Span slice start '{c0}' exceeds known span length {sz}"
                                ),
                            });
                        }
                        return;
                    }
                }
                let mut vars = HashMap::new();
                let mut cols = vec![name.clone()];
                if let Some(start_vir) = cs_int_expr_to_vir(&args[0], &mut vars, &mut cols, env) {
                    let len_expr = VirExpr::Var(len_smt_var(name));
                    let violation = VirExpr::Binary(
                        VirBinaryOp::Or,
                        Box::new(VirExpr::Binary(
                            VirBinaryOp::Lt,
                            Box::new(start_vir.clone()),
                            Box::new(VirExpr::ConstInt(0, 64)),
                        )),
                        Box::new(VirExpr::Binary(
                            VirBinaryOp::Gt,
                            Box::new(start_vir),
                            Box::new(len_expr),
                        )),
                    );
                    if let Some((verdict, display_map)) =
                        self.verify_with_vir_smt(&vars, &cols, &violation, env)
                    {
                        match verdict {
                            SolverVerdict::Pass => {
                                self.obligations_proved_safe += 1;
                                return;
                            }
                            SolverVerdict::Fail { model } => {
                                let witness = format_z3_witness(&model, &display_map);
                                self.findings.push(Finding {
                                    file: self.file_path.clone(),
                                    line: loc.line,
                                    class: "cs-span-oob".into(),
                                    verdict: "proved-defect".into(),
                                    message: format!(
                                        "Span slice '{name}.Slice(...)' out of bounds [Z3 witness: {witness}]"
                                    ),
                                });
                                return;
                            }
                            SolverVerdict::Warn { .. } => {}
                        }
                    }
                }
            } else if args.len() >= 2 {
                if let (Some(c0), Some(c1)) = (eval_const_int(&args[0]), eval_const_int(&args[1])) {
                    if c0 < 0 || c1 < 0 {
                        self.findings.push(Finding {
                            file: self.file_path.clone(),
                            line: loc.line,
                            class: "cs-span-oob".into(),
                            verdict: "proved-defect".into(),
                            message: format!(
                                "Span slice negative argument in '{name}.Slice({c0}, {c1})'"
                            ),
                        });
                        return;
                    }
                    if let Some(sz) = collection_known_size(name, env) {
                        if (c0.saturating_add(c1) as usize) <= sz {
                            self.obligations_proved_safe += 1;
                        } else {
                            self.findings.push(Finding {
                                file: self.file_path.clone(),
                                line: loc.line,
                                class: "cs-span-oob".into(),
                                verdict: "proved-defect".into(),
                                message: format!(
                                    "Span slice range '{c0}..{}' exceeds known span length {sz}",
                                    c0.saturating_add(c1)
                                ),
                            });
                        }
                        return;
                    }
                }
                let mut vars = HashMap::new();
                let mut cols = vec![name.clone()];
                if let (Some(start_vir), Some(cnt_vir)) = (
                    cs_int_expr_to_vir(&args[0], &mut vars, &mut cols, env),
                    cs_int_expr_to_vir(&args[1], &mut vars, &mut cols, env),
                ) {
                    let len_expr = VirExpr::Var(len_smt_var(name));
                    let sum = VirExpr::Binary(
                        VirBinaryOp::Add,
                        Box::new(start_vir.clone()),
                        Box::new(cnt_vir.clone()),
                    );
                    let violation = VirExpr::Binary(
                        VirBinaryOp::Or,
                        Box::new(VirExpr::Binary(
                            VirBinaryOp::Or,
                            Box::new(VirExpr::Binary(
                                VirBinaryOp::Lt,
                                Box::new(start_vir),
                                Box::new(VirExpr::ConstInt(0, 64)),
                            )),
                            Box::new(VirExpr::Binary(
                                VirBinaryOp::Lt,
                                Box::new(cnt_vir),
                                Box::new(VirExpr::ConstInt(0, 64)),
                            )),
                        )),
                        Box::new(VirExpr::Binary(
                            VirBinaryOp::Gt,
                            Box::new(sum),
                            Box::new(len_expr),
                        )),
                    );
                    if let Some((verdict, display_map)) =
                        self.verify_with_vir_smt(&vars, &cols, &violation, env)
                    {
                        match verdict {
                            SolverVerdict::Pass => {
                                self.obligations_proved_safe += 1;
                                return;
                            }
                            SolverVerdict::Fail { model } => {
                                let witness = format_z3_witness(&model, &display_map);
                                self.findings.push(Finding {
                                    file: self.file_path.clone(),
                                    line: loc.line,
                                    class: "cs-span-oob".into(),
                                    verdict: "proved-defect".into(),
                                    message: format!(
                                        "Span slice '{name}.Slice(...)' out of bounds [Z3 witness: {witness}]"
                                    ),
                                });
                                return;
                            }
                            SolverVerdict::Warn { .. } => {}
                        }
                    }
                }
            }
        }

        if let Some(first_arg) = args.first() {
            if let Some(id) = canonical_access_key(first_arg, env) {
                if env.guarded_bounds.contains(&(id.clone(), span_name.clone()))
                    || env.loop_bounds.get(&id) == Some(&span_name)
                {
                    self.obligations_proved_safe += 1;
                    return;
                }
            }
        }

        self.findings.push(Finding {
            file: self.file_path.clone(),
            line: loc.line,
            class: "cs-span-oob".into(),
            verdict: "possible-defect".into(),
            message: format!(
                "Span slice '{span_name}.Slice(...)' without check against {span_name}.Length"
            ),
        });
    }

    // ─── OBLIGATION 4: cs-div-by-zero ────────────────────────────────────────

    fn check_div_by_zero_obligation(&mut self, divisor: &Expr, loc: SourceLoc, env: &Env) {
        self.obligations_total += 1;

        if matches!(divisor, Expr::Float(..)) {
            self.obligations_proved_safe += 1;
            return;
        }

        if let Some(val) = eval_const_int(divisor) {
            if val == 0 {
                self.findings.push(Finding {
                    file: self.file_path.clone(),
                    line: loc.line,
                    class: "cs-div-by-zero".into(),
                    verdict: "proved-defect".into(),
                    message: "Division by constant zero".into(),
                });
            } else {
                self.obligations_proved_safe += 1;
            }
            return;
        }

        if let Some(key) = canonical_access_key(divisor, env) {
            if env.guarded_non_zero.contains(&key) {
                self.obligations_proved_safe += 1;
                return;
            }
        }
        if let Expr::Ident(name, _) = divisor {
            if env.guarded_non_zero.contains(name) {
                self.obligations_proved_safe += 1;
                return;
            }
        }
        if let Expr::MethodCall {
            target,
            method,
            args,
            ..
        } = divisor
        {
            if let Some(summary) = self.resolve_method_summary(target, method, args.len(), env) {
                if summary.non_zero_return {
                    self.obligations_proved_safe += 1;
                    return;
                }
            }
        }

        let mut rhs_vars = HashMap::new();
        let mut rhs_cols = Vec::new();
        if let Some(rhs_vir) = cs_int_expr_to_vir(divisor, &mut rhs_vars, &mut rhs_cols, env) {
            let violation = VirExpr::Binary(
                VirBinaryOp::Eq,
                Box::new(rhs_vir),
                Box::new(VirExpr::ConstInt(0, 64)),
            );
            if let Some((verdict, display_map)) =
                self.verify_with_vir_smt(&rhs_vars, &rhs_cols, &violation, env)
            {
                match verdict {
                    SolverVerdict::Pass => {
                        self.obligations_proved_safe += 1;
                        return;
                    }
                    SolverVerdict::Fail { model } => {
                        let witness = format_z3_witness(&model, &display_map);
                        self.findings.push(Finding {
                            file: self.file_path.clone(),
                            line: loc.line,
                            class: "cs-div-by-zero".into(),
                            verdict: "proved-defect".into(),
                            message: format!(
                                "Division by zero reachable [Z3 witness: {witness}]"
                            ),
                        });
                        return;
                    }
                    SolverVerdict::Warn { .. } => {}
                }
            }
        }

        let rhs_iv = self.eval_expr_interval(divisor, env);
        if !rhs_iv.contains_zero() {
            self.obligations_proved_safe += 1;
            return;
        }
        if rhs_iv.is_constant() && rhs_iv.min == 0 {
            self.findings.push(Finding {
                file: self.file_path.clone(),
                line: loc.line,
                class: "cs-div-by-zero".into(),
                verdict: "proved-defect".into(),
                message: "Division by zero expression".into(),
            });
            return;
        }

        match divisor {
            Expr::Ident(name, _) => {
                self.findings.push(Finding {
                    file: self.file_path.clone(),
                    line: loc.line,
                    class: "cs-div-by-zero".into(),
                    verdict: "possible-defect".into(),
                    message: format!(
                        "Division by potentially zero variable '{name}' without zero check"
                    ),
                });
            }
            _ => {
                self.findings.push(Finding {
                    file: self.file_path.clone(),
                    line: loc.line,
                    class: "cs-div-by-zero".into(),
                    verdict: "possible-defect".into(),
                    message: "Division by unverified divisor".into(),
                });
            }
        }
    }

    // ─── OBLIGATION 5: cs-invalid-cast ───────────────────────────────────────

    fn check_cast_obligation(
        &mut self,
        expr: &Expr,
        target_ty: &CSharpType,
        loc: SourceLoc,
        env: &Env,
    ) {
        // Safe casts: primitive numeric/bool/char conversions, object upcast, dynamic
        if target_ty.is_numeric_primitive()
            || target_ty.name == "bool"
            || target_ty.name == "object"
            || target_ty.name == "dynamic"
            || target_ty.name == "nint"
            || target_ty.name == "nuint"
        {
            self.obligations_total += 1;
            self.obligations_proved_safe += 1;
            return;
        }

        self.obligations_total += 1;

        if let Some(key) = canonical_access_key(expr, env) {
            if env.is_guards.contains(&(key.clone(), target_ty.name.clone()))
                || env.as_guards.contains(&(key, target_ty.name.clone()))
            {
                self.obligations_proved_safe += 1;
                return;
            }
        }

        match expr {
            Expr::Ident(name, _) => {
                if env.is_guards.contains(&(name.clone(), target_ty.name.clone()))
                    || env.as_guards.contains(&(name.clone(), target_ty.name.clone()))
                {
                    self.obligations_proved_safe += 1;
                } else {
                    self.findings.push(Finding {
                        file: self.file_path.clone(),
                        line: loc.line,
                        class: "cs-invalid-cast".into(),
                        verdict: "possible-defect".into(),
                        message: format!(
                            "Explicit cast to '{target_ty}' without preceding 'is' or 'as' check"
                        ),
                    });
                }
            }
            Expr::NewObject { ty, .. } if ty.name == target_ty.name => {
                self.obligations_proved_safe += 1;
            }
            _ => {
                self.findings.push(Finding {
                    file: self.file_path.clone(),
                    line: loc.line,
                    class: "cs-invalid-cast".into(),
                    verdict: "possible-defect".into(),
                    message: format!(
                        "Explicit cast to '{target_ty}' without preceding 'is' or 'as' check"
                    ),
                });
            }
        }
    }

    fn eval_expr_interval(&self, expr: &Expr, env: &Env) -> Interval {
        match expr {
            Expr::Int(v, _) => Interval::point(*v),
            Expr::CharLit(c, _) => Interval::point(*c as i64),
            Expr::Ident(name, _) => {
                let key = canonical_access_key(expr, env).unwrap_or_else(|| name.clone());
                env.intervals
                    .get(&key)
                    .or_else(|| env.intervals.get(name))
                    .cloned()
                    .unwrap_or_else(Interval::unknown)
            }
            Expr::MemberAccess { target, member, .. } => {
                if (member == "Length" || member == "Count")
                    && !matches!(target.as_ref(), Expr::This(_) | Expr::Base(_))
                {
                    if let Some(col) = canonical_access_key(target, env) {
                        if let Some(sz) = collection_known_size(&col, env) {
                            return Interval::point(sz as i64);
                        }
                        if let Some(liv) = env.length_intervals.get(&col) {
                            return liv.clone();
                        }
                    }
                    if let Some(key) = canonical_access_key(expr, env) {
                        if let Some(iv) = env.intervals.get(&key) {
                            return iv.clone();
                        }
                    }
                    return Interval::non_negative();
                }
                if let Some(key) = canonical_access_key(expr, env) {
                    if let Some(iv) = env.intervals.get(&key) {
                        return iv.clone();
                    }
                }
                Interval::unknown()
            }
            Expr::MethodCall {
                target,
                method,
                args,
                ..
            } => {
                if let Some(summary) = self.resolve_method_summary(target, method, args.len(), env)
                {
                    if let Some(ret_iv) = summary.return_interval {
                        let min = (ret_iv.min as i64).max(UNBOUNDED_MIN);
                        let max = (ret_iv.max as i64).min(UNBOUNDED_MAX);
                        return Interval::new(min, max);
                    }
                }
                Interval::unknown()
            }
            Expr::Unary {
                op, expr: inner, ..
            } => {
                let iv = self.eval_expr_interval(inner, env);
                match op {
                    UnaryOp::Plus | UnaryOp::NullForgiving => iv,
                    UnaryOp::Minus => iv.neg(),
                    _ => Interval::unknown(),
                }
            }
            Expr::Cast {
                target_ty,
                expr: inner,
                ..
            } if target_ty.is_numeric_primitive()
                && matches!(target_ty.name.as_str(), "int" | "long" | "nint") =>
            {
                self.eval_expr_interval(inner, env)
            }
            Expr::Binary {
                op, left, right, ..
            } => {
                let liv = self.eval_expr_interval(left, env);
                let riv = self.eval_expr_interval(right, env);
                match op {
                    BinaryOp::Add => liv.add(&riv),
                    BinaryOp::Sub => liv.sub(&riv),
                    BinaryOp::Mul => liv.mul(&riv),
                    BinaryOp::Div if riv.is_constant() && riv.min != 0 => {
                        if liv.is_constant() {
                            Interval::point(liv.min / riv.min)
                        } else if liv.has_lower_bound() && liv.has_upper_bound() {
                            let d = riv.min;
                            let vals = [liv.min / d, liv.max / d];
                            let min = vals[0].min(vals[1]).max(UNBOUNDED_MIN);
                            let max = vals[0].max(vals[1]).min(UNBOUNDED_MAX);
                            Interval::new(min, max)
                        } else {
                            Interval::unknown()
                        }
                    }
                    BinaryOp::Rem if riv.is_constant() && riv.min > 0 => {
                        if liv.min >= 0 {
                            Interval::new(0, (riv.min - 1).min(liv.max))
                        } else {
                            Interval::new(-(riv.min - 1), riv.min - 1)
                        }
                    }
                    BinaryOp::BitAnd
                    | BinaryOp::BitOr
                    | BinaryOp::BitXor
                    | BinaryOp::Shl
                    | BinaryOp::Shr => eval_bitwise_interval(*op, &liv, &riv),
                    _ => Interval::unknown(),
                }
            }
            Expr::Ternary {
                then_expr,
                else_expr,
                ..
            } => self
                .eval_expr_interval(then_expr, env)
                .union(&self.eval_expr_interval(else_expr, env)),
            _ => Interval::unknown(),
        }
    }

    fn verify_with_vir_smt(
        &self,
        expr_vars: &HashMap<String, String>,
        expr_cols: &[String],
        violation: &VirExpr,
        env: &Env,
    ) -> Option<(SolverVerdict, HashMap<String, String>)> {
        let mut relevant_smt_vars: HashSet<String> = expr_vars.keys().cloned().collect();
        let mut relevant_orig_vars: HashSet<String> = expr_vars.values().cloned().collect();
        let mut relevant_cols: HashSet<String> = expr_cols.iter().cloned().collect();
        let mut display_map: HashMap<String, String> = expr_vars.clone();

        for col in expr_cols {
            let lv = len_smt_var(col);
            relevant_smt_vars.insert(lv.clone());
            display_map.insert(lv, format!("{col}.Length"));
        }

        loop {
            let mut changed = false;

            for (_expr, avars, _has_const) in &env.path_assumptions {
                if avars.iter().any(|v| {
                    relevant_orig_vars.contains(v)
                        || relevant_smt_vars.contains(&smt_safe_ident(v))
                }) {
                    for v in avars {
                        let sv = smt_safe_ident(v);
                        if relevant_orig_vars.insert(v.clone()) {
                            changed = true;
                        }
                        if relevant_smt_vars.insert(sv.clone()) {
                            changed = true;
                        }
                        display_map.entry(sv).or_insert_with(|| v.clone());
                    }
                }
            }

            for (col_name, expr, avars) in &env.length_rel_assumptions {
                let mut expr_col_refs = HashSet::new();
                vir_collect_vars(expr, &mut expr_col_refs);
                let touches_col = relevant_cols.contains(col_name)
                    || expr_col_refs.iter().any(|v| relevant_smt_vars.contains(v));
                let touches_var = avars.iter().any(|v| {
                    relevant_orig_vars.contains(v)
                        || relevant_smt_vars.contains(&smt_safe_ident(v))
                });
                if touches_col || touches_var {
                    if relevant_cols.insert(col_name.clone()) {
                        changed = true;
                    }
                    let lv = len_smt_var(col_name);
                    if relevant_smt_vars.insert(lv.clone()) {
                        changed = true;
                    }
                    display_map
                        .entry(lv)
                        .or_insert_with(|| format!("{col_name}.Length"));
                    for ev in expr_col_refs {
                        if relevant_smt_vars.insert(ev) {
                            changed = true;
                        }
                    }
                    for v in avars {
                        let sv = smt_safe_ident(v);
                        if relevant_orig_vars.insert(v.clone()) {
                            changed = true;
                        }
                        if relevant_smt_vars.insert(sv.clone()) {
                            changed = true;
                        }
                        display_map.entry(sv).or_insert_with(|| v.clone());
                    }
                }
            }

            if !changed {
                break;
            }
        }

        let has_var_bound = relevant_orig_vars.iter().any(|orig| {
            env.intervals
                .get(orig)
                .map_or(false, |iv| iv.has_nontrivial_bound())
        });
        let has_const_assumption = env.path_assumptions.iter().any(|(_e, vars, has_const)| {
            *has_const && vars.iter().any(|v| relevant_orig_vars.contains(v))
        });
        let col_has_nontrivial_len = |col: &str| {
            collection_known_size(col, env).is_some()
                || env
                    .length_intervals
                    .get(col)
                    .map_or(false, |liv| liv.min > 0 || liv.has_upper_bound())
        };
        let has_bounded_len_relation = env.length_rel_assumptions.iter().any(|(col, _e, vars)| {
            relevant_cols.contains(col)
                && col_has_nontrivial_len(col)
                && (expr_vars.is_empty() || vars.iter().any(|v| relevant_orig_vars.contains(v)))
        });
        let uses_bw = vir_uses_bitwise(violation)
            || env.path_assumptions.iter().any(|(e, vars, _)| {
                vars.iter().any(|v| relevant_orig_vars.contains(v)) && vir_uses_bitwise(e)
            });
        let has_nontrivial = if uses_bw {
            relevant_cols.is_empty()
                || relevant_cols.iter().any(|col| col_has_nontrivial_len(col))
                || has_var_bound
                || has_const_assumption
                || has_bounded_len_relation
        } else if !expr_vars.is_empty() {
            has_var_bound || has_const_assumption || has_bounded_len_relation
        } else {
            expr_cols.iter().any(|col| col_has_nontrivial_len(col))
        };

        if !has_nontrivial {
            return None;
        }

        let mut assumptions: Vec<VirExpr> = Vec::new();
        for orig in &relevant_orig_vars {
            let sv = smt_safe_ident(orig);
            if let Some(iv) = env.intervals.get(orig) {
                if iv.has_lower_bound() {
                    assumptions.push(VirExpr::Binary(
                        VirBinaryOp::Ge,
                        Box::new(VirExpr::Var(sv.clone())),
                        Box::new(VirExpr::ConstInt(iv.min as i128, 64)),
                    ));
                }
                if iv.has_upper_bound() {
                    assumptions.push(VirExpr::Binary(
                        VirBinaryOp::Le,
                        Box::new(VirExpr::Var(sv.clone())),
                        Box::new(VirExpr::ConstInt(iv.max as i128, 64)),
                    ));
                }
            }
            if env.guarded_non_zero.contains(orig) {
                assumptions.push(VirExpr::Binary(
                    VirBinaryOp::Ne,
                    Box::new(VirExpr::Var(sv)),
                    Box::new(VirExpr::ConstInt(0, 64)),
                ));
            }
        }

        for col in &relevant_cols {
            let lv = len_smt_var(col);
            assumptions.push(VirExpr::Binary(
                VirBinaryOp::Ge,
                Box::new(VirExpr::Var(lv.clone())),
                Box::new(VirExpr::ConstInt(0, 64)),
            ));
            if let Some(sz) = collection_known_size(col, env) {
                assumptions.push(VirExpr::Binary(
                    VirBinaryOp::Eq,
                    Box::new(VirExpr::Var(lv)),
                    Box::new(VirExpr::ConstInt(sz as i128, 64)),
                ));
            } else if let Some(liv) = env.length_intervals.get(col) {
                if liv.min > 0 {
                    assumptions.push(VirExpr::Binary(
                        VirBinaryOp::Ge,
                        Box::new(VirExpr::Var(lv.clone())),
                        Box::new(VirExpr::ConstInt(liv.min as i128, 64)),
                    ));
                }
                if liv.has_upper_bound() {
                    assumptions.push(VirExpr::Binary(
                        VirBinaryOp::Le,
                        Box::new(VirExpr::Var(lv)),
                        Box::new(VirExpr::ConstInt(liv.max as i128, 64)),
                    ));
                }
            }
        }

        for (expr, vars, _) in &env.path_assumptions {
            if vars.iter().any(|v| relevant_orig_vars.contains(v)) {
                assumptions.push(expr.clone());
            }
        }
        for (col, expr, _) in &env.length_rel_assumptions {
            if relevant_cols.contains(col) {
                assumptions.push(expr.clone());
            }
        }

        let mut all_vars_set: HashSet<String> = HashSet::new();
        for a in &assumptions {
            vir_collect_vars(a, &mut all_vars_set);
        }
        vir_collect_vars(violation, &mut all_vars_set);
        let mut int_vars: Vec<String> = all_vars_set.into_iter().collect();
        int_vars.sort();

        let verdict = crate::vir::obligations::discharge_vir_obligation(
            &assumptions,
            violation,
            &int_vars,
            1500,
        );
        Some((verdict, display_map))
    }

    fn extract_guards(&self, cond: &Expr, positive: bool, env: &mut Env, depth: usize) {
        if depth > 3 {
            return;
        }
        match cond {
            Expr::Unary {
                op: UnaryOp::Not,
                expr: inner,
                ..
            } => {
                self.extract_guards(inner, !positive, env, depth);
            }

            Expr::Binary {
                op: BinaryOp::And,
                left,
                right,
                ..
            } => {
                if positive {
                    self.extract_guards(left, true, env, depth);
                    self.extract_guards(right, true, env, depth);
                }
            }

            Expr::Binary {
                op: BinaryOp::Or,
                left,
                right,
                ..
            } => {
                if !positive {
                    self.extract_guards(left, false, env, depth);
                    self.extract_guards(right, false, env, depth);
                }
            }

            Expr::IsPattern {
                expr: inner,
                pattern_ty,
                pattern_var,
                is_negated,
                ..
            } => {
                let eff_pos = if *is_negated { !positive } else { positive };
                if pattern_ty.name == "null" {
                    if !eff_pos {
                        for key in expr_null_check_keys(inner, env) {
                            env.guarded_non_null.insert(key.clone());
                            env.null_states.insert(key, NullState::DefinitelyNonNull);
                        }
                    } else if let Some(key) = canonical_access_key(inner, env) {
                        env.null_states
                            .insert(key.clone(), NullState::DefinitelyNull);
                        env.guarded_non_null.remove(&key);
                    }
                } else if eff_pos {
                    for key in expr_null_check_keys(inner, env) {
                        env.guarded_non_null.insert(key.clone());
                        env.null_states.insert(key, NullState::DefinitelyNonNull);
                    }
                    if let Some(id) = canonical_access_key(inner, env) {
                        env.is_guards.insert((id, pattern_ty.name.clone()));
                    }
                    if let Some(ref pv) = pattern_var {
                        env.local_vars.insert(pv.clone());
                        env.guarded_non_null.insert(pv.clone());
                        env.null_states
                            .insert(pv.clone(), NullState::DefinitelyNonNull);
                        env.var_types.insert(pv.clone(), pattern_ty.clone());
                    }
                }
            }

            Expr::MethodCall {
                target,
                method,
                args,
                ..
            } => {
                // string.IsNullOrEmpty(x) / string.IsNullOrWhiteSpace(x)
                if let Some(t) = target {
                    if is_string_null_check_target(t, method) {
                        if let Some(first_arg) = args.first() {
                            if !positive {
                                for key in expr_null_check_keys(first_arg, env) {
                                    env.guarded_non_null.insert(key.clone());
                                    env.null_states
                                        .insert(key, NullState::DefinitelyNonNull);
                                }
                                if let Some(key) = canonical_access_key(first_arg, env) {
                                    refine_len_min(&key, 1, env);
                                }
                            }
                        }
                        return;
                    }
                }

                // Interprocedural boolean guard summaries
                if positive {
                    if let Some(summary) =
                        self.resolve_method_summary(target, method, args.len(), env)
                    {
                        for (param_idx, iv, non_null) in &summary.guard_constraints {
                            if let Some(arg) = args.get(*param_idx) {
                                if *non_null {
                                    for key in expr_null_check_keys(arg, env) {
                                        env.guarded_non_null.insert(key.clone());
                                        env.null_states
                                            .insert(key, NullState::DefinitelyNonNull);
                                    }
                                }
                                if get_length_target(arg, env).is_none() {
                                    if let Some(key) = canonical_access_key(arg, env) {
                                        if iv.min > UNBOUNDED_MIN as i128 {
                                            refine_min(
                                                &key,
                                                (iv.min as i64).max(UNBOUNDED_MIN),
                                                env,
                                            );
                                        }
                                        if iv.max < UNBOUNDED_MAX as i128 {
                                            refine_max(
                                                &key,
                                                (iv.max as i64).min(UNBOUNDED_MAX),
                                                env,
                                            );
                                        }
                                    }
                                }
                            }
                        }
                    }
                }

                if let Some((param_names, guard_expr)) = self
                    .resolve_bool_guard(target, method, args.len(), env)
                    .cloned()
                {
                    if param_names.len() == args.len() {
                        let mut subst = HashMap::new();
                        for (p, a) in param_names.into_iter().zip(args.iter()) {
                            subst.insert(p, a.clone());
                        }
                        let substituted = substitute_expr_params(&guard_expr, &subst);
                        self.extract_guards(&substituted, positive, env, depth + 1);
                    }
                }
            }

            Expr::Binary {
                op, left, right, ..
            } if matches!(
                op,
                BinaryOp::Eq
                    | BinaryOp::Ne
                    | BinaryOp::Lt
                    | BinaryOp::Le
                    | BinaryOp::Gt
                    | BinaryOp::Ge
            ) =>
            {
                if matches!(*op, BinaryOp::Eq | BinaryOp::Ne) {
                    if let Expr::Bool(b, _) = **right {
                        let sub_pos = if (*op == BinaryOp::Eq) == b {
                            positive
                        } else {
                            !positive
                        };
                        self.extract_guards(left, sub_pos, env, depth);
                        return;
                    }
                    if let Expr::Bool(b, _) = **left {
                        let sub_pos = if (*op == BinaryOp::Eq) == b {
                            positive
                        } else {
                            !positive
                        };
                        self.extract_guards(right, sub_pos, env, depth);
                        return;
                    }
                }

                let eff_op = if positive { *op } else { negate_rel_op(*op) };

                let null_side = if matches!(**right, Expr::Null(_)) {
                    Some(&**left)
                } else if matches!(**left, Expr::Null(_)) {
                    Some(&**right)
                } else {
                    None
                };
                if let Some(non_null_expr) = null_side {
                    if eff_op == BinaryOp::Ne {
                        for key in expr_null_check_keys(non_null_expr, env) {
                            env.guarded_non_null.insert(key.clone());
                            env.null_states.insert(key, NullState::DefinitelyNonNull);
                        }
                    } else if eff_op == BinaryOp::Eq {
                        if let Some(key) = canonical_access_key(non_null_expr, env) {
                            env.null_states
                                .insert(key.clone(), NullState::DefinitelyNull);
                            env.guarded_non_null.remove(&key);
                        }
                    }
                    return;
                }

                if get_length_target(left, env).is_none() {
                    if let (Some(name), Some(c)) =
                        (canonical_access_key(left, env), eval_const_int(right))
                    {
                        apply_ident_const_guard(&name, eff_op, c, env);
                    }
                }
                if get_length_target(right, env).is_none() {
                    if let (Some(c), Some(name)) =
                        (eval_const_int(left), canonical_access_key(right, env))
                    {
                        apply_ident_const_guard(&name, flip_rel_op(eff_op), c, env);
                    }
                }

                if let (Some(col), Some(c)) = (get_length_target(left, env), eval_const_int(right))
                {
                    apply_len_const_guard(&col, eff_op, c, env);
                } else if let (Some(c), Some(col)) =
                    (eval_const_int(left), get_length_target(right, env))
                {
                    apply_len_const_guard(&col, flip_rel_op(eff_op), c, env);
                }

                match (
                    canonical_access_key(left, env),
                    canonical_access_key(right, env),
                    eff_op,
                ) {
                    (Some(idx_id), _, BinaryOp::Lt) if get_length_target(left, env).is_none() => {
                        if let Some(col_id) = get_length_target(right, env) {
                            env.guarded_bounds.insert((idx_id.clone(), col_id.clone()));
                            if let Some(sz) = collection_known_size(&col_id, env) {
                                refine_max(&idx_id, (sz as i64).saturating_sub(1), env);
                            } else if let Some(liv) = env.length_intervals.get(&col_id).cloned() {
                                if liv.has_upper_bound() {
                                    refine_max(&idx_id, liv.max.saturating_sub(1), env);
                                }
                            }
                        }
                    }
                    (_, Some(idx_id), BinaryOp::Gt) if get_length_target(right, env).is_none() => {
                        if let Some(col_id) = get_length_target(left, env) {
                            env.guarded_bounds.insert((idx_id.clone(), col_id.clone()));
                            if let Some(sz) = collection_known_size(&col_id, env) {
                                refine_max(&idx_id, (sz as i64).saturating_sub(1), env);
                            } else if let Some(liv) = env.length_intervals.get(&col_id).cloned() {
                                if liv.has_upper_bound() {
                                    refine_max(&idx_id, liv.max.saturating_sub(1), env);
                                }
                            }
                        }
                    }
                    (Some(idx_id), _, BinaryOp::Le) if get_length_target(left, env).is_none() => {
                        if let Some(col_id) = get_length_target(right, env) {
                            if let Some(sz) = collection_known_size(&col_id, env) {
                                refine_max(&idx_id, sz as i64, env);
                            } else if let Some(liv) = env.length_intervals.get(&col_id).cloned() {
                                if liv.has_upper_bound() {
                                    refine_max(&idx_id, liv.max, env);
                                }
                            }
                        }
                    }
                    (_, Some(idx_id), BinaryOp::Ge) if get_length_target(right, env).is_none() => {
                        if let Some(col_id) = get_length_target(left, env) {
                            if let Some(sz) = collection_known_size(&col_id, env) {
                                refine_max(&idx_id, sz as i64, env);
                            } else if let Some(liv) = env.length_intervals.get(&col_id).cloned() {
                                if liv.has_upper_bound() {
                                    refine_max(&idx_id, liv.max, env);
                                }
                            }
                        }
                    }
                    _ => {}
                }

                if let Some(vir_op) = rel_op_to_vir(eff_op) {
                    let mut vars = HashMap::new();
                    let mut cols = Vec::new();
                    if let (Some(lv), Some(rv)) = (
                        cs_int_expr_to_vir(left, &mut vars, &mut cols, env),
                        cs_int_expr_to_vir(right, &mut vars, &mut cols, env),
                    ) {
                        let cmp = VirExpr::Binary(vir_op, Box::new(lv), Box::new(rv));
                        let var_names: Vec<String> = vars.into_values().collect();
                        if !cols.is_empty() {
                            for col_name in cols {
                                env.length_rel_assumptions.push((
                                    col_name,
                                    cmp.clone(),
                                    var_names.clone(),
                                ));
                            }
                        } else if !var_names.is_empty() {
                            let has_const = eff_op != BinaryOp::Ne
                                && (expr_has_constant(left) || expr_has_constant(right));
                            env.path_assumptions.push((cmp, var_names, has_const));
                        }
                    }
                }
            }

            _ => {}
        }
    }
}

fn canonical_access_key(expr: &Expr, env: &Env) -> Option<String> {
    match expr {
        Expr::Ident(name, _) => {
            if !env.local_vars.contains(name) && env.class_members.contains(name) {
                Some(format!("this.{name}"))
            } else {
                Some(name.clone())
            }
        }
        Expr::This(_) => Some("this".to_string()),
        Expr::Base(_) => Some("base".to_string()),
        Expr::MemberAccess { target, member, .. } => {
            if matches!(target.as_ref(), Expr::This(_)) {
                Some(format!("this.{member}"))
            } else if matches!(target.as_ref(), Expr::Base(_)) {
                Some(format!("base.{member}"))
            } else {
                let base_key = canonical_access_key(target, env)?;
                Some(format!("{base_key}.{member}"))
            }
        }
        Expr::Unary {
            op: UnaryOp::NullForgiving,
            expr: inner,
            ..
        } => canonical_access_key(inner, env),
        _ => None,
    }
}

fn expr_null_check_keys(expr: &Expr, env: &Env) -> Vec<String> {
    let mut keys = Vec::new();
    if let Some(k) = canonical_access_key(expr, env) {
        keys.push(k);
    }
    let mut cur = expr;
    while let Expr::MemberAccess { target, .. } = cur {
        if !matches!(target.as_ref(), Expr::This(_) | Expr::Base(_)) {
            if let Some(pk) = canonical_access_key(target, env) {
                if !keys.contains(&pk) {
                    keys.push(pk);
                }
            }
        }
        cur = target;
    }
    keys
}

/// C# naming convention: types, namespaces and enum type names are PascalCase,
/// while values (locals, parameters, fields) are camelCase or `_camelCase`.
fn cs_is_type_like_name(name: &str) -> bool {
    let mut chars = name.chars();
    match chars.next() {
        Some(c) if c.is_ascii_uppercase() => chars.all(|c| c.is_ascii_alphanumeric() || c == '_'),
        _ => false,
    }
}

/// A receiver that names a type rather than a value is static access; a type name is
/// never null.  Anything bound in scope as a local, parameter or member wins over the
/// naming convention, so `Foo.Bar(...)` is only treated as static when `Foo` is not a value.
fn cs_static_receiver(name: &str, env: &Env) -> bool {
    !env.local_vars.contains(name)
        && !env.class_members.contains(name)
        && !env.var_types.contains_key(name)
        && (env.known_classes.contains(name) || cs_is_type_like_name(name))
}

/// BCL/LINQ operations whose reference result is never null.  Purely a property of the
/// called API (a query or projection always materialises a new object), so a variable or
/// field initialised from one of these cannot be null afterwards.
fn cs_total_result_method(method: &str) -> bool {
    matches!(
        method,
        "ToArray"
            | "ToList"
            | "ToDictionary"
            | "ToHashSet"
            | "ToLookup"
            | "AsEnumerable"
            | "AsQueryable"
            | "Select"
            | "SelectMany"
            | "Where"
            | "OrderBy"
            | "OrderByDescending"
            | "ThenBy"
            | "ThenByDescending"
            | "GroupBy"
            | "Distinct"
            | "Reverse"
            | "Concat"
            | "Take"
            | "Skip"
            | "TakeWhile"
            | "SkipWhile"
            | "Zip"
            | "Cast"
            | "OfType"
            | "Append"
            | "Prepend"
            | "Union"
            | "Intersect"
            | "Except"
            | "Chunk"
            | "ToString"
            | "Trim"
            | "TrimStart"
            | "TrimEnd"
            | "ToUpper"
            | "ToUpperInvariant"
            | "ToLower"
            | "ToLowerInvariant"
            | "Substring"
            | "Replace"
            | "PadLeft"
            | "PadRight"
            | "Split"
            | "Join"
            | "Format"
    )
}

fn is_null_helper_class(target: &Expr) -> bool {
    match target {
        Expr::Ident(id, _) => matches!(
            id.as_str(),
            "ArgumentNullException" | "ArgumentException" | "string" | "String"
        ),
        Expr::MemberAccess { member, .. } => matches!(
            member.as_str(),
            "ArgumentNullException" | "ArgumentException" | "String"
        ),
        _ => false,
    }
}

/// Expressions whose value is a freshly created object: a constructor call, an array
/// allocation, a string literal, a lambda closed into a new delegate, a non-null
/// coalescing fallback, a null-forgiving value, a projection with a non-null result, or a
/// cast/ternary whose operands are themselves such expressions.  None of these can
/// evaluate to null, so a variable initialised from one is definitely non-null.
fn cs_expr_never_null(expr: &Expr) -> bool {
    match expr {
        Expr::NewObject { .. }
        | Expr::NewArray { .. }
        | Expr::StringLit(..)
        | Expr::Lambda { .. }
        | Expr::ThrowExpr(..) => true,
        Expr::Unary {
            op: UnaryOp::NullForgiving,
            ..
        } => true,
        Expr::NullCoalescing { rhs, .. } => !matches!(**rhs, Expr::Null(_)),
        Expr::MethodCall {
            method,
            is_null_conditional,
            ..
        } => !*is_null_conditional && cs_total_result_method(method),
        Expr::Cast { expr: inner, .. } => cs_expr_never_null(inner),
        Expr::Ternary {
            then_expr,
            else_expr,
            ..
        } => cs_expr_never_null(then_expr) && cs_expr_never_null(else_expr),
        _ => false,
    }
}

fn is_throw_if_null_target(target: &Expr, method: &str) -> bool {
    let valid_method = matches!(
        method,
        "ThrowIfNull" | "ThrowIfNullOrEmpty" | "ThrowIfNullOrWhiteSpace"
    );
    if !valid_method {
        return false;
    }
    match target {
        Expr::Ident(id, _) => id == "ArgumentNullException" || id == "ArgumentException",
        Expr::MemberAccess { member, .. } => {
            member == "ArgumentNullException" || member == "ArgumentException"
        }
        _ => false,
    }
}

fn is_string_null_check_target(target: &Expr, method: &str) -> bool {
    if method != "IsNullOrEmpty" && method != "IsNullOrWhiteSpace" {
        return false;
    }
    match target {
        Expr::Ident(id, _) => id == "string" || id == "String",
        Expr::MemberAccess { member, .. } => member == "String",
        _ => false,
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
        VirExpr::Unary(_, e) => vir_uses_bitwise(e),
        VirExpr::Ite(c, t, e) => {
            vir_uses_bitwise(c) || vir_uses_bitwise(t) || vir_uses_bitwise(e)
        }
        VirExpr::Load { address, .. } => vir_uses_bitwise(address),
        VirExpr::Call { args, .. } => args.iter().any(vir_uses_bitwise),
        _ => false,
    }
}

fn next_pow2_minus_1(v: u64) -> i64 {
    if v == 0 {
        return 0;
    }
    let lz = v.leading_zeros();
    if lz <= 1 {
        UNBOUNDED_MAX
    } else {
        let mask = (1u64 << (64 - lz)) - 1;
        (mask as i64).min(UNBOUNDED_MAX)
    }
}

fn eval_bitwise_interval(op: BinaryOp, liv: &Interval, riv: &Interval) -> Interval {
    match op {
        BinaryOp::BitAnd => {
            if liv.is_constant() && riv.is_constant() {
                return Interval::point(liv.min & riv.min);
            }
            if riv.min >= 0 && riv.has_upper_bound() {
                if liv.min >= 0 && liv.has_upper_bound() {
                    return Interval::new(0, liv.max.min(riv.max));
                }
                return Interval::new(0, riv.max);
            }
            if liv.min >= 0 && liv.has_upper_bound() {
                return Interval::new(0, liv.max);
            }
            Interval::unknown()
        }
        BinaryOp::BitOr => {
            if liv.is_constant() && riv.is_constant() {
                return Interval::point(liv.min | riv.min);
            }
            if liv.min >= 0 && riv.min >= 0 && liv.has_upper_bound() && riv.has_upper_bound() {
                let hi = next_pow2_minus_1((liv.max as u64) | (riv.max as u64));
                return Interval::new(liv.min.max(riv.min), hi);
            }
            Interval::unknown()
        }
        BinaryOp::BitXor => {
            if liv.is_constant() && riv.is_constant() {
                return Interval::point(liv.min ^ riv.min);
            }
            if liv.min >= 0 && riv.min >= 0 && liv.has_upper_bound() && riv.has_upper_bound() {
                let hi = next_pow2_minus_1((liv.max as u64) | (riv.max as u64));
                return Interval::new(0, hi);
            }
            Interval::unknown()
        }
        BinaryOp::Shl => {
            if riv.is_constant() && riv.min >= 0 && riv.min < 62 {
                let sh = riv.min as u32;
                if liv.is_constant() {
                    if let Some(v) = liv.min.checked_mul(1i64 << sh) {
                        return Interval::point(v.clamp(UNBOUNDED_MIN, UNBOUNDED_MAX));
                    }
                } else if liv.min >= 0 && liv.has_upper_bound() {
                    if let (Some(lo), Some(hi)) = (
                        liv.min.checked_mul(1i64 << sh),
                        liv.max.checked_mul(1i64 << sh),
                    ) {
                        if hi <= UNBOUNDED_MAX {
                            return Interval::new(lo, hi);
                        }
                    }
                }
            }
            Interval::unknown()
        }
        BinaryOp::Shr => {
            if riv.is_constant() && riv.min >= 0 && riv.min < 63 {
                let sh = riv.min as u32;
                if liv.is_constant() {
                    return Interval::point(liv.min >> sh);
                }
                if liv.has_lower_bound() && liv.has_upper_bound() {
                    return Interval::new(liv.min >> sh, liv.max >> sh);
                }
                if liv.min >= 0 {
                    return Interval::new(liv.min >> sh, UNBOUNDED_MAX);
                }
            }
            Interval::unknown()
        }
        _ => Interval::unknown(),
    }
}

fn extract_method_bool_guard(method: &MethodDecl) -> Option<(Vec<String>, Expr)> {
    let ret_ty = method.return_ty.as_ref()?;
    if ret_ty.name != "bool" {
        return None;
    }
    let body = method.body.as_ref()?;
    let param_names: Vec<String> = method.params.iter().map(|p| p.name.clone()).collect();
    let stmts = &body.stmts;
    if stmts.len() == 1 {
        if let Stmt::Return(Some(ref expr), _) = stmts[0] {
            return Some((param_names, expr.clone()));
        }
        if let Stmt::If {
            ref cond,
            ref then_branch,
            else_branch: Some(ref eb),
            ..
        } = stmts[0]
        {
            match (stmt_returns_bool(then_branch), stmt_returns_bool(eb)) {
                (Some(true), Some(false)) => return Some((param_names, cond.clone())),
                (Some(false), Some(true)) => {
                    return Some((
                        param_names,
                        Expr::Unary {
                            op: UnaryOp::Not,
                            expr: Box::new(cond.clone()),
                            loc: method.loc,
                        },
                    ))
                }
                _ => {}
            }
        }
    } else if stmts.len() == 2 {
        if let (
            Stmt::If {
                ref cond,
                ref then_branch,
                else_branch: None,
                ..
            },
            Some(ret2),
        ) = (&stmts[0], stmt_returns_bool(&stmts[1]))
        {
            if let Some(ret1) = stmt_returns_bool(then_branch) {
                if ret1 && !ret2 {
                    return Some((param_names, cond.clone()));
                } else if !ret1 && ret2 {
                    return Some((
                        param_names,
                        Expr::Unary {
                            op: UnaryOp::Not,
                            expr: Box::new(cond.clone()),
                            loc: method.loc,
                        },
                    ));
                }
            }
        }
    }
    None
}

fn stmt_returns_bool(stmt: &Stmt) -> Option<bool> {
    match stmt {
        Stmt::Return(Some(Expr::Bool(b, _)), _) => Some(*b),
        Stmt::Block(b) if b.stmts.len() == 1 => stmt_returns_bool(&b.stmts[0]),
        _ => None,
    }
}

fn substitute_expr_params(expr: &Expr, subst: &HashMap<String, Expr>) -> Expr {
    match expr {
        Expr::Ident(name, _) => {
            if let Some(rep) = subst.get(name) {
                rep.clone()
            } else {
                expr.clone()
            }
        }
        Expr::MemberAccess {
            target,
            member,
            is_null_conditional,
            loc,
        } => Expr::MemberAccess {
            target: Box::new(substitute_expr_params(target, subst)),
            member: member.clone(),
            is_null_conditional: *is_null_conditional,
            loc: *loc,
        },
        Expr::MethodCall {
            target,
            method,
            args,
            is_null_conditional,
            loc,
        } => Expr::MethodCall {
            target: target
                .as_ref()
                .map(|t| Box::new(substitute_expr_params(t, subst))),
            method: method.clone(),
            args: args
                .iter()
                .map(|a| substitute_expr_params(a, subst))
                .collect(),
            is_null_conditional: *is_null_conditional,
            loc: *loc,
        },
        Expr::ElementAccess {
            target,
            index,
            is_null_conditional,
            loc,
        } => Expr::ElementAccess {
            target: Box::new(substitute_expr_params(target, subst)),
            index: Box::new(substitute_expr_params(index, subst)),
            is_null_conditional: *is_null_conditional,
            loc: *loc,
        },
        Expr::Cast {
            target_ty,
            expr: inner,
            loc,
        } => Expr::Cast {
            target_ty: target_ty.clone(),
            expr: Box::new(substitute_expr_params(inner, subst)),
            loc: *loc,
        },
        Expr::IsPattern {
            expr: inner,
            pattern_ty,
            pattern_var,
            is_negated,
            loc,
        } => Expr::IsPattern {
            expr: Box::new(substitute_expr_params(inner, subst)),
            pattern_ty: pattern_ty.clone(),
            pattern_var: pattern_var.clone(),
            is_negated: *is_negated,
            loc: *loc,
        },
        Expr::AsCast {
            expr: inner,
            target_ty,
            loc,
        } => Expr::AsCast {
            expr: Box::new(substitute_expr_params(inner, subst)),
            target_ty: target_ty.clone(),
            loc: *loc,
        },
        Expr::NullCoalescing { lhs, rhs, loc } => Expr::NullCoalescing {
            lhs: Box::new(substitute_expr_params(lhs, subst)),
            rhs: Box::new(substitute_expr_params(rhs, subst)),
            loc: *loc,
        },
        Expr::Unary {
            op,
            expr: inner,
            loc,
        } => Expr::Unary {
            op: *op,
            expr: Box::new(substitute_expr_params(inner, subst)),
            loc: *loc,
        },
        Expr::Binary {
            op,
            left,
            right,
            loc,
        } => Expr::Binary {
            op: *op,
            left: Box::new(substitute_expr_params(left, subst)),
            right: Box::new(substitute_expr_params(right, subst)),
            loc: *loc,
        },
        Expr::Ternary {
            cond,
            then_expr,
            else_expr,
            loc,
        } => Expr::Ternary {
            cond: Box::new(substitute_expr_params(cond, subst)),
            then_expr: Box::new(substitute_expr_params(then_expr, subst)),
            else_expr: Box::new(substitute_expr_params(else_expr, subst)),
            loc: *loc,
        },
        _ => expr.clone(),
    }
}

fn collection_known_size(name: &str, env: &Env) -> Option<usize> {
    if let Some(Some(sz)) = env.span_sizes.get(name) {
        return Some(*sz);
    }
    if let Some(Some(sz)) = env.array_sizes.get(name) {
        return Some(*sz);
    }
    None
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum VarMod {
    Inc,
    Dec,
    Any,
}

impl VarMod {
    fn merge(self, other: Self) -> Self {
        if self == other {
            self
        } else {
            Self::Any
        }
    }
}

fn invalidate_numeric_var(name: &str, env: &mut Env) {
    env.intervals.remove(name);
    env.guarded_non_zero.remove(name);
    env.guarded_non_neg.remove(name);
    env.loop_bounds.remove(name);
    env.loop_bounds.retain(|_, col| col != name);
    env.guarded_bounds.retain(|(idx, col)| idx != name && col != name);
    env.path_assumptions
        .retain(|(_, vars, _)| !vars.iter().any(|v| v == name));
    env.length_rel_assumptions
        .retain(|(col, _, vars)| col != name && !vars.iter().any(|v| v == name));
}

fn invalidate_var(name: &str, env: &mut Env) {
    invalidate_numeric_var(name, env);
    env.null_states.remove(name);
    env.guarded_non_null.remove(name);
    env.array_sizes.remove(name);
    env.span_sizes.remove(name);
    env.length_intervals.remove(name);
    env.is_guards.retain(|(v, _)| v != name);
    env.as_guards.retain(|(v, _)| v != name);
    invalidate_member_prefix(name, env);
}

fn invalidate_member_prefix(prefix_var: &str, env: &mut Env) {
    let prefix = format!("{prefix_var}.");
    env.intervals.retain(|k, _| !k.starts_with(&prefix));
    env.null_states.retain(|k, _| !k.starts_with(&prefix));
    env.guarded_non_null.retain(|k| !k.starts_with(&prefix));
    env.guarded_non_zero.retain(|k| !k.starts_with(&prefix));
    env.guarded_non_neg.retain(|k| !k.starts_with(&prefix));
    env.array_sizes.retain(|k, _| !k.starts_with(&prefix));
    env.span_sizes.retain(|k, _| !k.starts_with(&prefix));
    env.length_intervals.retain(|k, _| !k.starts_with(&prefix));
    env.is_guards.retain(|(k, _)| !k.starts_with(&prefix));
    env.as_guards.retain(|(k, _)| !k.starts_with(&prefix));
    env.loop_bounds
        .retain(|k, col| !k.starts_with(&prefix) && !col.starts_with(&prefix));
    env.guarded_bounds
        .retain(|(idx, col)| !idx.starts_with(&prefix) && !col.starts_with(&prefix));
    env.path_assumptions
        .retain(|(_, vars, _)| !vars.iter().any(|v| v.starts_with(&prefix)));
    env.length_rel_assumptions.retain(|(col, _, vars)| {
        !col.starts_with(&prefix) && !vars.iter().any(|v| v.starts_with(&prefix))
    });
}

fn set_var_interval(name: &str, iv: Interval, env: &mut Env) {
    env.intervals.insert(name.to_string(), iv.clone());
    if !iv.contains_zero() {
        env.guarded_non_zero.insert(name.to_string());
    }
    if iv.min >= 0 {
        env.guarded_non_neg.insert(name.to_string());
    }
}

fn refine_min(name: &str, min: i64, env: &mut Env) {
    let mut iv = env
        .intervals
        .get(name)
        .cloned()
        .unwrap_or_else(Interval::unknown);
    if min > iv.min {
        iv.min = min;
    }
    set_var_interval(name, iv, env);
}

fn refine_max(name: &str, max: i64, env: &mut Env) {
    let mut iv = env
        .intervals
        .get(name)
        .cloned()
        .unwrap_or_else(Interval::unknown);
    if max < iv.max {
        iv.max = max;
    }
    set_var_interval(name, iv, env);
}

fn refine_eq(name: &str, val: i64, env: &mut Env) {
    refine_min(name, val, env);
    refine_max(name, val, env);
}

fn refine_len_min(col: &str, min: i64, env: &mut Env) {
    let mut iv = env
        .length_intervals
        .get(col)
        .cloned()
        .unwrap_or_else(Interval::non_negative);
    if min > iv.min {
        iv.min = min;
    }
    if iv.min >= 1 {
        env.guarded_bounds.insert(("0".to_string(), col.to_string()));
        env.guarded_non_null.insert(col.to_string());
    }
    env.length_intervals.insert(col.to_string(), iv);
}

fn refine_len_max(col: &str, max: i64, env: &mut Env) {
    let mut iv = env
        .length_intervals
        .get(col)
        .cloned()
        .unwrap_or_else(Interval::non_negative);
    if max < iv.max {
        iv.max = max;
    }
    env.length_intervals.insert(col.to_string(), iv);
}

fn collect_modified_vars_expr(expr: &Expr, env: &Env, out: &mut HashMap<String, VarMod>) {
    let mut record = |name: &str, kind: VarMod| {
        let entry = out.entry(name.to_string()).or_insert(kind);
        *entry = entry.merge(kind);
    };
    match expr {
        Expr::Unary {
            op, expr: inner, ..
        } => {
            if let Some(name) = canonical_access_key(inner, env) {
                match op {
                    UnaryOp::PreInc | UnaryOp::PostInc => record(&name, VarMod::Inc),
                    UnaryOp::PreDec | UnaryOp::PostDec => record(&name, VarMod::Dec),
                    _ => {}
                }
            }
            collect_modified_vars_expr(inner, env, out);
        }
        Expr::Assign {
            op, target, value, ..
        } => {
            if let Some(name) = canonical_access_key(target, env) {
                let kind = match op {
                    AssignOp::AddAssign => match eval_const_int(value) {
                        Some(k) if k > 0 => VarMod::Inc,
                        Some(k) if k < 0 => VarMod::Dec,
                        _ => VarMod::Any,
                    },
                    AssignOp::SubAssign => match eval_const_int(value) {
                        Some(k) if k > 0 => VarMod::Dec,
                        Some(k) if k < 0 => VarMod::Inc,
                        _ => VarMod::Any,
                    },
                    _ => VarMod::Any,
                };
                record(&name, kind);
            }
            collect_modified_vars_expr(target, env, out);
            collect_modified_vars_expr(value, env, out);
        }
        Expr::Binary { left, right, .. } => {
            collect_modified_vars_expr(left, env, out);
            collect_modified_vars_expr(right, env, out);
        }
        Expr::Ternary {
            cond,
            then_expr,
            else_expr,
            ..
        } => {
            collect_modified_vars_expr(cond, env, out);
            collect_modified_vars_expr(then_expr, env, out);
            collect_modified_vars_expr(else_expr, env, out);
        }
        Expr::MemberAccess { target, .. } => collect_modified_vars_expr(target, env, out),
        Expr::MethodCall { target, args, .. } => {
            if let Some(t) = target {
                collect_modified_vars_expr(t, env, out);
            }
            for a in args {
                collect_modified_vars_expr(a, env, out);
            }
        }
        Expr::ElementAccess { target, index, .. } => {
            collect_modified_vars_expr(target, env, out);
            collect_modified_vars_expr(index, env, out);
        }
        Expr::NewObject { args, .. } => {
            for a in args {
                collect_modified_vars_expr(a, env, out);
            }
        }
        Expr::NewArray {
            dims, initializer, ..
        } => {
            for d in dims {
                collect_modified_vars_expr(d, env, out);
            }
            if let Some(inits) = initializer {
                for a in inits {
                    collect_modified_vars_expr(a, env, out);
                }
            }
        }
        Expr::Cast { expr: inner, .. }
        | Expr::AsCast { expr: inner, .. }
        | Expr::IsPattern { expr: inner, .. }
        | Expr::ThrowExpr(inner, _) => collect_modified_vars_expr(inner, env, out),
        Expr::NullCoalescing { lhs, rhs, .. } => {
            collect_modified_vars_expr(lhs, env, out);
            collect_modified_vars_expr(rhs, env, out);
        }
        _ => {}
    }
}

fn collect_modified_vars_stmt(stmt: &Stmt, env: &Env) -> HashMap<String, VarMod> {
    let mut out = HashMap::new();
    collect_modified_vars_stmt_into(stmt, env, &mut out);
    out
}

fn collect_modified_vars_stmt_into(stmt: &Stmt, env: &Env, out: &mut HashMap<String, VarMod>) {
    match stmt {
        Stmt::Block(b) => {
            for s in &b.stmts {
                collect_modified_vars_stmt_into(s, env, out);
            }
        }
        Stmt::VarDecl { vars, .. } => {
            for (name, init) in vars {
                out.insert(name.clone(), VarMod::Any);
                if let Some(e) = init {
                    collect_modified_vars_expr(e, env, out);
                }
            }
        }
        Stmt::Expr(e, _) => collect_modified_vars_expr(e, env, out),
        Stmt::If {
            cond,
            then_branch,
            else_branch,
            ..
        } => {
            collect_modified_vars_expr(cond, env, out);
            collect_modified_vars_stmt_into(then_branch, env, out);
            if let Some(eb) = else_branch {
                collect_modified_vars_stmt_into(eb, env, out);
            }
        }
        Stmt::While { cond, body, .. } | Stmt::DoWhile { cond, body, .. } => {
            collect_modified_vars_expr(cond, env, out);
            collect_modified_vars_stmt_into(body, env, out);
        }
        Stmt::For {
            init,
            cond,
            update,
            body,
            ..
        } => {
            if let Some(inits) = init {
                for s in inits {
                    collect_modified_vars_stmt_into(s, env, out);
                }
            }
            if let Some(c) = cond {
                collect_modified_vars_expr(c, env, out);
            }
            if let Some(ups) = update {
                for u in ups {
                    collect_modified_vars_expr(u, env, out);
                }
            }
            collect_modified_vars_stmt_into(body, env, out);
        }
        Stmt::ForEach {
            var_name,
            iterable,
            body,
            ..
        } => {
            out.insert(var_name.clone(), VarMod::Any);
            collect_modified_vars_expr(iterable, env, out);
            collect_modified_vars_stmt_into(body, env, out);
        }
        Stmt::Switch {
            selector, cases, ..
        } => {
            collect_modified_vars_expr(selector, env, out);
            for c in cases {
                for s in &c.stmts {
                    collect_modified_vars_stmt_into(s, env, out);
                }
            }
        }
        Stmt::Return(Some(e), _) | Stmt::Throw(e, _) => collect_modified_vars_expr(e, env, out),
        Stmt::Try {
            body,
            catches,
            finally_body,
            ..
        } => {
            for s in &body.stmts {
                collect_modified_vars_stmt_into(s, env, out);
            }
            for c in catches {
                for s in &c.body.stmts {
                    collect_modified_vars_stmt_into(s, env, out);
                }
            }
            if let Some(fin) = finally_body {
                for s in &fin.stmts {
                    collect_modified_vars_stmt_into(s, env, out);
                }
            }
        }
        Stmt::Using {
            init, expr, body, ..
        } => {
            if let Some(i) = init {
                collect_modified_vars_stmt_into(i, env, out);
            }
            if let Some(e) = expr {
                collect_modified_vars_expr(e, env, out);
            }
            collect_modified_vars_stmt_into(body, env, out);
        }
        Stmt::Lock {
            lock_expr, body, ..
        } => {
            collect_modified_vars_expr(lock_expr, env, out);
            for s in &body.stmts {
                collect_modified_vars_stmt_into(s, env, out);
            }
        }
        Stmt::Return(None, _)
        | Stmt::Break(_)
        | Stmt::Continue(_)
        | Stmt::Empty(_)
        | Stmt::LocalFunction(_) => {}
    }
}

fn widen_modified_vars(modified: &HashMap<String, VarMod>, env: &mut Env) {
    for (name, kind) in modified {
        let old = env.intervals.get(name).cloned();
        invalidate_numeric_var(name, env);
        match (kind, old) {
            (VarMod::Inc, Some(iv)) => {
                set_var_interval(name, Interval::new(iv.min, UNBOUNDED_MAX), env);
            }
            (VarMod::Dec, Some(iv)) => {
                set_var_interval(name, Interval::new(UNBOUNDED_MIN, iv.max), env);
            }
            _ => {
                set_var_interval(name, Interval::unknown(), env);
            }
        }
    }
}

fn widen_after_loop(modified: &HashMap<String, VarMod>, loop_env: &Env, env: &mut Env) {
    for (name, kind) in modified {
        let pre = env.intervals.get(name).cloned();
        let cur = loop_env.intervals.get(name).cloned();
        invalidate_numeric_var(name, env);
        match (kind, pre, cur) {
            (VarMod::Inc, Some(p), Some(c)) => {
                set_var_interval(name, Interval::new(p.min.min(c.min), UNBOUNDED_MAX), env);
            }
            (VarMod::Dec, Some(p), Some(c)) => {
                set_var_interval(name, Interval::new(UNBOUNDED_MIN, p.max.max(c.max)), env);
            }
            _ => {
                set_var_interval(name, Interval::unknown(), env);
            }
        }
    }
}

fn stmt_has_break(stmt: &Stmt) -> bool {
    match stmt {
        Stmt::Break(_) => true,
        Stmt::Block(b) => b.stmts.iter().any(stmt_has_break),
        Stmt::If {
            then_branch,
            else_branch,
            ..
        } => {
            stmt_has_break(then_branch)
                || else_branch.as_deref().map_or(false, stmt_has_break)
        }
        Stmt::Try {
            body,
            catches,
            finally_body,
            ..
        } => {
            body.stmts.iter().any(stmt_has_break)
                || catches
                    .iter()
                    .any(|c| c.body.stmts.iter().any(stmt_has_break))
                || finally_body
                    .as_ref()
                    .map_or(false, |f| f.stmts.iter().any(stmt_has_break))
        }
        Stmt::Lock { body, .. } => body.stmts.iter().any(stmt_has_break),
        _ => false,
    }
}

fn smt_safe_ident(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len() + 2);
    for ch in raw.chars() {
        if ch.is_ascii_alphanumeric() || ch == '_' {
            out.push(ch);
        } else {
            out.push('_');
        }
    }
    let reserved = matches!(
        out.as_str(),
        "" | "and"
            | "or"
            | "not"
            | "mod"
            | "div"
            | "rem"
            | "abs"
            | "ite"
            | "distinct"
            | "let"
            | "forall"
            | "exists"
            | "as"
            | "true"
            | "false"
            | "Int"
            | "Bool"
            | "int"
            | "bool"
            | "assert"
            | "check"
            | "sat"
            | "unsat"
            | "select"
            | "store"
            | "Array"
            | "define"
            | "declare"
            | "const"
            | "set"
    );
    if reserved
        || out.chars().next().map_or(true, |c| c.is_ascii_digit())
        || out.starts_with("__kv_")
    {
        format!("v_{out}")
    } else {
        out
    }
}

fn len_smt_var(col_name: &str) -> String {
    format!("__kv_len_{}", smt_safe_ident(col_name))
}

fn format_z3_witness(
    model: &HashMap<String, String>,
    display_map: &HashMap<String, String>,
) -> String {
    let mut pairs: Vec<(String, String)> = model
        .iter()
        .map(|(k, v)| {
            let disp = display_map.get(k).cloned().unwrap_or_else(|| k.clone());
            (disp, v.clone())
        })
        .collect();
    pairs.sort_by(|a, b| a.0.cmp(&b.0));
    if pairs.is_empty() {
        "sat".to_string()
    } else {
        pairs
            .into_iter()
            .map(|(k, v)| format!("{k}={v}"))
            .collect::<Vec<_>>()
            .join(", ")
    }
}

fn vir_collect_vars(expr: &VirExpr, out: &mut HashSet<String>) {
    match expr {
        VirExpr::Var(name) => {
            out.insert(name.clone());
        }
        VirExpr::Binary(_, l, r) => {
            vir_collect_vars(l, out);
            vir_collect_vars(r, out);
        }
        VirExpr::Unary(_, e) => vir_collect_vars(e, out),
        VirExpr::Ite(c, t, e) => {
            vir_collect_vars(c, out);
            vir_collect_vars(t, out);
            vir_collect_vars(e, out);
        }
        VirExpr::Load { address, .. } => vir_collect_vars(address, out),
        VirExpr::Call { args, .. } => {
            for a in args {
                vir_collect_vars(a, out);
            }
        }
        VirExpr::ConstInt(_, _) | VirExpr::ConstFloat(_) | VirExpr::ConstBool(_) => {}
    }
}

fn expr_has_constant(expr: &Expr) -> bool {
    match expr {
        Expr::Int(_, _) | Expr::CharLit(_, _) => true,
        Expr::Unary { expr: inner, .. } | Expr::Cast { expr: inner, .. } => {
            expr_has_constant(inner)
        }
        Expr::Binary { left, right, .. } => expr_has_constant(left) || expr_has_constant(right),
        _ => false,
    }
}

fn cs_int_expr_to_vir(
    expr: &Expr,
    vars: &mut HashMap<String, String>,
    cols: &mut Vec<String>,
    env: &Env,
) -> Option<VirExpr> {
    match expr {
        Expr::Int(v, _) => Some(VirExpr::ConstInt(*v as i128, 64)),
        Expr::CharLit(c, _) => Some(VirExpr::ConstInt((*c as u32) as i128, 64)),
        Expr::Ident(name, _) => {
            let key = canonical_access_key(expr, env).unwrap_or_else(|| name.clone());
            let sv = smt_safe_ident(&key);
            vars.insert(sv.clone(), key);
            Some(VirExpr::Var(sv))
        }
        Expr::MemberAccess { target, member, .. } => {
            if (member == "Length" || member == "Count")
                && !matches!(target.as_ref(), Expr::This(_) | Expr::Base(_))
            {
                if let Some(col_name) = canonical_access_key(target, env) {
                    if !cols.contains(&col_name) {
                        cols.push(col_name.clone());
                    }
                    return Some(VirExpr::Var(len_smt_var(&col_name)));
                }
                return None;
            }
            if let Some(key) = canonical_access_key(expr, env) {
                let sv = smt_safe_ident(&key);
                vars.insert(sv.clone(), key);
                Some(VirExpr::Var(sv))
            } else {
                None
            }
        }
        Expr::Unary {
            op, expr: inner, ..
        } => {
            let iv = cs_int_expr_to_vir(inner, vars, cols, env)?;
            match op {
                UnaryOp::Plus | UnaryOp::NullForgiving => Some(iv),
                UnaryOp::Minus => Some(VirExpr::Unary(VirUnaryOp::Neg, Box::new(iv))),
                _ => None,
            }
        }
        Expr::Cast {
            target_ty,
            expr: inner,
            ..
        } if target_ty.is_numeric_primitive()
            && matches!(target_ty.name.as_str(), "int" | "long" | "nint") =>
        {
            cs_int_expr_to_vir(inner, vars, cols, env)
        }
        Expr::Binary {
            op, left, right, ..
        } => {
            let lv = cs_int_expr_to_vir(left, vars, cols, env)?;
            let rv = cs_int_expr_to_vir(right, vars, cols, env)?;
            match op {
                BinaryOp::Add => Some(VirExpr::Binary(VirBinaryOp::Add, Box::new(lv), Box::new(rv))),
                BinaryOp::Sub => Some(VirExpr::Binary(VirBinaryOp::Sub, Box::new(lv), Box::new(rv))),
                BinaryOp::Mul => {
                    let l_const = eval_const_int(left).is_some();
                    let r_const = eval_const_int(right).is_some();
                    if l_const || r_const {
                        Some(VirExpr::Binary(VirBinaryOp::Mul, Box::new(lv), Box::new(rv)))
                    } else {
                        None
                    }
                }
                BinaryOp::BitAnd => {
                    Some(VirExpr::Binary(VirBinaryOp::BitAnd, Box::new(lv), Box::new(rv)))
                }
                BinaryOp::BitOr => {
                    Some(VirExpr::Binary(VirBinaryOp::BitOr, Box::new(lv), Box::new(rv)))
                }
                BinaryOp::BitXor => {
                    Some(VirExpr::Binary(VirBinaryOp::BitXor, Box::new(lv), Box::new(rv)))
                }
                BinaryOp::Shl => {
                    Some(VirExpr::Binary(VirBinaryOp::Shl, Box::new(lv), Box::new(rv)))
                }
                BinaryOp::Shr => {
                    Some(VirExpr::Binary(VirBinaryOp::Shr, Box::new(lv), Box::new(rv)))
                }
                _ => None,
            }
        }
        _ => None,
    }
}

fn record_collection_len_relation(col_name: &str, len_expr: &Expr, env: &mut Env) {
    let mut vars = HashMap::new();
    let mut cols = Vec::new();
    if let Some(len_vir) = cs_int_expr_to_vir(len_expr, &mut vars, &mut cols, env) {
        if !vars.is_empty() || !cols.is_empty() {
            let eq = VirExpr::Binary(
                VirBinaryOp::Eq,
                Box::new(VirExpr::Var(len_smt_var(col_name))),
                Box::new(len_vir),
            );
            let var_names: Vec<String> = vars.into_values().collect();
            env.length_rel_assumptions
                .push((col_name.to_string(), eq, var_names));
        }
    }
}

fn record_collection_len_alias(col_name: &str, src_col: &str, env: &mut Env) {
    let eq = VirExpr::Binary(
        VirBinaryOp::Eq,
        Box::new(VirExpr::Var(len_smt_var(col_name))),
        Box::new(VirExpr::Var(len_smt_var(src_col))),
    );
    env.length_rel_assumptions
        .push((col_name.to_string(), eq, vec![]));
}

fn eval_const_int(expr: &Expr) -> Option<i64> {
    match expr {
        Expr::Int(v, _) => Some(*v),
        Expr::Unary {
            op: UnaryOp::Minus,
            expr,
            ..
        } => eval_const_int(expr).map(|v| -v),
        Expr::Unary {
            op: UnaryOp::Plus,
            expr,
            ..
        } => eval_const_int(expr),
        Expr::Cast {
            target_ty,
            expr: inner,
            ..
        } if target_ty.is_numeric_primitive() => eval_const_int(inner),
        Expr::Binary {
            op, left, right, ..
        } => {
            let l = eval_const_int(left)?;
            let r = eval_const_int(right)?;
            match op {
                BinaryOp::Add => l.checked_add(r),
                BinaryOp::Sub => l.checked_sub(r),
                BinaryOp::Mul => l.checked_mul(r),
                BinaryOp::BitAnd => Some(l & r),
                BinaryOp::BitOr => Some(l | r),
                BinaryOp::BitXor => Some(l ^ r),
                BinaryOp::Shl if (0..62).contains(&r) => l.checked_shl(r as u32),
                BinaryOp::Shr if (0..63).contains(&r) => Some(l >> (r as u32)),
                _ => None,
            }
        }
        _ => None,
    }
}

// ─── GUARD EXTRACTION ────────────────────────────────────────────────────────

fn rel_op_to_vir(op: BinaryOp) -> Option<VirBinaryOp> {
    match op {
        BinaryOp::Eq => Some(VirBinaryOp::Eq),
        BinaryOp::Ne => Some(VirBinaryOp::Ne),
        BinaryOp::Lt => Some(VirBinaryOp::Lt),
        BinaryOp::Le => Some(VirBinaryOp::Le),
        BinaryOp::Gt => Some(VirBinaryOp::Gt),
        BinaryOp::Ge => Some(VirBinaryOp::Ge),
        _ => None,
    }
}

fn negate_rel_op(op: BinaryOp) -> BinaryOp {
    match op {
        BinaryOp::Eq => BinaryOp::Ne,
        BinaryOp::Ne => BinaryOp::Eq,
        BinaryOp::Lt => BinaryOp::Ge,
        BinaryOp::Le => BinaryOp::Gt,
        BinaryOp::Gt => BinaryOp::Le,
        BinaryOp::Ge => BinaryOp::Lt,
        other => other,
    }
}

fn flip_rel_op(op: BinaryOp) -> BinaryOp {
    match op {
        BinaryOp::Lt => BinaryOp::Gt,
        BinaryOp::Le => BinaryOp::Ge,
        BinaryOp::Gt => BinaryOp::Lt,
        BinaryOp::Ge => BinaryOp::Le,
        other => other,
    }
}

fn apply_ident_const_guard(name: &str, op: BinaryOp, c: i64, env: &mut Env) {
    match op {
        BinaryOp::Eq => refine_eq(name, c, env),
        BinaryOp::Ne => {
            if c == 0 {
                env.guarded_non_zero.insert(name.to_string());
            }
        }
        BinaryOp::Gt => refine_min(name, c.saturating_add(1), env),
        BinaryOp::Ge => refine_min(name, c, env),
        BinaryOp::Lt => refine_max(name, c.saturating_sub(1), env),
        BinaryOp::Le => refine_max(name, c, env),
        _ => {}
    }
}

fn apply_len_const_guard(col: &str, op: BinaryOp, c: i64, env: &mut Env) {
    match op {
        BinaryOp::Eq => {
            if c >= 0 {
                refine_len_min(col, c, env);
                refine_len_max(col, c, env);
            }
        }
        BinaryOp::Gt => refine_len_min(col, c.saturating_add(1).max(0), env),
        BinaryOp::Ge => refine_len_min(col, c.max(0), env),
        BinaryOp::Lt => refine_len_max(col, c.saturating_sub(1), env),
        BinaryOp::Le => refine_len_max(col, c, env),
        _ => {}
    }
}

fn get_length_target(expr: &Expr, env: &Env) -> Option<String> {
    match expr {
        Expr::MemberAccess { target, member, .. }
            if (member == "Length" || member == "Count")
                && !matches!(target.as_ref(), Expr::This(_) | Expr::Base(_)) =>
        {
            canonical_access_key(target, env)
        }
        _ => None,
    }
}

/// `i++`, `++i` or `i += 1`: the only step for which `i != n` keeps `i < n` when the loop
/// starts at a non-negative constant.
fn expr_is_unit_step_of(expr: &Expr, idx: &str, env: &Env) -> bool {
    match expr {
        Expr::Unary {
            op: UnaryOp::PostInc | UnaryOp::PreInc,
            expr: inner,
            ..
        } => canonical_access_key(inner, env).as_deref() == Some(idx),
        Expr::Binary {
            op: BinaryOp::Add,
            left,
            right,
            ..
        } => {
            (canonical_access_key(left, env).as_deref() == Some(idx)
                && matches!(**right, Expr::Int(1, _)))
                || (canonical_access_key(right, env).as_deref() == Some(idx)
                    && matches!(**left, Expr::Int(1, _)))
        }
        _ => false,
    }
}

/// The constant a `for` header initialises the loop variable to, when it is a literal.
fn for_index_start(init: &Option<Vec<Stmt>>, idx: &str, env: &Env) -> Option<i64> {
    let _ = env;
    let inits = init.as_ref()?;
    for s in inits {
        if let Stmt::VarDecl { vars, .. } = s {
            for (name, value) in vars {
                if name.as_str() == idx || format!("this.{name}") == idx {
                    if let Some(Expr::Int(v, _)) = value {
                        return Some(*v);
                    }
                }
            }
        }
    }
    None
}

/// `for (var i = <const >= 0>; i != len; i++)` with an untouched index inside the body
/// proves `i < len` for every iteration that runs. `i != len` alone does not: a larger
/// step or a body write can jump past the length.
fn apply_neq_loop_bound(
    init: &Option<Vec<Stmt>>,
    cond: &Expr,
    update: &Option<Vec<Expr>>,
    body: &Stmt,
    env: &mut Env,
) {
    let (left, right) = match cond {
        Expr::Binary {
            op: BinaryOp::Ne,
            left,
            right,
            ..
        } => (left.as_ref(), right.as_ref()),
        _ => return,
    };
    let (idx_name, col_id) = if let Some(col) = get_length_target(right, env) {
        match canonical_access_key(left, env) {
            Some(i) => (i, col),
            None => return,
        }
    } else if let Some(col) = get_length_target(left, env) {
        match canonical_access_key(right, env) {
            Some(i) => (i, col),
            None => return,
        }
    } else {
        return;
    };
    let updates = match update {
        Some(u) if u.len() == 1 => &u[0],
        _ => return,
    };
    if !expr_is_unit_step_of(updates, &idx_name, env) {
        return;
    }
    match for_index_start(init, &idx_name, env) {
        Some(v) if v >= 0 => {}
        _ => return,
    }
    if collect_modified_vars_stmt(body, env).contains_key(&idx_name) {
        return;
    }
    env.loop_bounds.insert(idx_name.clone(), col_id.clone());
    env.guarded_bounds.insert((idx_name.clone(), col_id));
    env.guarded_non_neg.insert(idx_name);
}

/// `true` when `expr` is provably in `0..=255`: a `byte`, a literal in range, a cast to
/// `byte`, or a bit operation on such values.
fn expr_in_byte_range(expr: &Expr, env: &Env) -> bool {
    match expr {
        Expr::Int(v, _) => (0..=255).contains(v),
        Expr::Ident(name, _) => env
            .var_types
            .get(name)
            .or_else(|| env.var_types.get(&format!("this.{name}")))
            .map_or(false, |t| t.name == "byte"),
        Expr::Cast { target_ty, .. } => target_ty.name == "byte",
        Expr::Binary {
            op: BinaryOp::BitAnd | BinaryOp::BitOr | BinaryOp::BitXor,
            left,
            right,
            ..
        } => expr_in_byte_range(left, env) && expr_in_byte_range(right, env),
        _ => canonical_access_key(expr, env)
            .and_then(|k| env.var_types.get(&k))
            .map_or(false, |t| t.name == "byte"),
    }
}

fn extract_loop_bounds(cond: &Expr, env: &mut Env) {
    let mut record_bound = |idx_expr: &Expr, len_expr: &Expr, allow_sub_one: bool| {
        let target_expr = match len_expr {
            Expr::Binary { op: BinaryOp::Sub, left, right, .. }
                if allow_sub_one
                    && matches!(**right, Expr::Int(v, _) if v >= 1) =>
            {
                left.as_ref()
            }
            _ if !allow_sub_one => len_expr,
            _ => return,
        };
        if let Some(idx_id) = canonical_access_key(idx_expr, env) {
            if let Some(col_id) = get_length_target(target_expr, env) {
                let non_neg = env
                    .intervals
                    .get(&idx_id)
                    .map_or(false, |iv| iv.min >= 0)
                    || env.guarded_non_neg.contains(&idx_id);
                if non_neg {
                    env.loop_bounds.insert(idx_id.clone(), col_id.clone());
                    env.guarded_bounds.insert((idx_id.clone(), col_id.clone()));
                    env.guarded_non_neg.insert(idx_id);
                }
                env.guarded_non_null.insert(col_id);
            }
        }
    };

    match cond {
        Expr::Binary {
            op: BinaryOp::And,
            left,
            right,
            ..
        } => {
            extract_loop_bounds(left, env);
            extract_loop_bounds(right, env);
        }
        Expr::Binary { op: BinaryOp::Lt, left, right, .. } => record_bound(left, right, false),
        Expr::Binary { op: BinaryOp::Le, left, right, .. } => record_bound(left, right, true),
        Expr::Binary { op: BinaryOp::Gt, left, right, .. } => record_bound(right, left, false),
        Expr::Binary { op: BinaryOp::Ge, left, right, .. } => record_bound(right, left, true),
        _ => {}
    }
}

// ─── C#-TO-VIR LOWERING ──────────────────────────────────────────────────────

pub fn lower_unit_to_vir(unit: &CompilationUnit) -> Vec<VirFunction> {
    let mut out = Vec::new();
    for ty in &unit.types {
        lower_type_to_vir(ty, &mut out);
    }
    out
}

fn lower_type_to_vir(ty: &TypeDecl, out: &mut Vec<VirFunction>) {
    for ctor in &ty.constructors {
        out.push(lower_constructor_to_vir(ctor));
    }
    for method in &ty.methods {
        out.push(lower_method_to_vir(method));
    }
    for prop in &ty.properties {
        if let Some(ref getter) = prop.getter {
            out.push(lower_property_accessor_to_vir(
                &format!("get_{}", prop.name),
                &[],
                Some(&prop.ty),
                getter,
            ));
        }
        if let Some(ref setter) = prop.setter {
            let value_param = vec![Param {
                name: "value".to_string(),
                ty: prop.ty.clone(),
                modifiers: vec![],
                default_val: None,
                loc: prop.loc,
            }];
            out.push(lower_property_accessor_to_vir(
                &format!("set_{}", prop.name),
                &value_param,
                None,
                setter,
            ));
        }
    }
    for nested in &ty.nested_types {
        lower_type_to_vir(nested, out);
    }
}

pub fn lower_method_to_vir(method: &MethodDecl) -> VirFunction {
    let params = method
        .params
        .iter()
        .map(|p| VirParam {
            name: p.name.clone(),
            ty: cs_type_to_vir(&p.ty),
        })
        .collect();
    let return_type = method
        .return_ty
        .as_ref()
        .map(cs_type_to_vir)
        .unwrap_or_else(|| VirType::Tuple(vec![]));

    let mut builder = CSharpVirBuilder::new();
    if let Some(ref body) = method.body {
        let terminated = builder.lower_block(body, None, None);
        if !terminated {
            builder.seal(VirTerminator::Return(None));
        }
    } else {
        builder.seal(VirTerminator::Return(None));
    }

    let func = VirFunction {
        name: method.name.clone(),
        params,
        return_type,
        effects: EffectSet::default(),
        blocks: builder.blocks,
    };
    crate::vir::opt::optimize_function(func)
}

pub fn lower_constructor_to_vir(ctor: &ConstructorDecl) -> VirFunction {
    let params = ctor
        .params
        .iter()
        .map(|p| VirParam {
            name: p.name.clone(),
            ty: cs_type_to_vir(&p.ty),
        })
        .collect();

    let mut builder = CSharpVirBuilder::new();
    if let Some(ref body) = ctor.body {
        let terminated = builder.lower_block(body, None, None);
        if !terminated {
            builder.seal(VirTerminator::Return(None));
        }
    } else {
        builder.seal(VirTerminator::Return(None));
    }

    let func = VirFunction {
        name: ctor.name.clone(),
        params,
        return_type: VirType::Tuple(vec![]),
        effects: EffectSet::default(),
        blocks: builder.blocks,
    };
    crate::vir::opt::optimize_function(func)
}

pub fn lower_property_accessor_to_vir(
    name: &str,
    params: &[Param],
    return_ty: Option<&CSharpType>,
    body: &Block,
) -> VirFunction {
    let vir_params = params
        .iter()
        .map(|p| VirParam {
            name: p.name.clone(),
            ty: cs_type_to_vir(&p.ty),
        })
        .collect();
    let return_type = return_ty
        .map(cs_type_to_vir)
        .unwrap_or_else(|| VirType::Tuple(vec![]));

    let mut builder = CSharpVirBuilder::new();
    let terminated = builder.lower_block(body, None, None);
    if !terminated {
        builder.seal(VirTerminator::Return(None));
    }

    let func = VirFunction {
        name: name.to_string(),
        params: vir_params,
        return_type,
        effects: EffectSet::default(),
        blocks: builder.blocks,
    };
    crate::vir::opt::optimize_function(func)
}

fn cs_type_to_vir(ty: &CSharpType) -> VirType {
    let base = match ty.name.as_str() {
        "bool" => VirType::Bool,
        "sbyte" => VirType::Int(8),
        "byte" => VirType::Uint(8),
        "short" => VirType::Int(16),
        "ushort" | "char" => VirType::Uint(16),
        "int" => VirType::Int(32),
        "uint" => VirType::Uint(32),
        "long" | "nint" => VirType::Int(64),
        "ulong" | "nuint" => VirType::Uint(64),
        "float" => VirType::Float(32),
        "double" | "decimal" => VirType::Float(64),
        "void" => VirType::Tuple(vec![]),
        _ => VirType::Custom(ty.name.clone()),
    };
    let mut wrapped = base;
    for _ in 0..ty.array_dims {
        wrapped = VirType::Array(Box::new(wrapped), 0);
    }
    wrapped
}

struct CSharpVirBuilder {
    blocks: Vec<VirBasicBlock>,
    cur_label: String,
    cur_stmts: Vec<VirStatement>,
    sealed: bool,
    next_id: usize,
}

impl CSharpVirBuilder {
    fn new() -> Self {
        Self {
            blocks: Vec::new(),
            cur_label: "entry".to_string(),
            cur_stmts: Vec::new(),
            sealed: false,
            next_id: 0,
        }
    }

    fn fresh_label(&mut self, prefix: &str) -> String {
        let id = self.next_id;
        self.next_id += 1;
        format!("{prefix}_{id}")
    }

    fn fresh_tmp(&mut self) -> String {
        let id = self.next_id;
        self.next_id += 1;
        format!("_tmp_{id}")
    }

    fn seal(&mut self, terminator: VirTerminator) {
        if !self.sealed {
            self.blocks.push(VirBasicBlock {
                label: std::mem::take(&mut self.cur_label),
                statements: std::mem::take(&mut self.cur_stmts),
                terminator,
            });
            self.sealed = true;
        }
    }

    fn start_block(&mut self, label: String) {
        self.cur_label = label;
        self.cur_stmts.clear();
        self.sealed = false;
    }

    fn lower_block(
        &mut self,
        block: &Block,
        break_target: Option<&str>,
        continue_target: Option<&str>,
    ) -> bool {
        for stmt in &block.stmts {
            if self.lower_stmt(stmt, break_target, continue_target) {
                return true;
            }
        }
        false
    }

    fn lower_stmt(
        &mut self,
        stmt: &Stmt,
        break_target: Option<&str>,
        continue_target: Option<&str>,
    ) -> bool {
        match stmt {
            Stmt::Block(b) => self.lower_block(b, break_target, continue_target),
            Stmt::VarDecl { vars, .. } => {
                for (name, init) in vars {
                    if let Some(e) = init {
                        let v = self.lower_expr(e);
                        self.cur_stmts.push(VirStatement::Assign(name.clone(), v));
                    }
                }
                false
            }
            Stmt::Expr(e, _) => {
                self.lower_expr_effects(e);
                false
            }
            Stmt::If {
                cond,
                then_branch,
                else_branch,
                ..
            } => {
                let cond_v = self.lower_expr(cond);
                let then_lbl = self.fresh_label("if_then");
                let else_lbl = self.fresh_label("if_else");
                let merge_lbl = self.fresh_label("if_merge");

                let real_else = if else_branch.is_some() {
                    else_lbl.clone()
                } else {
                    merge_lbl.clone()
                };
                self.seal(VirTerminator::Branch {
                    guard: cond_v,
                    then_block: then_lbl.clone(),
                    else_block: real_else,
                });

                self.start_block(then_lbl);
                let then_term = self.lower_stmt(then_branch, break_target, continue_target);
                if !then_term {
                    self.seal(VirTerminator::Goto(merge_lbl.clone()));
                }

                let else_term = if let Some(eb) = else_branch {
                    self.start_block(else_lbl);
                    let et = self.lower_stmt(eb, break_target, continue_target);
                    if !et {
                        self.seal(VirTerminator::Goto(merge_lbl.clone()));
                    }
                    et
                } else {
                    false
                };

                if then_term && else_term {
                    true
                } else {
                    self.start_block(merge_lbl);
                    false
                }
            }
            Stmt::While { cond, body, .. } => {
                let hdr_lbl = self.fresh_label("while_hdr");
                let body_lbl = self.fresh_label("while_body");
                let exit_lbl = self.fresh_label("while_exit");

                self.seal(VirTerminator::Goto(hdr_lbl.clone()));
                self.start_block(hdr_lbl.clone());
                let cond_v = self.lower_expr(cond);
                self.seal(VirTerminator::Branch {
                    guard: cond_v,
                    then_block: body_lbl.clone(),
                    else_block: exit_lbl.clone(),
                });

                self.start_block(body_lbl);
                let bt = self.lower_stmt(body, Some(&exit_lbl), Some(&hdr_lbl));
                if !bt {
                    self.seal(VirTerminator::Goto(hdr_lbl));
                }

                self.start_block(exit_lbl);
                false
            }
            Stmt::DoWhile { body, cond, .. } => {
                let body_lbl = self.fresh_label("do_body");
                let cond_lbl = self.fresh_label("do_cond");
                let exit_lbl = self.fresh_label("do_exit");

                self.seal(VirTerminator::Goto(body_lbl.clone()));
                self.start_block(body_lbl.clone());
                let bt = self.lower_stmt(body, Some(&exit_lbl), Some(&cond_lbl));
                if !bt {
                    self.seal(VirTerminator::Goto(cond_lbl.clone()));
                }

                self.start_block(cond_lbl);
                let cond_v = self.lower_expr(cond);
                self.seal(VirTerminator::Branch {
                    guard: cond_v,
                    then_block: body_lbl,
                    else_block: exit_lbl.clone(),
                });

                self.start_block(exit_lbl);
                false
            }
            Stmt::For {
                init,
                cond,
                update,
                body,
                ..
            } => {
                if let Some(inits) = init {
                    for s in inits {
                        self.lower_stmt(s, break_target, continue_target);
                    }
                }
                let hdr_lbl = self.fresh_label("for_hdr");
                let body_lbl = self.fresh_label("for_body");
                let upd_lbl = self.fresh_label("for_upd");
                let exit_lbl = self.fresh_label("for_exit");

                self.seal(VirTerminator::Goto(hdr_lbl.clone()));
                self.start_block(hdr_lbl.clone());
                if let Some(ref c) = cond {
                    let cv = self.lower_expr(c);
                    self.seal(VirTerminator::Branch {
                        guard: cv,
                        then_block: body_lbl.clone(),
                        else_block: exit_lbl.clone(),
                    });
                } else {
                    self.seal(VirTerminator::Goto(body_lbl.clone()));
                }

                self.start_block(body_lbl);
                let bt = self.lower_stmt(body, Some(&exit_lbl), Some(&upd_lbl));
                if !bt {
                    self.seal(VirTerminator::Goto(upd_lbl.clone()));
                }

                self.start_block(upd_lbl);
                if let Some(ups) = update {
                    for u in ups {
                        self.lower_expr_effects(u);
                    }
                }
                self.seal(VirTerminator::Goto(hdr_lbl));

                self.start_block(exit_lbl);
                false
            }
            Stmt::ForEach { iterable, body, .. } => {
                let _ = self.lower_expr(iterable);
                let hdr_lbl = self.fresh_label("foreach_hdr");
                let exit_lbl = self.fresh_label("foreach_exit");
                self.seal(VirTerminator::Goto(hdr_lbl.clone()));
                self.start_block(hdr_lbl.clone());
                let bt = self.lower_stmt(body, Some(&exit_lbl), Some(&hdr_lbl));
                if !bt {
                    self.seal(VirTerminator::Goto(exit_lbl.clone()));
                }
                self.start_block(exit_lbl);
                false
            }
            Stmt::Switch { selector, cases, .. } => {
                let _ = self.lower_expr(selector);
                let merge_lbl = self.fresh_label("switch_exit");
                for c in cases {
                    for s in &c.stmts {
                        if self.lower_stmt(s, Some(&merge_lbl), continue_target) {
                            break;
                        }
                    }
                }
                if !self.sealed {
                    self.seal(VirTerminator::Goto(merge_lbl.clone()));
                }
                self.start_block(merge_lbl);
                false
            }
            Stmt::Return(opt_e, _) => {
                let rv = opt_e.as_ref().map(|e| self.lower_expr(e));
                self.seal(VirTerminator::Return(rv));
                true
            }
            Stmt::Throw(e, _) => {
                let _ = self.lower_expr(e);
                self.seal(VirTerminator::Unreachable);
                true
            }
            Stmt::Try {
                body,
                catches,
                finally_body,
                ..
            } => {
                let t = self.lower_block(body, break_target, continue_target);
                if t {
                    let cont_lbl = self.fresh_label("try_after");
                    self.start_block(cont_lbl);
                }
                for c in catches {
                    let catch_lbl = self.fresh_label("catch");
                    let next_lbl = self.fresh_label("catch_after");
                    self.seal(VirTerminator::Goto(catch_lbl.clone()));
                    self.start_block(catch_lbl);
                    let ct = self.lower_block(&c.body, break_target, continue_target);
                    if !ct {
                        self.seal(VirTerminator::Goto(next_lbl.clone()));
                    }
                    self.start_block(next_lbl);
                }
                if let Some(fin) = finally_body {
                    let ft = self.lower_block(fin, break_target, continue_target);
                    if ft {
                        return true;
                    }
                }
                false
            }
            Stmt::Using {
                init, expr, body, ..
            } => {
                if let Some(i) = init {
                    self.lower_stmt(i, break_target, continue_target);
                }
                if let Some(e) = expr {
                    let _ = self.lower_expr(e);
                }
                self.lower_stmt(body, break_target, continue_target)
            }
            Stmt::Lock {
                lock_expr, body, ..
            } => {
                let _ = self.lower_expr(lock_expr);
                let tok = self.fresh_tmp();
                self.cur_stmts.push(VirStatement::Acquire(tok.clone()));
                let bt = self.lower_block(body, break_target, continue_target);
                if !bt {
                    self.cur_stmts.push(VirStatement::Release(tok));
                }
                bt
            }
            Stmt::Break(_) => {
                if let Some(bt) = break_target {
                    self.seal(VirTerminator::Goto(bt.to_string()));
                    true
                } else {
                    false
                }
            }
            Stmt::Continue(_) => {
                if let Some(ct) = continue_target {
                    self.seal(VirTerminator::Goto(ct.to_string()));
                    true
                } else {
                    false
                }
            }
            Stmt::Empty(_) | Stmt::LocalFunction(_) => false,
        }
    }

    fn lower_expr_effects(&mut self, expr: &Expr) {
        match expr {
            Expr::Assign {
                op, target, value, ..
            } => {
                let rhs = self.lower_expr(value);
                if *op == AssignOp::DivAssign || *op == AssignOp::RemAssign {
                    self.cur_stmts.push(VirStatement::Assert(
                        VirExpr::Binary(
                            VirBinaryOp::Ne,
                            Box::new(rhs.clone()),
                            Box::new(VirExpr::ConstInt(0, 64)),
                        ),
                        DiagnosticKind::DivisionByZero,
                    ));
                }
                if let Expr::Ident(name, _) = &**target {
                    let final_rhs = match op {
                        AssignOp::Assign => rhs,
                        AssignOp::AddAssign => VirExpr::Binary(
                            VirBinaryOp::Add,
                            Box::new(VirExpr::Var(name.clone())),
                            Box::new(rhs),
                        ),
                        AssignOp::SubAssign => VirExpr::Binary(
                            VirBinaryOp::Sub,
                            Box::new(VirExpr::Var(name.clone())),
                            Box::new(rhs),
                        ),
                        AssignOp::MulAssign => VirExpr::Binary(
                            VirBinaryOp::Mul,
                            Box::new(VirExpr::Var(name.clone())),
                            Box::new(rhs),
                        ),
                        AssignOp::DivAssign => VirExpr::Binary(
                            VirBinaryOp::Div,
                            Box::new(VirExpr::Var(name.clone())),
                            Box::new(rhs),
                        ),
                        AssignOp::RemAssign => VirExpr::Binary(
                            VirBinaryOp::Rem,
                            Box::new(VirExpr::Var(name.clone())),
                            Box::new(rhs),
                        ),
                        AssignOp::BitAndAssign => VirExpr::Binary(
                            VirBinaryOp::BitAnd,
                            Box::new(VirExpr::Var(name.clone())),
                            Box::new(rhs),
                        ),
                        AssignOp::BitOrAssign => VirExpr::Binary(
                            VirBinaryOp::BitOr,
                            Box::new(VirExpr::Var(name.clone())),
                            Box::new(rhs),
                        ),
                        AssignOp::BitXorAssign => VirExpr::Binary(
                            VirBinaryOp::BitXor,
                            Box::new(VirExpr::Var(name.clone())),
                            Box::new(rhs),
                        ),
                        AssignOp::ShlAssign => VirExpr::Binary(
                            VirBinaryOp::Shl,
                            Box::new(VirExpr::Var(name.clone())),
                            Box::new(rhs),
                        ),
                        AssignOp::ShrAssign => VirExpr::Binary(
                            VirBinaryOp::Shr,
                            Box::new(VirExpr::Var(name.clone())),
                            Box::new(rhs),
                        ),
                        _ => rhs,
                    };
                    self.cur_stmts
                        .push(VirStatement::Assign(name.clone(), final_rhs));
                } else {
                    let _ = self.lower_expr(target);
                }
            }
            _ => {
                let _ = self.lower_expr(expr);
            }
        }
    }

    fn lower_expr(&mut self, expr: &Expr) -> VirExpr {
        match expr {
            Expr::Null(_) | Expr::Default(_, _) => VirExpr::ConstInt(0, 64),
            Expr::Bool(b, _) => VirExpr::ConstBool(*b),
            Expr::Int(v, _) => VirExpr::ConstInt(*v as i128, 64),
            Expr::Float(f, _) => VirExpr::ConstFloat(f.to_string()),
            Expr::StringLit(s, _) => VirExpr::Var(format!("__str_{}", s.len())),
            Expr::CharLit(c, _) => VirExpr::ConstInt((*c as u32) as i128, 16),
            Expr::Ident(name, _) => VirExpr::Var(name.clone()),
            Expr::This(_) => VirExpr::Var("this".to_string()),
            Expr::Base(_) => VirExpr::Var("base".to_string()),
            Expr::MemberAccess { target, member, .. } => {
                let t = self.lower_expr(target);
                if member == "Length" || member == "Count" {
                    if let VirExpr::Var(col) = t {
                        return VirExpr::Var(format!("{col}.{member}"));
                    }
                }
                VirExpr::Load {
                    mem_token: "heap".to_string(),
                    address: Box::new(t),
                    ty: VirType::Custom(member.clone()),
                }
            }
            Expr::MethodCall {
                target,
                method,
                args,
                ..
            } => {
                let mut vargs = Vec::new();
                if let Some(t) = target {
                    vargs.push(self.lower_expr(t));
                }
                for a in args {
                    vargs.push(self.lower_expr(a));
                }
                VirExpr::Call {
                    target: method.clone(),
                    args: vargs,
                }
            }
            Expr::ElementAccess { target, index, .. } => {
                let tgt_v = self.lower_expr(target);
                let idx_v = self.lower_expr(index);
                self.cur_stmts.push(VirStatement::Assert(
                    VirExpr::Binary(
                        VirBinaryOp::Ge,
                        Box::new(idx_v.clone()),
                        Box::new(VirExpr::ConstInt(0, 64)),
                    ),
                    DiagnosticKind::OutOfBounds,
                ));
                VirExpr::Load {
                    mem_token: "heap".to_string(),
                    address: Box::new(VirExpr::Binary(
                        VirBinaryOp::Add,
                        Box::new(tgt_v),
                        Box::new(idx_v),
                    )),
                    ty: VirType::Int(32),
                }
            }
            Expr::NewObject { ty, args, .. } => {
                let vargs = args.iter().map(|a| self.lower_expr(a)).collect();
                VirExpr::Call {
                    target: format!("new_{}", ty.name),
                    args: vargs,
                }
            }
            Expr::NewArray {
                dims, initializer, ..
            } => {
                let mut vargs = Vec::new();
                for d in dims {
                    let dv = self.lower_expr(d);
                    self.cur_stmts.push(VirStatement::Assert(
                        VirExpr::Binary(
                            VirBinaryOp::Ge,
                            Box::new(dv.clone()),
                            Box::new(VirExpr::ConstInt(0, 64)),
                        ),
                        DiagnosticKind::OutOfBounds,
                    ));
                    vargs.push(dv);
                }
                if let Some(inits) = initializer {
                    for a in inits {
                        vargs.push(self.lower_expr(a));
                    }
                }
                VirExpr::Call {
                    target: "new_array".to_string(),
                    args: vargs,
                }
            }
            Expr::Cast { expr: inner, .. } | Expr::AsCast { expr: inner, .. } => {
                self.lower_expr(inner)
            }
            Expr::IsPattern {
                expr: inner,
                is_negated,
                ..
            } => {
                let _ = self.lower_expr(inner);
                VirExpr::ConstBool(!*is_negated)
            }
            Expr::NullCoalescing { lhs, rhs, .. } => {
                let lv = self.lower_expr(lhs);
                let rv = self.lower_expr(rhs);
                VirExpr::Ite(
                    Box::new(VirExpr::Binary(
                        VirBinaryOp::Ne,
                        Box::new(lv.clone()),
                        Box::new(VirExpr::ConstInt(0, 64)),
                    )),
                    Box::new(lv),
                    Box::new(rv),
                )
            }
            Expr::Unary {
                op, expr: inner, ..
            } => {
                let v = self.lower_expr(inner);
                match op {
                    UnaryOp::Plus | UnaryOp::NullForgiving => v,
                    UnaryOp::Minus => VirExpr::Unary(VirUnaryOp::Neg, Box::new(v)),
                    UnaryOp::Not | UnaryOp::BitNot => VirExpr::Unary(VirUnaryOp::Not, Box::new(v)),
                    UnaryOp::PreInc | UnaryOp::PostInc => {
                        let next = VirExpr::Binary(
                            VirBinaryOp::Add,
                            Box::new(v.clone()),
                            Box::new(VirExpr::ConstInt(1, 64)),
                        );
                        if let Expr::Ident(name, _) = &**inner {
                            self.cur_stmts
                                .push(VirStatement::Assign(name.clone(), next.clone()));
                        }
                        if *op == UnaryOp::PreInc {
                            next
                        } else {
                            v
                        }
                    }
                    UnaryOp::PreDec | UnaryOp::PostDec => {
                        let next = VirExpr::Binary(
                            VirBinaryOp::Sub,
                            Box::new(v.clone()),
                            Box::new(VirExpr::ConstInt(1, 64)),
                        );
                        if let Expr::Ident(name, _) = &**inner {
                            self.cur_stmts
                                .push(VirStatement::Assign(name.clone(), next.clone()));
                        }
                        if *op == UnaryOp::PreDec {
                            next
                        } else {
                            v
                        }
                    }
                }
            }
            Expr::Binary {
                op, left, right, ..
            } => {
                let lv = self.lower_expr(left);
                let rv = self.lower_expr(right);
                if *op == BinaryOp::Div || *op == BinaryOp::Rem {
                    self.cur_stmts.push(VirStatement::Assert(
                        VirExpr::Binary(
                            VirBinaryOp::Ne,
                            Box::new(rv.clone()),
                            Box::new(VirExpr::ConstInt(0, 64)),
                        ),
                        DiagnosticKind::DivisionByZero,
                    ));
                }
                let vop = match op {
                    BinaryOp::Add => VirBinaryOp::Add,
                    BinaryOp::Sub => VirBinaryOp::Sub,
                    BinaryOp::Mul => VirBinaryOp::Mul,
                    BinaryOp::Div => VirBinaryOp::Div,
                    BinaryOp::Rem => VirBinaryOp::Rem,
                    BinaryOp::Eq => VirBinaryOp::Eq,
                    BinaryOp::Ne => VirBinaryOp::Ne,
                    BinaryOp::Lt => VirBinaryOp::Lt,
                    BinaryOp::Le => VirBinaryOp::Le,
                    BinaryOp::Gt => VirBinaryOp::Gt,
                    BinaryOp::Ge => VirBinaryOp::Ge,
                    BinaryOp::And => VirBinaryOp::And,
                    BinaryOp::Or => VirBinaryOp::Or,
                    BinaryOp::BitAnd => VirBinaryOp::BitAnd,
                    BinaryOp::BitOr => VirBinaryOp::BitOr,
                    BinaryOp::BitXor => VirBinaryOp::BitXor,
                    BinaryOp::Shl => VirBinaryOp::Shl,
                    BinaryOp::Shr => VirBinaryOp::Shr,
                };
                VirExpr::Binary(vop, Box::new(lv), Box::new(rv))
            }
            Expr::Ternary {
                cond,
                then_expr,
                else_expr,
                ..
            } => VirExpr::Ite(
                Box::new(self.lower_expr(cond)),
                Box::new(self.lower_expr(then_expr)),
                Box::new(self.lower_expr(else_expr)),
            ),
            Expr::Assign { target, .. } => {
                self.lower_expr_effects(expr);
                self.lower_expr(target)
            }
            Expr::Tuple(parts, _) => {
                let last = parts.last().map(|p| self.lower_expr(p));
                last.unwrap_or(VirExpr::ConstInt(0, 64))
            }
            Expr::Range { start, end, .. } => {
                if let Some(s) = start {
                    let _ = self.lower_expr(s);
                }
                if let Some(e) = end {
                    self.lower_expr(e)
                } else {
                    VirExpr::ConstInt(0, 64)
                }
            }
            Expr::ThrowExpr(e, _) => {
                let _ = self.lower_expr(e);
                VirExpr::ConstInt(0, 64)
            }
            Expr::Lambda { .. } => VirExpr::ConstInt(0, 64),
        }
    }
}
