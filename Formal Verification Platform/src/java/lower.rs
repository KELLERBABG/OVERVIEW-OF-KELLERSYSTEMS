#![allow(dead_code, unused_variables, unused_imports, private_interfaces)]

//! Verification analysis and lowering engine for Java source code.
//!
//! Verifies 5 critical defect classes:
//! 1. `java-npe`: Null pointer dereferences without null checks.
//! 2. `java-array-oob`: Array indexing without bounds check.
//! 3. `java-div-by-zero`: Integer division/modulo by zero without guard.
//! 4. `java-class-cast`: Downcast without preceding instanceof guard.
//! 5. `java-negative-array-size`: Array creation with potentially negative dimension.

use crate::java::ast::*;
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

#[derive(Debug, Clone, PartialEq)]
pub enum NullState {
    DefinitelyNull,
    DefinitelyNonNull,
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
            if self.is_constant() && self.min == 0 || other.is_constant() && other.min == 0 {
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
    pub length_intervals: HashMap<String, Interval>,
    pub loop_bounds: HashMap<String, String>, // loop_var -> array_name
    pub guarded_bounds: HashSet<(String, String)>, // (index_var, array_name)
    pub instanceof_guards: HashSet<(String, String)>, // (var_name, TargetType)
    pub guarded_non_zero: HashSet<String>,
    pub guarded_non_null: HashSet<String>,
    pub guarded_non_neg: HashSet<String>,
    pub known_classes: HashSet<String>,
    pub class_fields: HashSet<String>,
    pub local_vars: HashSet<String>,
    pub var_types: HashMap<String, String>,
    pub path_assumptions: Vec<(VirExpr, Vec<String>, bool)>, // (expr, vars, has_const)
    pub length_rel_assumptions: Vec<(String, VirExpr, Vec<String>)>, // (arr_name, expr, vars)
    pub len_aliases: HashMap<String, String>, // len_var -> array/collection name
}

impl Env {
    pub fn new() -> Self {
        let mut known_classes = HashSet::new();
        // Common standard Java classes to recognize static method/field accesses
        for c in &[
            "Math",
            "Arrays",
            "Collections",
            "System",
            "Integer",
            "Long",
            "Double",
            "Float",
            "Boolean",
            "Character",
            "Byte",
            "Short",
            "String",
            "Objects",
            "UUID",
            "Pattern",
            "Optional",
            "Files",
            "Paths",
            "Stream",
            "List",
            "Map",
            "Set",
            "Enum",
            "Thread",
            "Runtime",
            "Class",
            "BigInteger",
            "BigDecimal",
        ] {
            known_classes.insert(c.to_string());
        }

        Self {
            null_states: HashMap::new(),
            intervals: HashMap::new(),
            array_sizes: HashMap::new(),
            length_intervals: HashMap::new(),
            loop_bounds: HashMap::new(),
            guarded_bounds: HashSet::new(),
            instanceof_guards: HashSet::new(),
            guarded_non_zero: HashSet::new(),
            guarded_non_null: HashSet::new(),
            guarded_non_neg: HashSet::new(),
            known_classes,
            class_fields: HashSet::new(),
            local_vars: HashSet::new(),
            var_types: HashMap::new(),
            path_assumptions: Vec::new(),
            length_rel_assumptions: Vec::new(),
            len_aliases: HashMap::new(),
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
    unit_types: Vec<TypeDecl>,
    java_guard_exprs: HashMap<String, (Vec<String>, Expr)>,
    record_obligations: bool,
    active_type_inits: HashSet<String>,
    /// Type parameters of the enclosing generic type/method: a cast to one of them is
    /// erased to its erasure and cannot throw a ClassCastException.
    type_params_in_scope: HashSet<String>,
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
            unit_types: Vec::new(),
            java_guard_exprs: HashMap::new(),
            record_obligations: true,
            type_params_in_scope: HashSet::new(),
            active_type_inits: HashSet::new(),
        }
    }

    pub fn verify_unit(&mut self, unit: &CompilationUnit) -> LowerResult {
        let mut base_env = Env::new();
        self.unit_types.clear();

        // Collect declared type names
        for t in &unit.types {
            self.collect_type_names(t, &mut base_env);
        }

        // Pass 1: lower methods and constructors to VIR and build interprocedural summaries
        let vir_funcs = lower_unit_to_vir(unit);
        self.summaries = crate::vir::interproc::ProgramSummaries::from_functions(&vir_funcs);
        self.java_guard_exprs.clear();
        enrich_java_summaries(unit, &mut self.summaries, &mut self.java_guard_exprs);

        // Pass 2: verify types/methods using interprocedural summaries & field invariants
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

    fn collect_type_names(&mut self, ty: &TypeDecl, env: &mut Env) {
        env.known_classes.insert(ty.name.clone());
        self.unit_types.push(ty.clone());
        for nested in &ty.nested_types {
            self.collect_type_names(nested, env);
        }
    }

    fn verify_type(&mut self, ty: &TypeDecl, base_env: &Env) {
        let decl_env = self.build_decl_env(ty, base_env);
        let type_env = self.build_type_env(ty, &decl_env);

        let saved_tparams = std::mem::take(&mut self.type_params_in_scope);
        self.type_params_in_scope = ty.type_params.iter().cloned().collect();
        for m in &ty.methods {
            self.verify_method(m, &type_env);
        }
        for c in &ty.constructors {
            self.verify_constructor(c, &decl_env);
        }
        self.type_params_in_scope = saved_tparams;
        for nested in &ty.nested_types {
            self.verify_type(nested, base_env);
        }
    }

    fn build_decl_env(&self, ty: &TypeDecl, base_env: &Env) -> Env {
        let mut env = base_env.clone();
        for f in &ty.fields {
            env.class_fields.insert(f.name.clone());
            let key = format!("this.{}", f.name);
            env.var_types.insert(key.clone(), f.ty.name.clone());
            if f.ty.is_reference() {
                if let Some(ref init_expr) = f.init {
                    self.apply_ref_init(&key, init_expr, &mut env);
                } else {
                    env.null_states.insert(key, NullState::Unknown);
                }
            } else if let Some(ref init_expr) = f.init {
                let iv = self.eval_expr_interval(init_expr, &env);
                set_var_interval(&key, iv, &mut env);
            } else {
                env.intervals.insert(key, Interval::unknown());
            }
        }
        env
    }

    fn build_type_env(&mut self, ty: &TypeDecl, decl_env: &Env) -> Env {
        let mut ctor_envs: Vec<Env> = Vec::new();
        let saved_record = self.record_obligations;
        self.record_obligations = false;
        for ctor in &ty.constructors {
            let Some(ref body) = ctor.body else {
                continue;
            };
            let mut cenv = decl_env.clone();
            for p in &ctor.params {
                cenv.local_vars.insert(p.name.clone());
                cenv.var_types.insert(p.name.clone(), p.ty.name.clone());
                if p.ty.is_reference() {
                    cenv.null_states.insert(p.name.clone(), NullState::Unknown);
                    if p.ty.array_dims > 0 {
                        cenv.array_sizes.insert(p.name.clone(), None);
                    }
                } else {
                    cenv.intervals.insert(p.name.clone(), Interval::unknown());
                }
            }
            let _ = self.verify_block(body, &mut cenv);
            let unconditionally_throws = matches!(body.stmts.last(), Some(Stmt::Throw(_, _)));
            if !unconditionally_throws {
                ctor_envs.push(cenv);
            }
        }
        self.record_obligations = saved_record;

        // Framework-guaranteed setup: JUnit runs every `@BeforeEach` (and JUnit 4's
        // `@Before` / a xUnit-style `setUp`) before each test method, so a field a setup
        // method assigns a value to is not null inside the tests that follow it.
        let mut setup_envs: Vec<Env> = Vec::new();
        let saved_record = self.record_obligations;
        self.record_obligations = false;
        for m in &ty.methods {
            let is_setup = m.modifiers.iter().any(|x| {
                x == "@BeforeEach" || x == "@Before" || x == "@BeforeAll" || x == "@BeforeClass"
            }) || m.name.eq_ignore_ascii_case("setup");
            if !is_setup {
                continue;
            }
            let Some(ref body) = m.body else { continue };
            let mut senv = decl_env.clone();
            for p in &m.params {
                senv.local_vars.insert(p.name.clone());
                senv.var_types.insert(p.name.clone(), p.ty.name.clone());
                if p.ty.is_reference() {
                    senv.null_states.insert(p.name.clone(), NullState::Unknown);
                }
            }
            let _ = self.verify_block(body, &mut senv);
            setup_envs.push(senv);
        }
        self.record_obligations = saved_record;

        let mut type_env = decl_env.clone();
        if !setup_envs.is_empty() {
            for f in &ty.fields {
                let key = format!("this.{}", f.name);
                if !f.ty.is_reference() {
                    continue;
                }
                let setup_non_null = setup_envs.iter().all(|se| {
                    se.null_states.get(&key) == Some(&NullState::DefinitelyNonNull)
                        || se.guarded_non_null.contains(&key)
                });
                if setup_non_null {
                    type_env
                        .null_states
                        .insert(key.clone(), NullState::DefinitelyNonNull);
                    type_env.guarded_non_null.insert(key);
                }
            }
        }
        if !ctor_envs.is_empty() {
            for f in &ty.fields {
                let key = format!("this.{}", f.name);
                if f.ty.is_reference() {
                    let all_non_null = ctor_envs.iter().all(|ce| {
                        ce.guarded_non_null.contains(&key)
                            || ce.null_states.get(&key) == Some(&NullState::DefinitelyNonNull)
                    });
                    let all_null = ctor_envs
                        .iter()
                        .all(|ce| ce.null_states.get(&key) == Some(&NullState::DefinitelyNull));
                    if all_non_null {
                        type_env
                            .null_states
                            .insert(key.clone(), NullState::DefinitelyNonNull);
                        type_env.guarded_non_null.insert(key.clone());
                    } else if all_null {
                        type_env
                            .null_states
                            .insert(key.clone(), NullState::DefinitelyNull);
                        type_env.guarded_non_null.remove(&key);
                    } else {
                        type_env.null_states.insert(key.clone(), NullState::Unknown);
                        type_env.guarded_non_null.remove(&key);
                    }

                    if f.ty.array_dims > 0 {
                        let first_sz = ctor_envs.first().and_then(|ce| ce.array_sizes.get(&key)).cloned();
                        let same_const_sz = matches!(first_sz, Some(Some(_)))
                            && ctor_envs
                                .iter()
                                .all(|ce| ce.array_sizes.get(&key).cloned() == first_sz);
                        if same_const_sz {
                            if let Some(sz) = first_sz {
                                type_env.array_sizes.insert(key.clone(), sz);
                            }
                        } else {
                            type_env.array_sizes.remove(&key);
                            let mut joined_len: Option<Interval> = None;
                            let mut all_have_len = true;
                            for ce in &ctor_envs {
                                let liv = match ce.array_sizes.get(&key) {
                                    Some(Some(sz)) => Some(Interval::point(*sz as i64)),
                                    _ => ce.length_intervals.get(&key).cloned(),
                                };
                                if let Some(iv) = liv {
                                    joined_len = Some(match joined_len {
                                        Some(cur) => cur.union(&iv),
                                        None => iv,
                                    });
                                } else {
                                    all_have_len = false;
                                    break;
                                }
                            }
                            if all_have_len {
                                if let Some(liv) = joined_len {
                                    type_env.length_intervals.insert(key.clone(), liv);
                                }
                            }
                        }
                    }
                } else {
                    let mut joined_iv: Option<Interval> = None;
                    for ce in &ctor_envs {
                        let iv = ce
                            .intervals
                            .get(&key)
                            .cloned()
                            .unwrap_or_else(Interval::unknown);
                        joined_iv = Some(match joined_iv {
                            Some(cur) => cur.union(&iv),
                            None => iv,
                        });
                    }
                    let final_iv = joined_iv.unwrap_or_else(Interval::unknown);
                    invalidate_numeric_var(&key, &mut type_env);
                    set_var_interval(&key, final_iv, &mut type_env);
                    if ctor_envs.iter().all(|ce| ce.guarded_non_zero.contains(&key)) {
                        type_env.guarded_non_zero.insert(key.clone());
                    }
                    if ctor_envs.iter().all(|ce| ce.guarded_non_neg.contains(&key)) {
                        type_env.guarded_non_neg.insert(key.clone());
                    }
                }
            }

            if ctor_envs.len() == 1 {
                let ce = &ctor_envs[0];
                for (arr, expr, vars) in &ce.length_rel_assumptions {
                    if arr.starts_with("this.") && vars.iter().all(|v| v.starts_with("this.")) {
                        type_env
                            .length_rel_assumptions
                            .push((arr.clone(), expr.clone(), vars.clone()));
                    }
                }
                for (expr, vars, has_const) in &ce.path_assumptions {
                    if !vars.is_empty() && vars.iter().all(|v| v.starts_with("this.")) {
                        type_env
                            .path_assumptions
                            .push((expr.clone(), vars.clone(), *has_const));
                    }
                }
            }
        }

        let (nulled_fields, mutated_fields) =
            collect_method_field_mutations(ty, &type_env.class_fields);
        for f in &ty.fields {
            if f.modifiers.iter().any(|m| m == "final") {
                continue;
            }
            let key = format!("this.{}", f.name);
            if f.ty.is_reference() {
                if nulled_fields.contains(&f.name) {
                    type_env.null_states.insert(key.clone(), NullState::Unknown);
                    type_env.guarded_non_null.remove(&key);
                }
                if mutated_fields.contains(&f.name) {
                    type_env.array_sizes.remove(&key);
                    type_env.length_intervals.remove(&key);
                    type_env
                        .length_rel_assumptions
                        .retain(|(arr, _, _)| arr != &key);
                }
            } else if mutated_fields.contains(&f.name) {
                invalidate_numeric_var(&key, &mut type_env);
                type_env.intervals.insert(key.clone(), Interval::unknown());
            }
        }

        type_env
    }

    fn verify_method(&mut self, method: &MethodDecl, base_env: &Env) {
        let saved_tparams = self.type_params_in_scope.clone();
        for tp in &method.type_params {
            self.type_params_in_scope.insert(tp.clone());
        }
        self.functions_lowered += 1;
        self.vir_functions.push(lower_method_to_vir(method));
        let Some(ref body) = method.body else {
            return;
        };

        let mut env = base_env.clone();

        // Parameters
        for p in &method.params {
            env.local_vars.insert(p.name.clone());
            env.var_types.insert(p.name.clone(), p.ty.name.clone());
            if p.ty.is_reference() {
                env.null_states.insert(p.name.clone(), NullState::Unknown);
                if p.ty.array_dims > 0 {
                    env.array_sizes.insert(p.name.clone(), None);
                }
            } else {
                env.intervals.insert(p.name.clone(), Interval::unknown());
            }
        }

        self.verify_block(body, &mut env);
        self.type_params_in_scope = saved_tparams;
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
            env.var_types.insert(p.name.clone(), p.ty.name.clone());
            if p.ty.is_reference() {
                env.null_states.insert(p.name.clone(), NullState::Unknown);
                if p.ty.array_dims > 0 {
                    env.array_sizes.insert(p.name.clone(), None);
                }
            } else {
                env.intervals.insert(p.name.clone(), Interval::unknown());
            }
        }

        self.verify_block(body, &mut env);
    }

    fn verify_block(&mut self, block: &Block, env: &mut Env) -> bool {
        let saved_locals = env.local_vars.clone();
        for stmt in &block.stmts {
            let terminates = self.verify_stmt(stmt, env);
            if terminates {
                env.local_vars = saved_locals;
                return true;
            }
        }
        env.local_vars = saved_locals;
        false
    }

    /// Verifies a statement. Returns true if execution definitely terminates (return/throw).
    fn verify_stmt(&mut self, stmt: &Stmt, env: &mut Env) -> bool {
        match stmt {
            Stmt::Block(b) => self.verify_block(b, env),

            Stmt::Expr(e, _) => {
                self.check_expr(e, env);
                false
            }

            Stmt::VarDecl { ty, vars, .. } => {
                for (name, init) in vars {
                    env.local_vars.insert(name.clone());
                    env.var_types.insert(name.clone(), ty.name.clone());
                    invalidate_var(name, env);
                    if let Some(init_expr) = init {
                        self.check_expr(init_expr, env);
                        if ty.is_reference() {
                            self.apply_ref_init(name, init_expr, env);
                        } else {
                            let iv = self.eval_expr_interval(init_expr, env);
                            set_var_interval(name, iv, env);
                            if let Some(arr_target) = extract_java_len_target(init_expr, env, false) {
                                env.len_aliases.insert(name.clone(), arr_target);
                            }
                            if self.is_expr_non_zero(init_expr, env) {
                                env.guarded_non_zero.insert(name.clone());
                            }
                        }
                    } else if ty.is_reference() {
                        env.null_states.insert(name.clone(), NullState::Unknown);
                    } else {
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
                self.extract_guards(cond, true, &mut then_env);
                let then_terminates = self.verify_stmt(then_branch, &mut then_env);

                let mut else_terminates = false;
                let mut else_env = env.clone();
                if let Some(else_stmt) = else_branch {
                    self.extract_guards(cond, false, &mut else_env);
                    else_terminates = self.verify_stmt(else_stmt, &mut else_env);
                } else {
                    self.extract_guards(cond, false, &mut else_env);
                }

                // If one branch definitely terminates (e.g. if (x == null) return;),
                // the inverse guards apply to the subsequent statements.
                if then_terminates && !else_terminates {
                    *env = else_env;
                } else if !then_terminates && else_terminates {
                    *env = then_env;
                } else if !then_terminates && !else_terminates {
                    let mut modified = collect_modified_vars_stmt(then_branch);
                    if let Some(else_stmt) = else_branch {
                        for (v, kind) in collect_modified_vars_stmt(else_stmt) {
                            modified.entry(v).or_insert(kind);
                        }
                    }
                    for raw_v in modified.keys() {
                        let v = resolve_raw_key(raw_v, env);
                        invalidate_var(&v, env);
                        let t_iv = then_env
                            .intervals
                            .get(&v)
                            .cloned()
                            .unwrap_or_else(Interval::unknown);
                        let e_iv = else_env
                            .intervals
                            .get(&v)
                            .cloned()
                            .unwrap_or_else(Interval::unknown);
                        set_var_interval(&v, t_iv.union(&e_iv), env);

                        let t_ns = then_env.null_states.get(&v).cloned();
                        let e_ns = else_env.null_states.get(&v).cloned();
                        if matches!(
                            (&t_ns, &e_ns),
                            (Some(NullState::DefinitelyNonNull), Some(NullState::DefinitelyNonNull))
                        ) || (then_env.guarded_non_null.contains(&v)
                            && else_env.guarded_non_null.contains(&v))
                        {
                            env.null_states
                                .insert(v.clone(), NullState::DefinitelyNonNull);
                            env.guarded_non_null.insert(v.clone());
                        } else if matches!(
                            (&t_ns, &e_ns),
                            (Some(NullState::DefinitelyNull), Some(NullState::DefinitelyNull))
                        ) {
                            env.null_states.insert(v.clone(), NullState::DefinitelyNull);
                        }

                        if then_env.guarded_non_zero.contains(&v)
                            && else_env.guarded_non_zero.contains(&v)
                        {
                            env.guarded_non_zero.insert(v.clone());
                        }
                        if then_env.guarded_non_neg.contains(&v)
                            && else_env.guarded_non_neg.contains(&v)
                        {
                            env.guarded_non_neg.insert(v.clone());
                        }

                        match (
                            then_env.array_sizes.get(&v),
                            else_env.array_sizes.get(&v),
                        ) {
                            (Some(Some(s1)), Some(Some(s2))) if s1 == s2 => {
                                env.array_sizes.insert(v.clone(), Some(*s1));
                            }
                            (Some(Some(s1)), Some(Some(s2))) => {
                                let min = (*s1 as i64).min(*s2 as i64);
                                let max = (*s1 as i64).max(*s2 as i64);
                                env.length_intervals
                                    .insert(v.clone(), Interval::new(min, max));
                            }
                            _ => {
                                let t_liv = then_env.length_intervals.get(&v).cloned().or_else(|| {
                                    then_env
                                        .array_sizes
                                        .get(&v)
                                        .and_then(|s| s.map(|sz| Interval::point(sz as i64)))
                                });
                                let e_liv = else_env.length_intervals.get(&v).cloned().or_else(|| {
                                    else_env
                                        .array_sizes
                                        .get(&v)
                                        .and_then(|s| s.map(|sz| Interval::point(sz as i64)))
                                });
                                if let (Some(tl), Some(el)) = (t_liv, e_liv) {
                                    env.length_intervals.insert(v.clone(), tl.union(&el));
                                }
                            }
                        }
                    }
                }

                then_terminates && else_terminates
            }

            Stmt::While { cond, body, .. } => {
                let raw_modified = collect_modified_vars_stmt(body);
                let modified = resolve_modified_map(&raw_modified, env);
                let mut body_env = env.clone();
                widen_modified_vars(&modified, &mut body_env);
                self.check_expr(cond, &mut body_env);
                self.extract_loop_bounds(cond, &mut body_env);
                self.extract_guards(cond, true, &mut body_env);
                self.verify_stmt(body, &mut body_env);
                widen_after_loop(&modified, &body_env, env);
                if !stmt_has_break(body) {
                    self.extract_guards(cond, false, env);
                }
                false
            }

            Stmt::DoWhile { body, cond, .. } => {
                let raw_modified = collect_modified_vars_stmt(body);
                let modified = resolve_modified_map(&raw_modified, env);
                let mut body_env = env.clone();
                widen_modified_vars(&modified, &mut body_env);
                self.verify_stmt(body, &mut body_env);
                self.check_expr(cond, &mut body_env);
                widen_after_loop(&modified, &body_env, env);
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

                let mut raw_modified = collect_modified_vars_stmt(body);
                if let Some(updates) = update {
                    for u in updates {
                        collect_modified_vars_expr(u, &mut raw_modified);
                    }
                }
                let mut modified = resolve_modified_map(&raw_modified, &for_env);
                widen_modified_vars(&modified, &mut for_env);

                // Detect for (int i = 0; i < arr.length; i++)
                if let Some(ref c) = cond {
                    self.check_expr(c, &mut for_env);
                    self.extract_loop_bounds(c, &mut for_env);
                    self.extract_guards(c, true, &mut for_env);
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
                        self.extract_guards(c, false, env);
                    }
                }
                false
            }

            Stmt::ForEach {
                var_name,
                var_ty,
                iterable,
                body,
                ..
            } => {
                self.check_expr(iterable, env);
                let mut body_env = env.clone();
                body_env.local_vars.insert(var_name.clone());
                body_env.var_types.insert(var_name.clone(), var_ty.name.clone());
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
                resources,
                body,
                catches,
                finally_body,
                ..
            } => {
                let mut try_env = env.clone();
                for r in resources {
                    self.verify_stmt(r, &mut try_env);
                }
                self.verify_block(body, &mut try_env);

                for c in catches {
                    let mut catch_env = env.clone();
                    catch_env.local_vars.insert(c.param_name.clone());
                    catch_env
                        .null_states
                        .insert(c.param_name.clone(), NullState::DefinitelyNonNull);
                    catch_env.guarded_non_null.insert(c.param_name.clone());
                    self.verify_block(&c.body, &mut catch_env);
                }

                if let Some(fin) = finally_body {
                    self.verify_block(fin, env);
                }
                false
            }

            Stmt::Assert { cond, msg, .. } => {
                self.check_expr(cond, env);
                if let Some(m) = msg {
                    self.check_expr(m, env);
                }
                self.extract_guards(cond, true, env);
                false
            }

            Stmt::Synchronized { lock, body, .. } => {
                self.check_npe_obligation(lock, block_or_expr_line(lock), env);
                self.check_expr(lock, env);
                self.verify_block(body, env);
                false
            }

            Stmt::Break(_, _) | Stmt::Continue(_, _) | Stmt::Empty(_) => false,
        }
    }

    fn apply_ref_init(&self, key: &str, init_expr: &Expr, env: &mut Env) {
        match init_expr {
            Expr::Null(_) => {
                env.null_states
                    .insert(key.to_string(), NullState::DefinitelyNull);
                env.guarded_non_null.remove(key);
            }
            Expr::NewObject { ty, args, .. } => {
                env.null_states
                    .insert(key.to_string(), NullState::DefinitelyNonNull);
                env.guarded_non_null.insert(key.to_string());
                env.var_types.insert(key.to_string(), ty.name.clone());
                self.propagate_new_object_fields(key, &ty.name, args, env);
            }
            Expr::NewArray {
                dims, initializer, ..
            } => {
                env.null_states
                    .insert(key.to_string(), NullState::DefinitelyNonNull);
                env.guarded_non_null.insert(key.to_string());
                if let Some(first_dim) = dims.first() {
                    let dim_iv = self.eval_expr_interval(first_dim, env);
                    if dim_iv.is_constant() && dim_iv.min >= 0 {
                        env.array_sizes
                            .insert(key.to_string(), Some(dim_iv.min as usize));
                        env.length_intervals
                            .insert(key.to_string(), Interval::point(dim_iv.min));
                    } else {
                        if dim_iv.min >= 0 {
                            env.length_intervals
                                .insert(key.to_string(), Interval::new(dim_iv.min, dim_iv.max));
                        }
                        record_array_len_relation(key, first_dim, env);
                    }
                } else if let Some(inits) = initializer {
                    env.array_sizes.insert(key.to_string(), Some(inits.len()));
                    env.length_intervals
                        .insert(key.to_string(), Interval::point(inits.len() as i64));
                }
            }
            Expr::StringLit(_, _) => {
                env.null_states
                    .insert(key.to_string(), NullState::DefinitelyNonNull);
                env.guarded_non_null.insert(key.to_string());
            }
            Expr::Ident(_, _) | Expr::FieldAccess { .. } => {
                if let Some(other_key) = expr_path_key(init_expr, env) {
                    if let Some(st) = env.null_states.get(&other_key).cloned() {
                        env.null_states.insert(key.to_string(), st);
                    }
                    if env.guarded_non_null.contains(&other_key) {
                        env.guarded_non_null.insert(key.to_string());
                    } else {
                        env.guarded_non_null.remove(key);
                    }
                    if let Some(sz) = env.array_sizes.get(&other_key).cloned() {
                        env.array_sizes.insert(key.to_string(), sz);
                    }
                    if let Some(liv) = env.length_intervals.get(&other_key).cloned() {
                        env.length_intervals.insert(key.to_string(), liv);
                    }
                }
            }
            Expr::MethodCall {
                target,
                method,
                args,
                ..
            } => {
                if is_objects_require_non_null(target.as_deref(), method, args)
                    || is_known_non_null_method(method)
                {
                    env.null_states
                        .insert(key.to_string(), NullState::DefinitelyNonNull);
                    env.guarded_non_null.insert(key.to_string());
                    if is_objects_require_non_null(target.as_deref(), method, args) {
                        if let Some(first_arg) = args.first() {
                            if let Some(arg_key) = expr_path_key(first_arg, env) {
                                if let Some(sz) = env.array_sizes.get(&arg_key).cloned() {
                                    env.array_sizes.insert(key.to_string(), sz);
                                }
                                if let Some(liv) = env.length_intervals.get(&arg_key).cloned() {
                                    env.length_intervals.insert(key.to_string(), liv);
                                }
                            }
                        }
                    }
                } else {
                    env.null_states
                        .insert(key.to_string(), NullState::DefinitelyNonNull);
                    env.guarded_non_null.insert(key.to_string());
                }
            }
            _ => {
                env.null_states
                    .insert(key.to_string(), NullState::DefinitelyNonNull);
                env.guarded_non_null.insert(key.to_string());
            }
        }
    }

    fn propagate_new_object_fields(
        &self,
        obj_key: &str,
        class_name: &str,
        _args: &[Expr],
        env: &mut Env,
    ) {
        if self.active_type_inits.contains(class_name) {
            return;
        }
        let Some(ty_decl) = self.unit_types.iter().find(|t| t.name == class_name) else {
            return;
        };
        let mut dummy = Verifier::new(&self.file_path);
        dummy.summaries = self.summaries.clone();
        dummy.unit_types = self.unit_types.clone();
        dummy.java_guard_exprs = self.java_guard_exprs.clone();
        dummy.record_obligations = false;
        dummy.active_type_inits = self.active_type_inits.clone();
        dummy.active_type_inits.insert(class_name.to_string());
        let mut base_env = Env::new();
        base_env.known_classes = env.known_classes.clone();
        let decl_env = dummy.build_decl_env(ty_decl, &base_env);
        let ty_env = dummy.build_type_env(ty_decl, &decl_env);
        for field in &ty_decl.fields {
            let fname = &field.name;
            let this_fkey = format!("this.{fname}");
            let target_fkey = format!("{obj_key}.{fname}");
            if let Some(ns) = ty_env.null_states.get(&this_fkey).cloned() {
                env.null_states.insert(target_fkey.clone(), ns);
            }
            if ty_env.guarded_non_null.contains(&this_fkey) {
                env.guarded_non_null.insert(target_fkey.clone());
            }
            if let Some(iv) = ty_env.intervals.get(&this_fkey).cloned() {
                set_var_interval(&target_fkey, iv, env);
            }
            if ty_env.guarded_non_zero.contains(&this_fkey) {
                env.guarded_non_zero.insert(target_fkey.clone());
            }
            if ty_env.guarded_non_neg.contains(&this_fkey) {
                env.guarded_non_neg.insert(target_fkey.clone());
            }
            if let Some(sz) = ty_env.array_sizes.get(&this_fkey).cloned() {
                env.array_sizes.insert(target_fkey.clone(), sz);
            }
            if let Some(liv) = ty_env.length_intervals.get(&this_fkey).cloned() {
                env.length_intervals.insert(target_fkey.clone(), liv);
            }
        }
    }

    fn lookup_method_summary(
        &self,
        target: Option<&Expr>,
        method: &str,
        env: &Env,
    ) -> Option<&crate::vir::interproc::FunctionSummary> {
        let allow = match target {
            None => true,
            Some(Expr::This(_)) => true,
            Some(Expr::Ident(id, _)) => {
                !env.local_vars.contains(id) && env.known_classes.contains(id)
            }
            _ => false,
        };
        if allow {
            self.summaries.summaries.get(method)
        } else {
            None
        }
    }

    fn is_expr_non_zero(&self, expr: &Expr, env: &Env) -> bool {
        if let Some(c) = get_int_constant(expr) {
            return c != 0;
        }
        if let Some(key) = expr_path_key(expr, env) {
            if env.guarded_non_zero.contains(&key) {
                return true;
            }
        }
        if let Expr::MethodCall { target, method, .. } = expr {
            if let Some(sum) = self.lookup_method_summary(target.as_deref(), method, env) {
                if sum.non_zero_return {
                    return true;
                }
            }
        }
        let iv = self.eval_expr_interval(expr, env);
        !iv.contains_zero()
    }

    // ─── EXPRESSION CHECKING & OBLIGATION DISPATCH ───────────────────────────

    pub fn check_expr(&mut self, expr: &Expr, env: &mut Env) {
        match expr {
            Expr::Null(_)
            | Expr::Bool(_, _)
            | Expr::Int(_, _)
            | Expr::Float(_, _)
            | Expr::StringLit(_, _)
            | Expr::CharLit(_, _)
            | Expr::ClassLiteral(_, _)
            | Expr::This(_)
            | Expr::Super(_)
            | Expr::Ident(_, _) => {}

            Expr::FieldAccess {
                target,
                field,
                line,
            } => {
                if field == "length" {
                    // Array length access: arr.length
                    self.check_npe_obligation(target, *line, env);
                } else {
                    self.check_npe_obligation(target, *line, env);
                }
                self.check_expr(target, env);
            }

            Expr::MethodCall {
                target,
                method,
                args,
                line,
            } => {
                if let Some(t) = target {
                    self.check_npe_obligation(t, *line, env);
                    self.check_expr(t, env);

                    // Objects.requireNonNull(x) pattern (1 or more args)
                    if is_objects_require_non_null(Some(t), method, args) {
                        if let Some(first_arg) = args.first() {
                            if let Some(key) = expr_path_key(first_arg, env) {
                                env.guarded_non_null.insert(key.clone());
                                env.null_states
                                    .insert(key, NullState::DefinitelyNonNull);
                            }
                            if let Expr::FieldAccess {
                                target: obj_target, ..
                            } = first_arg
                            {
                                if let Some(obj_key) = expr_path_key(obj_target, env) {
                                    env.guarded_non_null.insert(obj_key.clone());
                                    env.null_states
                                        .insert(obj_key, NullState::DefinitelyNonNull);
                                }
                            }
                        }
                    }
                }

                for arg in args {
                    self.check_expr(arg, env);
                }
            }

            Expr::ArrayAccess { array, index, line } => {
                // Obligation 1: NPE on array
                self.check_npe_obligation(array, *line, env);
                // Obligation 2: Array bounds on index
                self.check_array_oob_obligation(array, index, *line, env);

                self.check_expr(array, env);
                self.check_expr(index, env);
            }

            Expr::NewObject { args, .. } => {
                for arg in args {
                    self.check_expr(arg, env);
                }
            }

            Expr::NewArray {
                dims, initializer, line, ..
            } => {
                for dim in dims {
                    // Obligation: Negative array size
                    self.check_negative_array_size_obligation(dim, *line, env);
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
                line,
            } => {
                self.check_expr(inner, env);
                self.check_class_cast_obligation(inner, target_ty, *line, env);
            }

            Expr::InstanceOf { expr: inner, .. } => {
                self.check_expr(inner, env);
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
                if let Some(d) = delta {
                    if let Some(key) = expr_path_key(inner, env) {
                        let cur = env
                            .intervals
                            .get(&key)
                            .cloned()
                            .unwrap_or_else(Interval::unknown);
                        let next = cur.add(&Interval::point(d));
                        invalidate_numeric_var(&key, env);
                        set_var_interval(&key, next, env);
                    }
                }
            }

            Expr::Binary {
                op,
                left,
                right,
                line,
            } => {
                if *op == BinaryOp::Div || *op == BinaryOp::Rem {
                    // Obligation: Division by zero
                    self.check_div_by_zero_obligation(right, *line, env);
                }

                if *op == BinaryOp::And {
                    self.check_expr(left, env);
                    let mut right_env = env.clone();
                    self.extract_guards(left, true, &mut right_env);
                    self.check_expr(right, &mut right_env);
                } else if *op == BinaryOp::Or {
                    self.check_expr(left, env);
                    let mut right_env = env.clone();
                    self.extract_guards(left, false, &mut right_env);
                    self.check_expr(right, &mut right_env);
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
                self.extract_guards(cond, true, &mut then_env);
                self.check_expr(then_expr, &mut then_env);

                let mut else_env = env.clone();
                self.extract_guards(cond, false, &mut else_env);
                self.check_expr(else_expr, &mut else_env);
            }

            Expr::Assign {
                op,
                target,
                value,
                line,
            } => {
                if *op == AssignOp::DivAssign || *op == AssignOp::RemAssign {
                    self.check_div_by_zero_obligation(value, *line, env);
                }
                self.check_expr(target, env);
                self.check_expr(value, env);

                // `a[i] = v` writes an element: it changes neither the array reference nor
                // its length, so non-null and size facts about `a` must survive the store.
                let element_store = matches!(&**target, Expr::ArrayAccess { .. });
                let target_key = if element_store {
                    None
                } else {
                    expr_path_key(target, env)
                };
                if let Some(key) = target_key {
                    let rhs_iv = self.eval_expr_interval(value, env);
                    let rhs_nz = self.is_expr_non_zero(value, env);
                    match op {
                        AssignOp::Assign => {
                            invalidate_numeric_var(&key, env);
                            env.array_sizes.remove(&key);
                            env.length_intervals.remove(&key);
                            match &**value {
                                Expr::Null(_)
                                | Expr::NewObject { .. }
                                | Expr::StringLit(_, _)
                                | Expr::NewArray { .. } => {
                                    self.apply_ref_init(&key, value, env);
                                }
                                Expr::Ident(_, _) | Expr::FieldAccess { .. } => {
                                    self.apply_ref_init(&key, value, env);
                                    set_var_interval(&key, rhs_iv, env);
                                    if rhs_nz {
                                        env.guarded_non_zero.insert(key.clone());
                                    }
                                }
                                Expr::MethodCall {
                                    target: m_target,
                                    method,
                                    args,
                                    ..
                                } => {
                                    if is_objects_require_non_null(
                                        m_target.as_deref(),
                                        method,
                                        args,
                                    ) || is_known_non_null_method(method)
                                    {
                                        self.apply_ref_init(&key, value, env);
                                    }
                                    set_var_interval(&key, rhs_iv, env);
                                    if rhs_nz {
                                        env.guarded_non_zero.insert(key.clone());
                                    }
                                }
                                _ => {
                                    set_var_interval(&key, rhs_iv, env);
                                    if rhs_nz {
                                        env.guarded_non_zero.insert(key.clone());
                                    }
                                }
                            }
                        }
                        AssignOp::AddAssign => {
                            let cur = env
                                .intervals
                                .get(&key)
                                .cloned()
                                .unwrap_or_else(Interval::unknown);
                            let next = cur.add(&rhs_iv);
                            invalidate_numeric_var(&key, env);
                            set_var_interval(&key, next, env);
                        }
                        AssignOp::SubAssign => {
                            let cur = env
                                .intervals
                                .get(&key)
                                .cloned()
                                .unwrap_or_else(Interval::unknown);
                            let next = cur.sub(&rhs_iv);
                            invalidate_numeric_var(&key, env);
                            set_var_interval(&key, next, env);
                        }
                        AssignOp::MulAssign => {
                            let cur = env
                                .intervals
                                .get(&key)
                                .cloned()
                                .unwrap_or_else(Interval::unknown);
                            let next = cur.mul(&rhs_iv);
                            invalidate_numeric_var(&key, env);
                            set_var_interval(&key, next, env);
                        }
                        AssignOp::BitAndAssign => {
                            let cur = env
                                .intervals
                                .get(&key)
                                .cloned()
                                .unwrap_or_else(Interval::unknown);
                            let next = eval_bitand_interval(&cur, &rhs_iv);
                            invalidate_numeric_var(&key, env);
                            set_var_interval(&key, next, env);
                        }
                        _ => {
                            invalidate_numeric_var(&key, env);
                            set_var_interval(&key, Interval::unknown(), env);
                        }
                    }
                }
            }

            Expr::Lambda {
                body_expr,
                body_block,
                ..
            } => {
                if let Some(e) = body_expr {
                    self.check_expr(e, env);
                }
                if let Some(b) = body_block {
                    self.verify_block(b, env);
                }
            }

            Expr::MethodRef { target, .. } => {
                self.check_expr(target, env);
            }
        }
    }

    // ─── SPECIFIC OBLIGATION CHECKS ──────────────────────────────────────────

    fn check_npe_obligation(&mut self, target: &Expr, line: usize, env: &Env) {
        if !self.record_obligations {
            return;
        }
        self.obligations_total += 1;

        match target {
            Expr::This(_) | Expr::Super(_) => {
                self.obligations_proved_safe += 1;
            }
            Expr::StringLit(_, _)
            | Expr::Int(_, _)
            | Expr::Float(_, _)
            | Expr::Bool(_, _)
            | Expr::CharLit(_, _)
            | Expr::ClassLiteral(_, _) => {
                self.obligations_proved_safe += 1;
            }
            Expr::NewObject { .. } | Expr::NewArray { .. } => {
                self.obligations_proved_safe += 1;
            }
            Expr::Binary {
                op: BinaryOp::Add, ..
            } => {
                // String concatenation produces a non-null String
                self.obligations_proved_safe += 1;
            }
            Expr::Ident(name, _) => {
                // Static class reference
                let is_local_or_field = env.local_vars.contains(name)
                    || env.class_fields.contains(name)
                    || env.null_states.contains_key(name)
                    || env.intervals.contains_key(name);
                let starts_upper = name.chars().next().map_or(false, |c| c.is_uppercase());
                if !is_local_or_field && (starts_upper || env.known_classes.contains(name)) {
                    self.obligations_proved_safe += 1;
                    return;
                }

                let key = expr_path_key(target, env).unwrap_or_else(|| name.clone());

                if env.guarded_non_null.contains(&key) {
                    self.obligations_proved_safe += 1;
                    return;
                }

                match env.null_states.get(&key) {
                    Some(NullState::DefinitelyNonNull) => {
                        self.obligations_proved_safe += 1;
                    }
                    Some(NullState::DefinitelyNull) => {
                        self.findings.push(Finding {
                            file: self.file_path.clone(),
                            line,
                            class: "java-npe".to_string(),
                            verdict: "proved-defect".to_string(),
                            message: format!("Null pointer dereference: '{name}' is definitely null"),
                        });
                    }
                    _ => {
                        self.findings.push(Finding {
                            file: self.file_path.clone(),
                            line,
                            class: "java-npe".to_string(),
                            verdict: "possible-defect".to_string(),
                            message: format!(
                                "Null pointer dereference: '{name}' dereferenced without preceding null check"
                            ),
                        });
                    }
                }
            }
            Expr::MethodCall {
                target: m_target,
                method,
                args,
                ..
            } => {
                if is_known_non_null_method(method)
                    || is_objects_require_non_null(m_target.as_deref(), method, args)
                {
                    self.obligations_proved_safe += 1;
                } else {
                    self.findings.push(Finding {
                        file: self.file_path.clone(),
                        line,
                        class: "java-npe".to_string(),
                        verdict: "possible-defect".to_string(),
                        message: format!(
                            "Null pointer dereference: chained method call on potentially null result of '{method}()'"
                        ),
                    });
                }
            }
            Expr::FieldAccess { field, .. } => {
                if field == "out" || field == "err" || field == "in" {
                    self.obligations_proved_safe += 1;
                    return;
                }
                if let Some(key) = expr_path_key(target, env) {
                    if env.guarded_non_null.contains(&key) {
                        self.obligations_proved_safe += 1;
                        return;
                    }
                    match env.null_states.get(&key) {
                        Some(NullState::DefinitelyNonNull) => {
                            self.obligations_proved_safe += 1;
                            return;
                        }
                        Some(NullState::DefinitelyNull) => {
                            self.findings.push(Finding {
                                file: self.file_path.clone(),
                                line,
                                class: "java-npe".to_string(),
                                verdict: "proved-defect".to_string(),
                                message: format!(
                                    "Null pointer dereference: '{key}' is definitely null"
                                ),
                            });
                            return;
                        }
                        Some(NullState::Unknown) => {
                            self.findings.push(Finding {
                                file: self.file_path.clone(),
                                line,
                                class: "java-npe".to_string(),
                                verdict: "possible-defect".to_string(),
                                message: format!(
                                    "Null pointer dereference: '{key}' dereferenced without preceding null check"
                                ),
                            });
                            return;
                        }
                        None => {}
                    }
                }
                self.obligations_proved_safe += 1;
            }
            _ => {
                self.obligations_proved_safe += 1;
            }
        }
    }

    fn check_array_oob_obligation(
        &mut self,
        array: &Expr,
        index: &Expr,
        line: usize,
        env: &Env,
    ) {
        if !self.record_obligations {
            return;
        }
        self.obligations_total += 1;

        let arr_name = expr_path_key(array, env);

        if let Some(val) = get_int_constant(index) {
            if val < 0 {
                self.findings.push(Finding {
                    file: self.file_path.clone(),
                    line,
                    class: "java-array-oob".to_string(),
                    verdict: "proved-defect".to_string(),
                    message: format!("Array index out of bounds: negative index {val}"),
                });
                return;
            }

            if let Some(ref name) = arr_name {
                if let Some(Some(sz)) = env.array_sizes.get(name) {
                    if (val as usize) >= *sz {
                        self.findings.push(Finding {
                            file: self.file_path.clone(),
                            line,
                            class: "java-array-oob".to_string(),
                            verdict: "proved-defect".to_string(),
                            message: format!(
                                "Array index out of bounds: index {val} exceeds array length {sz}"
                            ),
                        });
                        return;
                    } else {
                        self.obligations_proved_safe += 1;
                        return;
                    }
                }

                let idx_vir = VirExpr::ConstInt(val as i128, 64);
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
                let arrs = vec![name.clone()];
                if let Some((verdict, display_map)) =
                    self.verify_with_vir_smt(&empty_vars, &arrs, &violation, env)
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
                                line,
                                class: "java-array-oob".to_string(),
                                verdict: "proved-defect".to_string(),
                                message: format!(
                                    "Array index '{name}[{val}]' out of bounds [Z3 witness: {witness}]"
                                ),
                            });
                            return;
                        }
                        SolverVerdict::Warn { .. } => {}
                    }
                }
            }

            if val == 0 {
                if let Some(ref name) = arr_name {
                    if env.guarded_bounds.iter().any(|(_, arr)| arr == name) {
                        self.obligations_proved_safe += 1;
                        return;
                    }
                }
            }

            if let Some(ref name) = arr_name {
                self.findings.push(Finding {
                    file: self.file_path.clone(),
                    line,
                    class: "java-array-oob".to_string(),
                    verdict: "possible-defect".to_string(),
                    message: format!(
                        "Array index '{name}[{val}]' without check that {name}.length > {val}"
                    ),
                });
            } else {
                self.obligations_proved_safe += 1;
            }
            return;
        }

        let mut idx_vars = HashMap::new();
        let mut idx_arrs = Vec::new();
        if let Some(idx_vir) = java_int_expr_to_vir(index, env, &mut idx_vars, &mut idx_arrs) {
            if let Some(ref name) = arr_name {
                if !idx_arrs.contains(name) {
                    idx_arrs.push(name.clone());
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
                    self.verify_with_vir_smt(&idx_vars, &idx_arrs, &violation, env)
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
                                line,
                                class: "java-array-oob".to_string(),
                                verdict: "proved-defect".to_string(),
                                message: format!(
                                    "Array index out of bounds on '{name}' [Z3 witness: {witness}]"
                                ),
                            });
                            return;
                        }
                        SolverVerdict::Warn { .. } => {}
                    }
                }
            } else if !idx_vars.is_empty() {
                let violation = VirExpr::Binary(
                    VirBinaryOp::Lt,
                    Box::new(idx_vir),
                    Box::new(VirExpr::ConstInt(0, 64)),
                );
                if let Some((SolverVerdict::Fail { model }, display_map)) =
                    self.verify_with_vir_smt(&idx_vars, &idx_arrs, &violation, env)
                {
                    let witness = format_z3_witness(&model, &display_map);
                    self.findings.push(Finding {
                        file: self.file_path.clone(),
                        line,
                        class: "java-array-oob".to_string(),
                        verdict: "proved-defect".to_string(),
                        message: format!(
                            "Negative array index out of bounds [Z3 witness: {witness}]"
                        ),
                    });
                    return;
                }
            }
        }

        let idx_iv = self.eval_expr_interval(index, env);
        if idx_iv.max < 0 {
            self.findings.push(Finding {
                file: self.file_path.clone(),
                line,
                class: "java-array-oob".to_string(),
                verdict: "proved-defect".to_string(),
                message: "Array index out of bounds: expression is always negative".to_string(),
            });
            return;
        }
        if let Some(ref name) = arr_name {
            if let Some(Some(sz)) = env.array_sizes.get(name) {
                if idx_iv.min >= (*sz as i64) {
                    self.findings.push(Finding {
                        file: self.file_path.clone(),
                        line,
                        class: "java-array-oob".to_string(),
                        verdict: "proved-defect".to_string(),
                        message: format!(
                            "Array index out of bounds: index minimum {} exceeds length {sz}",
                            idx_iv.min
                        ),
                    });
                    return;
                }
                if idx_iv.min >= 0 && idx_iv.max < (*sz as i64) {
                    self.obligations_proved_safe += 1;
                    return;
                }
            }
            if let Some(liv) = env.length_intervals.get(name) {
                if idx_iv.min >= 0 && idx_iv.has_upper_bound() && idx_iv.max < liv.min {
                    self.obligations_proved_safe += 1;
                    return;
                }
            }
        }

        if let Some(idx_key) = expr_path_key(index, env) {
            if let Some(ref name) = arr_name {
                if env
                    .loop_bounds
                    .get(&idx_key)
                    .map_or(false, |bound_arr| bound_arr == name)
                {
                    self.obligations_proved_safe += 1;
                    return;
                }
                let idx_non_neg = idx_iv.min >= 0 || env.guarded_non_neg.contains(&idx_key);
                if idx_non_neg && env.guarded_bounds.contains(&(idx_key.clone(), name.clone())) {
                    self.obligations_proved_safe += 1;
                    return;
                }
            } else if env.loop_bounds.contains_key(&idx_key) {
                self.obligations_proved_safe += 1;
                return;
            }

            let msg = if let Some(ref name) = arr_name {
                format!(
                    "Array index '{name}[{idx_key}]' without bounds check '0 <= {idx_key} < {name}.length'"
                )
            } else {
                format!("Array index without bounds check '0 <= {idx_key} < length'")
            };

            self.findings.push(Finding {
                file: self.file_path.clone(),
                line,
                class: "java-array-oob".to_string(),
                verdict: "possible-defect".to_string(),
                message: msg,
            });
        } else {
            self.obligations_proved_safe += 1;
        }
    }

    fn check_div_by_zero_obligation(&mut self, right: &Expr, line: usize, env: &Env) {
        if !self.record_obligations {
            return;
        }
        self.obligations_total += 1;

        if let Some(val) = get_int_constant(right) {
            if val == 0 {
                self.findings.push(Finding {
                    file: self.file_path.clone(),
                    line,
                    class: "java-div-by-zero".to_string(),
                    verdict: "proved-defect".to_string(),
                    message: "Division or modulo by constant zero".to_string(),
                });
            } else {
                self.obligations_proved_safe += 1;
            }
            return;
        }

        if matches!(right, Expr::Float(_, _)) {
            self.obligations_proved_safe += 1;
            return;
        }

        if self.is_expr_non_zero(right, env) {
            self.obligations_proved_safe += 1;
            return;
        }

        let mut rhs_vars = HashMap::new();
        let mut rhs_arrs = Vec::new();
        if let Some(rhs_vir) = java_int_expr_to_vir(right, env, &mut rhs_vars, &mut rhs_arrs) {
            let violation = VirExpr::Binary(
                VirBinaryOp::Eq,
                Box::new(rhs_vir),
                Box::new(VirExpr::ConstInt(0, 64)),
            );
            if let Some((verdict, display_map)) =
                self.verify_with_vir_smt(&rhs_vars, &rhs_arrs, &violation, env)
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
                            line,
                            class: "java-div-by-zero".to_string(),
                            verdict: "proved-defect".to_string(),
                            message: format!(
                                "Division or modulo by zero reachable [Z3 witness: {witness}]"
                            ),
                        });
                        return;
                    }
                    SolverVerdict::Warn { .. } => {}
                }
            }
        }

        let rhs_iv = self.eval_expr_interval(right, env);
        if !rhs_iv.contains_zero() {
            self.obligations_proved_safe += 1;
            return;
        }
        if rhs_iv.is_constant() && rhs_iv.min == 0 {
            self.findings.push(Finding {
                file: self.file_path.clone(),
                line,
                class: "java-div-by-zero".to_string(),
                verdict: "proved-defect".to_string(),
                message: "Division or modulo by zero expression".to_string(),
            });
            return;
        }

        if let Some(key) = expr_path_key(right, env) {
            self.findings.push(Finding {
                file: self.file_path.clone(),
                line,
                class: "java-div-by-zero".to_string(),
                verdict: "possible-defect".to_string(),
                message: format!(
                    "Division or modulo by variable '{key}' that can be zero without '!= 0' check"
                ),
            });
        } else {
            self.obligations_proved_safe += 1;
        }
    }

    fn check_class_cast_obligation(
        &mut self,
        expr: &Expr,
        target_ty: &JavaType,
        line: usize,
        env: &Env,
    ) {
        if !target_ty.is_reference() || !self.record_obligations {
            return;
        }

        self.obligations_total += 1;

        if target_ty.name == "Object" {
            self.obligations_proved_safe += 1;
            return;
        }

        // `(T) x` for a type parameter T compiles to a checkcast on T's erasure (Object),
        // which a reference value already satisfies: the cast itself cannot throw.
        if self.type_params_in_scope.contains(&target_ty.name) {
            self.obligations_proved_safe += 1;
            return;
        }

        if let Some(key) = expr_path_key(expr, env) {
            if env
                .instanceof_guards
                .contains(&(key, target_ty.name.clone()))
            {
                self.obligations_proved_safe += 1;
                return;
            }
            self.findings.push(Finding {
                file: self.file_path.clone(),
                line,
                class: "java-class-cast".to_string(),
                verdict: "possible-defect".to_string(),
                message: format!(
                    "Downcast to '{}' without preceding 'instanceof' guard",
                    target_ty.name
                ),
            });
            return;
        }

        match expr {
            Expr::NewObject { ty, .. } => {
                if ty.name == target_ty.name {
                    self.obligations_proved_safe += 1;
                } else {
                    self.findings.push(Finding {
                        file: self.file_path.clone(),
                        line,
                        class: "java-class-cast".to_string(),
                        verdict: "possible-defect".to_string(),
                        message: format!(
                            "Downcast to '{}' without preceding 'instanceof' guard",
                            target_ty.name
                        ),
                    });
                }
            }
            _ => {
                self.findings.push(Finding {
                    file: self.file_path.clone(),
                    line,
                    class: "java-class-cast".to_string(),
                    verdict: "possible-defect".to_string(),
                    message: format!(
                        "Downcast to '{}' without preceding 'instanceof' guard",
                        target_ty.name
                    ),
                });
            }
        }
    }

    fn check_negative_array_size_obligation(&mut self, dim: &Expr, line: usize, env: &Env) {
        if !self.record_obligations {
            return;
        }
        self.obligations_total += 1;

        if let Some(val) = get_int_constant(dim) {
            if val < 0 {
                self.findings.push(Finding {
                    file: self.file_path.clone(),
                    line,
                    class: "java-negative-array-size".to_string(),
                    verdict: "proved-defect".to_string(),
                    message: format!("Negative array size: new Type[{val}]"),
                });
            } else {
                self.obligations_proved_safe += 1;
            }
            return;
        }

        if matches!(dim, Expr::FieldAccess { field, .. } if field == "length")
            || matches!(dim, Expr::MethodCall { method, .. } if method == "size" || method == "length")
        {
            self.obligations_proved_safe += 1;
            return;
        }

        let mut dim_vars = HashMap::new();
        let mut dim_arrs = Vec::new();
        if let Some(dim_vir) = java_int_expr_to_vir(dim, env, &mut dim_vars, &mut dim_arrs) {
            let violation = VirExpr::Binary(
                VirBinaryOp::Lt,
                Box::new(dim_vir),
                Box::new(VirExpr::ConstInt(0, 64)),
            );
            if let Some((verdict, display_map)) =
                self.verify_with_vir_smt(&dim_vars, &dim_arrs, &violation, env)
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
                            line,
                            class: "java-negative-array-size".to_string(),
                            verdict: "proved-defect".to_string(),
                            message: format!(
                                "Negative array size reachable [Z3 witness: {witness}]"
                            ),
                        });
                        return;
                    }
                    SolverVerdict::Warn { .. } => {}
                }
            }
        }

        let dim_iv = self.eval_expr_interval(dim, env);
        if dim_iv.min >= 0 {
            self.obligations_proved_safe += 1;
            return;
        }
        if dim_iv.max < 0 {
            self.findings.push(Finding {
                file: self.file_path.clone(),
                line,
                class: "java-negative-array-size".to_string(),
                verdict: "proved-defect".to_string(),
                message: "Negative array size: dimension expression is always negative".to_string(),
            });
            return;
        }

        if let Some(key) = expr_path_key(dim, env) {
            if env.guarded_non_neg.contains(&key) {
                self.obligations_proved_safe += 1;
                return;
            }
            self.findings.push(Finding {
                file: self.file_path.clone(),
                line,
                class: "java-negative-array-size".to_string(),
                verdict: "possible-defect".to_string(),
                message: format!(
                    "Array allocation 'new Type[{key}]' where {key} < 0 is possible without non-negative check"
                ),
            });
        } else {
            self.obligations_proved_safe += 1;
        }
    }

    fn eval_expr_interval(&self, expr: &Expr, env: &Env) -> Interval {
        match expr {
            Expr::Int(val, _) => Interval::point(*val),
            Expr::CharLit(c, _) => Interval::point(*c as i64),
            Expr::Ident(_, _) => {
                if let Some(key) = expr_path_key(expr, env) {
                    env.intervals
                        .get(&key)
                        .cloned()
                        .unwrap_or_else(Interval::unknown)
                } else {
                    Interval::unknown()
                }
            }
            Expr::FieldAccess { target, field, .. } => {
                if field == "length" {
                    if let Some(arr_key) = expr_path_key(target, env) {
                        if let Some(Some(sz)) = env.array_sizes.get(&arr_key) {
                            return Interval::point(*sz as i64);
                        }
                        if let Some(liv) = env.length_intervals.get(&arr_key) {
                            return liv.clone();
                        }
                    }
                    return Interval::non_negative();
                }
                if let Some(key) = expr_path_key(expr, env) {
                    if let Some(iv) = env.intervals.get(&key) {
                        return iv.clone();
                    }
                }
                Interval::unknown()
            }
            Expr::MethodCall { target, method, args, .. } => {
                if method == "size" || method == "length" {
                    return Interval::non_negative();
                }
                // C2: Java Stdlib interval summaries (Math.abs/min/max, String/Collection)
                if let Some(t) = target.as_deref() {
                    if matches!(t, Expr::Ident(name, _) if name == "Math" || name == "StrictMath") {
                        match method.as_str() {
                            "abs" => return Interval::non_negative(),
                            "min" if args.len() == 2 => {
                                let a = self.eval_expr_interval(&args[0], env);
                                let b = self.eval_expr_interval(&args[1], env);
                                return Interval::new(a.min.min(b.min), a.max.min(b.max));
                            }
                            "max" if args.len() == 2 => {
                                let a = self.eval_expr_interval(&args[0], env);
                                let b = self.eval_expr_interval(&args[1], env);
                                return Interval::new(a.min.max(b.min), a.max.max(b.max));
                            }
                            _ => {}
                        }
                    }
                }
                if matches!(method.as_str(), "indexOf" | "lastIndexOf") {
                    return Interval::new(-1, UNBOUNDED_MAX);
                }
                if let Some(sum) = self.lookup_method_summary(target.as_deref(), method, env) {
                    if let Some(riv) = sum.return_interval {
                        return Interval::new(
                            riv.min.clamp(UNBOUNDED_MIN as i128, UNBOUNDED_MAX as i128) as i64,
                            riv.max.clamp(UNBOUNDED_MIN as i128, UNBOUNDED_MAX as i128) as i64,
                        );
                    }
                }
                Interval::unknown()
            }
            Expr::Unary {
                op, expr: inner, ..
            } => {
                let inner_iv = self.eval_expr_interval(inner, env);
                match op {
                    UnaryOp::Plus => inner_iv,
                    UnaryOp::Minus => inner_iv.neg(),
                    UnaryOp::BitNot if inner_iv.is_constant() => Interval::point(!inner_iv.min),
                    _ => Interval::unknown(),
                }
            }
            Expr::Cast {
                target_ty,
                expr: inner,
                ..
            } if target_ty.is_primitive
                && matches!(target_ty.name.as_str(), "int" | "long" | "short" | "byte") =>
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
                    BinaryOp::BitAnd => eval_bitand_interval(&liv, &riv),
                    BinaryOp::BitOr if liv.is_constant() && riv.is_constant() => {
                        Interval::point(liv.min | riv.min)
                    }
                    BinaryOp::BitXor if liv.is_constant() && riv.is_constant() => {
                        Interval::point(liv.min ^ riv.min)
                    }
                    BinaryOp::Shl if liv.is_constant() && riv.is_constant() && (0..64).contains(&riv.min) => {
                        Interval::point(liv.min.wrapping_shl(riv.min as u32))
                    }
                    BinaryOp::Shr if liv.is_constant() && riv.is_constant() && (0..64).contains(&riv.min) => {
                        Interval::point(liv.min.wrapping_shr(riv.min as u32))
                    }
                    BinaryOp::Ushr if liv.is_constant() && riv.is_constant() && (0..64).contains(&riv.min) => {
                        Interval::point(((liv.min as u64).wrapping_shr(riv.min as u32)) as i64)
                    }
                    _ => Interval::unknown(),
                }
            }
            Expr::Ternary {
                then_expr,
                else_expr,
                ..
            } => {
                let t = self.eval_expr_interval(then_expr, env);
                let e = self.eval_expr_interval(else_expr, env);
                t.union(&e)
            }
            _ => Interval::unknown(),
        }
    }

    fn verify_with_vir_smt(
        &self,
        expr_vars: &HashMap<String, String>,
        expr_arrs: &[String],
        violation: &VirExpr,
        env: &Env,
    ) -> Option<(SolverVerdict, HashMap<String, String>)> {
        let mut relevant_smt_vars: HashSet<String> = expr_vars.keys().cloned().collect();
        let mut relevant_orig_vars: HashSet<String> = expr_vars.values().cloned().collect();
        let mut relevant_arrs: HashSet<String> = expr_arrs.iter().cloned().collect();
        let mut display_map: HashMap<String, String> = expr_vars.clone();

        for arr in expr_arrs {
            let lv = len_smt_var(arr);
            relevant_smt_vars.insert(lv.clone());
            display_map.insert(lv, format!("{arr}.length"));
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

            for (arr_name, _expr, avars) in &env.length_rel_assumptions {
                let touches_arr = relevant_arrs.contains(arr_name);
                let touches_var = avars.iter().any(|v| {
                    relevant_orig_vars.contains(v)
                        || relevant_smt_vars.contains(&smt_safe_ident(v))
                });
                if touches_arr || touches_var {
                    if relevant_arrs.insert(arr_name.clone()) {
                        changed = true;
                    }
                    let lv = len_smt_var(arr_name);
                    if relevant_smt_vars.insert(lv.clone()) {
                        changed = true;
                    }
                    display_map
                        .entry(lv)
                        .or_insert_with(|| format!("{arr_name}.length"));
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
        let arr_has_nontrivial_len = |arr: &str| {
            matches!(env.array_sizes.get(arr), Some(Some(_)))
                || env
                    .length_intervals
                    .get(arr)
                    .map_or(false, |liv| liv.min > 0 || liv.has_upper_bound())
        };
        let has_bounded_len_relation = env.length_rel_assumptions.iter().any(|(arr, _e, vars)| {
            relevant_arrs.contains(arr)
                && arr_has_nontrivial_len(arr)
                && (expr_vars.is_empty() || vars.iter().any(|v| relevant_orig_vars.contains(v)))
        });
        let has_bitwise = vir_uses_bitwise(violation)
            || env.path_assumptions.iter().any(|(e, vars, _)| {
                vars.iter().any(|v| relevant_orig_vars.contains(v)) && vir_uses_bitwise(e)
            })
            || env
                .length_rel_assumptions
                .iter()
                .any(|(arr, e, _)| relevant_arrs.contains(arr) && vir_uses_bitwise(e));
        let has_non_zero_guard = relevant_orig_vars
            .iter()
            .any(|orig| env.guarded_non_zero.contains(orig));
        let has_nontrivial = if !expr_vars.is_empty() {
            has_var_bound
                || has_const_assumption
                || has_bounded_len_relation
                || has_bitwise
                || has_non_zero_guard
        } else {
            expr_arrs.iter().any(|arr| arr_has_nontrivial_len(arr)) || has_bitwise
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
                    Box::new(VirExpr::Var(sv.clone())),
                    Box::new(VirExpr::ConstInt(0, 64)),
                ));
            }
            if env.guarded_non_neg.contains(orig)
                && !env
                    .intervals
                    .get(orig)
                    .map_or(false, |iv| iv.has_lower_bound())
            {
                assumptions.push(VirExpr::Binary(
                    VirBinaryOp::Ge,
                    Box::new(VirExpr::Var(sv)),
                    Box::new(VirExpr::ConstInt(0, 64)),
                ));
            }
        }

        for arr in &relevant_arrs {
            let lv = len_smt_var(arr);
            assumptions.push(VirExpr::Binary(
                VirBinaryOp::Ge,
                Box::new(VirExpr::Var(lv.clone())),
                Box::new(VirExpr::ConstInt(0, 64)),
            ));
            if let Some(Some(sz)) = env.array_sizes.get(arr) {
                assumptions.push(VirExpr::Binary(
                    VirBinaryOp::Eq,
                    Box::new(VirExpr::Var(lv)),
                    Box::new(VirExpr::ConstInt(*sz as i128, 64)),
                ));
            } else if let Some(liv) = env.length_intervals.get(arr) {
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
        for (arr, expr, _) in &env.length_rel_assumptions {
            if relevant_arrs.contains(arr) {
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

    fn extract_guards(&self, cond: &Expr, is_true: bool, env: &mut Env) {
        self.extract_guards_depth(cond, is_true, env, 0);
    }

    fn extract_guards_depth(&self, cond: &Expr, is_true: bool, env: &mut Env, depth: usize) {
        if depth > 4 {
            return;
        }
        match cond {
            Expr::Unary {
                op: UnaryOp::Not,
                expr,
                ..
            } => {
                self.extract_guards_depth(expr, !is_true, env, depth);
            }

            Expr::Binary {
                op: BinaryOp::And,
                left,
                right,
                ..
            } => {
                if is_true {
                    self.extract_guards_depth(left, true, env, depth);
                    self.extract_guards_depth(right, true, env, depth);
                }
            }

            Expr::Binary {
                op: BinaryOp::Or,
                left,
                right,
                ..
            } => {
                if !is_true {
                    self.extract_guards_depth(left, false, env, depth);
                    self.extract_guards_depth(right, false, env, depth);
                }
            }

            Expr::InstanceOf {
                expr,
                check_ty,
                pattern_var,
                ..
            } => {
                if is_true {
                    if let Some(key) = expr_path_key(expr, env) {
                        env.instanceof_guards
                            .insert((key.clone(), check_ty.name.clone()));
                        env.guarded_non_null.insert(key.clone());
                        env.null_states.insert(key, NullState::DefinitelyNonNull);
                    }
                    if let Some(pvar) = pattern_var {
                        env.instanceof_guards
                            .insert((pvar.clone(), check_ty.name.clone()));
                        env.guarded_non_null.insert(pvar.clone());
                        env.null_states
                            .insert(pvar.clone(), NullState::DefinitelyNonNull);
                    }
                }
            }

            Expr::MethodCall {
                target,
                method,
                args,
                ..
            } => {
                if is_true {
                    if let Some(sum) = self.lookup_method_summary(target.as_deref(), method, env) {
                        for (param_idx, gc_iv, gc_non_zero) in &sum.guard_constraints {
                            if let Some(arg_expr) = args.get(*param_idx) {
                                if let Some(arg_key) = expr_path_key(arg_expr, env) {
                                    if gc_iv.min > -999_000_000 {
                                        refine_min(&arg_key, gc_iv.min as i64, env);
                                    }
                                    if gc_iv.max < 999_000_000 {
                                        refine_max(&arg_key, gc_iv.max as i64, env);
                                    }
                                    if *gc_non_zero {
                                        env.guarded_non_zero.insert(arg_key);
                                    }
                                }
                            }
                        }
                    }
                    if let Some((params, guard_expr)) = self.java_guard_exprs.get(method) {
                        if params.len() == args.len() {
                            let subst = substitute_expr_params(guard_expr, params, args);
                            self.extract_guards_depth(&subst, true, env, depth + 1);
                        }
                    }
                } else if let Some((params, guard_expr)) = self.java_guard_exprs.get(method) {
                    if params.len() == args.len() {
                        let subst = substitute_expr_params(guard_expr, params, args);
                        self.extract_guards_depth(&subst, false, env, depth + 1);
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
                let eff_op = if is_true { *op } else { negate_rel_op(*op) };

                // Boolean comparison: e.g. isValid(i) == true
                if matches!(eff_op, BinaryOp::Eq | BinaryOp::Ne) {
                    if let Expr::Bool(b, _) = &**right {
                        let sub_true = if eff_op == BinaryOp::Eq { *b } else { !*b };
                        self.extract_guards_depth(left, sub_true, env, depth + 1);
                        return;
                    }
                    if let Expr::Bool(b, _) = &**left {
                        let sub_true = if eff_op == BinaryOp::Eq { *b } else { !*b };
                        self.extract_guards_depth(right, sub_true, env, depth + 1);
                        return;
                    }
                }

                // Null checks in either operand order (local, this.field, obj.field)
                let null_side = match (&**left, &**right) {
                    (_, Expr::Null(_)) => Some(&**left),
                    (Expr::Null(_), _) => Some(&**right),
                    _ => None,
                };
                if let Some(target_expr) = null_side {
                    if let Some(key) = expr_path_key(target_expr, env) {
                        if eff_op == BinaryOp::Ne {
                            env.guarded_non_null.insert(key.clone());
                            env.null_states.insert(key, NullState::DefinitelyNonNull);
                            if let Expr::FieldAccess {
                                target: obj_target, ..
                            } = target_expr
                            {
                                if let Some(obj_key) = expr_path_key(obj_target, env) {
                                    env.guarded_non_null.insert(obj_key.clone());
                                    env.null_states
                                        .insert(obj_key, NullState::DefinitelyNonNull);
                                }
                            }
                        } else if eff_op == BinaryOp::Eq {
                            env.null_states
                                .insert(key.clone(), NullState::DefinitelyNull);
                            env.guarded_non_null.remove(&key);
                        }
                    }
                    return;
                }

                let left_key = expr_path_key(left, env);
                let right_key = expr_path_key(right, env);

                // Variable/field compared with compile-time constant
                if let (Some(ref name), Some(c)) = (&left_key, get_int_constant(right)) {
                    apply_ident_const_guard(name, eff_op, c, env);
                } else if let (Some(c), Some(ref name)) = (get_int_constant(left), &right_key) {
                    apply_ident_const_guard(name, flip_rel_op(eff_op), c, env);
                } else {
                    // Variable/field compared with expression that has a known interval (e.g. i < obj.len)
                    if let Some(ref l_name) = left_key {
                        let r_iv = self.eval_expr_interval(right, env);
                        apply_interval_guard(l_name, eff_op, &r_iv, env);
                    }
                    if let Some(ref r_name) = right_key {
                        let l_iv = self.eval_expr_interval(left, env);
                        apply_interval_guard(r_name, flip_rel_op(eff_op), &l_iv, env);
                    }
                }

                // arr.length compared with compile-time constant
                if let (Expr::FieldAccess { target, field, .. }, Some(c)) =
                    (&**left, get_int_constant(right))
                {
                    if field == "length" {
                        if let Some(arr_name) = expr_path_key(target, env) {
                            apply_len_const_guard(&arr_name, eff_op, c, env);
                        }
                    }
                } else if let (Some(c), Expr::FieldAccess { target, field, .. }) =
                    (get_int_constant(left), &**right)
                {
                    if field == "length" {
                        if let Some(arr_name) = expr_path_key(target, env) {
                            apply_len_const_guard(&arr_name, flip_rel_op(eff_op), c, env);
                        }
                    }
                }

                // Syntactic bounds: idx < arr.length (or arr.length > idx)
                match (&**left, &**right, eff_op) {
                    (
                        idx_expr,
                        Expr::FieldAccess { target, field, .. },
                        BinaryOp::Lt,
                    )
                    | (
                        Expr::FieldAccess { target, field, .. },
                        idx_expr,
                        BinaryOp::Gt,
                    ) if field == "length" => {
                        if let (Some(idx), Some(arr_name)) =
                            (expr_path_key(idx_expr, env), expr_path_key(target, env))
                        {
                            env.guarded_bounds
                                .insert((idx.clone(), arr_name.clone()));
                            env.guarded_non_null.insert(arr_name.clone());
                            env.null_states
                                .insert(arr_name.clone(), NullState::DefinitelyNonNull);
                            if let Some(Some(sz)) = env.array_sizes.get(&arr_name) {
                                refine_max(&idx, (*sz as i64).saturating_sub(1), env);
                            } else if let Some(liv) = env.length_intervals.get(&arr_name).cloned() {
                                if liv.has_upper_bound() {
                                    refine_max(&idx, liv.max.saturating_sub(1), env);
                                }
                            }
                        }
                    }
                    (
                        idx_expr,
                        Expr::FieldAccess { target, field, .. },
                        BinaryOp::Le,
                    )
                    | (
                        Expr::FieldAccess { target, field, .. },
                        idx_expr,
                        BinaryOp::Ge,
                    ) if field == "length" => {
                        if let (Some(idx), Some(arr_name)) =
                            (expr_path_key(idx_expr, env), expr_path_key(target, env))
                        {
                            env.guarded_non_null.insert(arr_name.clone());
                            env.null_states
                                .insert(arr_name.clone(), NullState::DefinitelyNonNull);
                            if let Some(Some(sz)) = env.array_sizes.get(&arr_name) {
                                refine_max(&idx, *sz as i64, env);
                            } else if let Some(liv) = env.length_intervals.get(&arr_name).cloned() {
                                if liv.has_upper_bound() {
                                    refine_max(&idx, liv.max, env);
                                }
                            }
                        }
                    }
                    _ => {}
                }

                // Record relational assumptions for Z3 discharge
                if let Some(vir_op) = rel_op_to_vir(eff_op) {
                    let mut vars = HashMap::new();
                    let mut arrs = Vec::new();
                    if let (Some(lv), Some(rv)) = (
                        java_int_expr_to_vir(left, env, &mut vars, &mut arrs),
                        java_int_expr_to_vir(right, env, &mut vars, &mut arrs),
                    ) {
                        let cmp = VirExpr::Binary(vir_op, Box::new(lv), Box::new(rv));
                        let var_names: Vec<String> = vars.into_values().collect();
                        if !arrs.is_empty() {
                            for arr_name in arrs {
                                env.length_rel_assumptions.push((
                                    arr_name,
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

    fn extract_loop_bounds(&self, cond: &Expr, env: &mut Env) {
        let mut record_bound = |idx_expr: &Expr, len_expr: &Expr, allow_sub_one: bool| {
            if let (Some(idx_name), Some(arr_name)) =
                (expr_path_key(idx_expr, env), extract_java_len_target(len_expr, env, allow_sub_one))
            {
                let non_neg = env
                    .intervals
                    .get(&idx_name)
                    .map_or(false, |iv| iv.min >= 0)
                    || env.guarded_non_neg.contains(&idx_name);
                if non_neg {
                    env.loop_bounds.insert(idx_name.clone(), arr_name.clone());
                    env.guarded_non_neg.insert(idx_name);
                }
                env.guarded_non_null.insert(arr_name.clone());
                env.null_states
                    .insert(arr_name, NullState::DefinitelyNonNull);
            }
        };

        match cond {
            Expr::Binary {
                op: BinaryOp::And,
                left,
                right,
                ..
            } => {
                self.extract_loop_bounds(left, env);
                self.extract_loop_bounds(right, env);
            }
            Expr::Binary {
                op: BinaryOp::Lt,
                left,
                right,
                ..
            } => record_bound(left, right, false),
            Expr::Binary {
                op: BinaryOp::Le,
                left,
                right,
                ..
            } => record_bound(left, right, true),
            Expr::Binary {
                op: BinaryOp::Gt,
                left,
                right,
                ..
            } => record_bound(right, left, false),
            Expr::Binary {
                op: BinaryOp::Ge,
                left,
                right,
                ..
            } => record_bound(right, left, true),
            _ => {}
        }
    }
}

// ─── HELPER FUNCTIONS ────────────────────────────────────────────────────────

fn enrich_java_summaries(
    unit: &CompilationUnit,
    summaries: &mut crate::vir::interproc::ProgramSummaries,
    java_guard_exprs: &mut HashMap<String, (Vec<String>, Expr)>,
) {
    for ty in &unit.types {
        enrich_type_summaries(ty, summaries, java_guard_exprs);
    }
}

fn enrich_type_summaries(
    ty: &TypeDecl,
    summaries: &mut crate::vir::interproc::ProgramSummaries,
    java_guard_exprs: &mut HashMap<String, (Vec<String>, Expr)>,
) {
    for method in &ty.methods {
        let Some(ref body) = method.body else {
            continue;
        };
        let is_bool_return = method
            .return_ty
            .as_ref()
            .map_or(false, |rt| rt.is_primitive && rt.name == "boolean");
        if is_bool_return {
            if let Some(guard_expr) = extract_method_bool_guard_expr(body) {
                let param_names: Vec<String> =
                    method.params.iter().map(|p| p.name.clone()).collect();
                for (idx, p) in method.params.iter().enumerate() {
                    let mut min = -999_999_999i128;
                    let mut max = 999_999_999i128;
                    let mut non_zero = false;
                    let mut constrained = false;
                    extract_java_param_guard(
                        &guard_expr,
                        &p.name,
                        &mut min,
                        &mut max,
                        &mut non_zero,
                        &mut constrained,
                    );
                    if constrained {
                        if let Some(sum) = summaries.summaries.get_mut(&method.name) {
                            if !sum
                                .guard_constraints
                                .iter()
                                .any(|(p_idx, _, _)| *p_idx == idx)
                            {
                                sum.guard_constraints.push((
                                    idx,
                                    crate::vir::interproc::VirInterval::new(min, max),
                                    non_zero,
                                ));
                            }
                        }
                    }
                }
                java_guard_exprs.insert(method.name.clone(), (param_names, guard_expr));
            }
        }
    }
    for nested in &ty.nested_types {
        enrich_type_summaries(nested, summaries, java_guard_exprs);
    }
}

fn extract_method_bool_guard_expr(body: &Block) -> Option<Expr> {
    if body.stmts.len() == 1 {
        match &body.stmts[0] {
            Stmt::Return(Some(e), _) => return Some(e.clone()),
            Stmt::If {
                cond,
                then_branch,
                else_branch: Some(else_br),
                ..
            } => {
                if stmt_returns_bool(then_branch) == Some(true)
                    && stmt_returns_bool(else_br) == Some(false)
                {
                    return Some(cond.clone());
                }
            }
            _ => {}
        }
    } else if body.stmts.len() == 2 {
        if let Stmt::If {
            cond,
            then_branch,
            else_branch: None,
            ..
        } = &body.stmts[0]
        {
            if stmt_returns_bool(then_branch) == Some(true)
                && stmt_returns_bool(&body.stmts[1]) == Some(false)
            {
                return Some(cond.clone());
            }
            if stmt_returns_bool(then_branch) == Some(false)
                && stmt_returns_bool(&body.stmts[1]) == Some(true)
            {
                let line = cond.line();
                return Some(Expr::Unary {
                    op: UnaryOp::Not,
                    expr: Box::new(cond.clone()),
                    line,
                });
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

fn extract_java_param_guard(
    expr: &Expr,
    param: &str,
    min: &mut i128,
    max: &mut i128,
    non_zero: &mut bool,
    constrained: &mut bool,
) {
    match expr {
        Expr::Binary {
            op: BinaryOp::And,
            left,
            right,
            ..
        } => {
            extract_java_param_guard(left, param, min, max, non_zero, constrained);
            extract_java_param_guard(right, param, min, max, non_zero, constrained);
        }
        Expr::Binary {
            op, left, right, ..
        } => {
            if let (Expr::Ident(name, _), Some(c)) = (&**left, get_int_constant(right)) {
                if name == param {
                    apply_param_const_bound(*op, c as i128, min, max, non_zero, constrained);
                }
            } else if let (Some(c), Expr::Ident(name, _)) = (get_int_constant(left), &**right) {
                if name == param {
                    apply_param_const_bound(
                        flip_rel_op(*op),
                        c as i128,
                        min,
                        max,
                        non_zero,
                        constrained,
                    );
                }
            }
        }
        _ => {}
    }
}

fn apply_param_const_bound(
    op: BinaryOp,
    c: i128,
    min: &mut i128,
    max: &mut i128,
    non_zero: &mut bool,
    constrained: &mut bool,
) {
    match op {
        BinaryOp::Ge => {
            *min = (*min).max(c);
            *constrained = true;
        }
        BinaryOp::Gt => {
            *min = (*min).max(c + 1);
            *constrained = true;
        }
        BinaryOp::Le => {
            *max = (*max).min(c);
            *constrained = true;
        }
        BinaryOp::Lt => {
            *max = (*max).min(c - 1);
            *constrained = true;
        }
        BinaryOp::Eq => {
            *min = (*min).max(c);
            *max = (*max).min(c);
            *constrained = true;
        }
        BinaryOp::Ne if c == 0 => {
            *non_zero = true;
            *constrained = true;
        }
        _ => {}
    }
}

fn substitute_expr_params(expr: &Expr, params: &[String], args: &[Expr]) -> Expr {
    match expr {
        Expr::Ident(name, _) => {
            if let Some(pos) = params.iter().position(|p| p == name) {
                return args[pos].clone();
            }
            expr.clone()
        }
        Expr::Unary { op, expr: inner, line } => Expr::Unary {
            op: *op,
            expr: Box::new(substitute_expr_params(inner, params, args)),
            line: *line,
        },
        Expr::Binary {
            op,
            left,
            right,
            line,
        } => Expr::Binary {
            op: *op,
            left: Box::new(substitute_expr_params(left, params, args)),
            right: Box::new(substitute_expr_params(right, params, args)),
            line: *line,
        },
        Expr::FieldAccess {
            target,
            field,
            line,
        } => Expr::FieldAccess {
            target: Box::new(substitute_expr_params(target, params, args)),
            field: field.clone(),
            line: *line,
        },
        Expr::ArrayAccess { array, index, line } => Expr::ArrayAccess {
            array: Box::new(substitute_expr_params(array, params, args)),
            index: Box::new(substitute_expr_params(index, params, args)),
            line: *line,
        },
        Expr::Cast {
            target_ty,
            expr: inner,
            line,
        } => Expr::Cast {
            target_ty: target_ty.clone(),
            expr: Box::new(substitute_expr_params(inner, params, args)),
            line: *line,
        },
        _ => expr.clone(),
    }
}

fn collect_method_field_mutations(
    ty: &TypeDecl,
    class_fields: &HashSet<String>,
) -> (HashSet<String>, HashSet<String>) {
    let mut nulled = HashSet::new();
    let mut mutated_numeric = HashSet::new();
    for m in &ty.methods {
        if let Some(ref body) = m.body {
            let mut locals: HashSet<String> = m.params.iter().map(|p| p.name.clone()).collect();
            for s in &body.stmts {
                scan_stmt_field_mutations(
                    s,
                    class_fields,
                    &mut locals,
                    &mut nulled,
                    &mut mutated_numeric,
                );
            }
        }
    }
    (nulled, mutated_numeric)
}

fn scan_stmt_field_mutations(
    stmt: &Stmt,
    class_fields: &HashSet<String>,
    locals: &mut HashSet<String>,
    nulled: &mut HashSet<String>,
    mutated_numeric: &mut HashSet<String>,
) {
    match stmt {
        Stmt::Block(b) => {
            let saved = locals.clone();
            for s in &b.stmts {
                scan_stmt_field_mutations(s, class_fields, locals, nulled, mutated_numeric);
            }
            *locals = saved;
        }
        Stmt::VarDecl { vars, .. } => {
            for (name, init) in vars {
                locals.insert(name.clone());
                if let Some(e) = init {
                    scan_expr_field_mutations(e, class_fields, locals, nulled, mutated_numeric);
                }
            }
        }
        Stmt::Expr(e, _) | Stmt::Return(Some(e), _) | Stmt::Throw(e, _) => {
            scan_expr_field_mutations(e, class_fields, locals, nulled, mutated_numeric);
        }
        Stmt::If {
            cond,
            then_branch,
            else_branch,
            ..
        } => {
            scan_expr_field_mutations(cond, class_fields, locals, nulled, mutated_numeric);
            scan_stmt_field_mutations(then_branch, class_fields, locals, nulled, mutated_numeric);
            if let Some(el) = else_branch {
                scan_stmt_field_mutations(el, class_fields, locals, nulled, mutated_numeric);
            }
        }
        Stmt::While { cond, body, .. } | Stmt::DoWhile { cond, body, .. } => {
            scan_expr_field_mutations(cond, class_fields, locals, nulled, mutated_numeric);
            scan_stmt_field_mutations(body, class_fields, locals, nulled, mutated_numeric);
        }
        Stmt::For {
            init,
            cond,
            update,
            body,
            ..
        } => {
            let saved = locals.clone();
            if let Some(inits) = init {
                for s in inits {
                    scan_stmt_field_mutations(s, class_fields, locals, nulled, mutated_numeric);
                }
            }
            if let Some(c) = cond {
                scan_expr_field_mutations(c, class_fields, locals, nulled, mutated_numeric);
            }
            if let Some(ups) = update {
                for u in ups {
                    scan_expr_field_mutations(u, class_fields, locals, nulled, mutated_numeric);
                }
            }
            scan_stmt_field_mutations(body, class_fields, locals, nulled, mutated_numeric);
            *locals = saved;
        }
        Stmt::ForEach {
            var_name,
            iterable,
            body,
            ..
        } => {
            scan_expr_field_mutations(iterable, class_fields, locals, nulled, mutated_numeric);
            let saved = locals.clone();
            locals.insert(var_name.clone());
            scan_stmt_field_mutations(body, class_fields, locals, nulled, mutated_numeric);
            *locals = saved;
        }
        Stmt::Switch {
            selector, cases, ..
        } => {
            scan_expr_field_mutations(selector, class_fields, locals, nulled, mutated_numeric);
            for c in cases {
                for s in &c.stmts {
                    scan_stmt_field_mutations(s, class_fields, locals, nulled, mutated_numeric);
                }
            }
        }
        Stmt::Try {
            resources,
            body,
            catches,
            finally_body,
            ..
        } => {
            for r in resources {
                scan_stmt_field_mutations(r, class_fields, locals, nulled, mutated_numeric);
            }
            for s in &body.stmts {
                scan_stmt_field_mutations(s, class_fields, locals, nulled, mutated_numeric);
            }
            for c in catches {
                let saved = locals.clone();
                locals.insert(c.param_name.clone());
                for s in &c.body.stmts {
                    scan_stmt_field_mutations(s, class_fields, locals, nulled, mutated_numeric);
                }
                *locals = saved;
            }
            if let Some(fin) = finally_body {
                for s in &fin.stmts {
                    scan_stmt_field_mutations(s, class_fields, locals, nulled, mutated_numeric);
                }
            }
        }
        Stmt::Synchronized { lock, body, .. } => {
            scan_expr_field_mutations(lock, class_fields, locals, nulled, mutated_numeric);
            for s in &body.stmts {
                scan_stmt_field_mutations(s, class_fields, locals, nulled, mutated_numeric);
            }
        }
        Stmt::Assert { cond, msg, .. } => {
            scan_expr_field_mutations(cond, class_fields, locals, nulled, mutated_numeric);
            if let Some(m) = msg {
                scan_expr_field_mutations(m, class_fields, locals, nulled, mutated_numeric);
            }
        }
        _ => {}
    }
}

fn scan_expr_field_mutations(
    expr: &Expr,
    class_fields: &HashSet<String>,
    locals: &HashSet<String>,
    nulled: &mut HashSet<String>,
    mutated_numeric: &mut HashSet<String>,
) {
    let target_field = |target: &Expr| -> Option<String> {
        match target {
            Expr::FieldAccess {
                target: inner,
                field,
                ..
            } if matches!(&**inner, Expr::This(_)) => Some(field.clone()),
            Expr::Ident(name, _) if !locals.contains(name) && class_fields.contains(name) => {
                Some(name.clone())
            }
            _ => None,
        }
    };

    match expr {
        Expr::Assign { target, value, .. } => {
            if let Some(f) = target_field(target) {
                mutated_numeric.insert(f.clone());
                if matches!(
                    &**value,
                    Expr::Null(_)
                        | Expr::Ident(_, _)
                        | Expr::FieldAccess { .. }
                        | Expr::MethodCall { .. }
                ) {
                    if let Expr::MethodCall {
                        target: mt,
                        method,
                        args,
                        ..
                    } = &**value
                    {
                        if !is_known_non_null_method(method)
                            && !is_objects_require_non_null(mt.as_deref(), method, args)
                        {
                            nulled.insert(f);
                        }
                    } else if matches!(&**value, Expr::Null(_)) {
                        nulled.insert(f);
                    }
                }
            }
            scan_expr_field_mutations(target, class_fields, locals, nulled, mutated_numeric);
            scan_expr_field_mutations(value, class_fields, locals, nulled, mutated_numeric);
        }
        Expr::Unary {
            op, expr: inner, ..
        } => {
            if matches!(
                op,
                UnaryOp::PreInc | UnaryOp::PostInc | UnaryOp::PreDec | UnaryOp::PostDec
            ) {
                if let Some(f) = target_field(inner) {
                    mutated_numeric.insert(f);
                }
            }
            scan_expr_field_mutations(inner, class_fields, locals, nulled, mutated_numeric);
        }
        Expr::Binary { left, right, .. } => {
            scan_expr_field_mutations(left, class_fields, locals, nulled, mutated_numeric);
            scan_expr_field_mutations(right, class_fields, locals, nulled, mutated_numeric);
        }
        Expr::Ternary {
            cond,
            then_expr,
            else_expr,
            ..
        } => {
            scan_expr_field_mutations(cond, class_fields, locals, nulled, mutated_numeric);
            scan_expr_field_mutations(then_expr, class_fields, locals, nulled, mutated_numeric);
            scan_expr_field_mutations(else_expr, class_fields, locals, nulled, mutated_numeric);
        }
        Expr::MethodCall { target, args, .. } => {
            if let Some(t) = target {
                scan_expr_field_mutations(t, class_fields, locals, nulled, mutated_numeric);
            }
            for a in args {
                scan_expr_field_mutations(a, class_fields, locals, nulled, mutated_numeric);
            }
        }
        Expr::ArrayAccess { array, index, .. } => {
            scan_expr_field_mutations(array, class_fields, locals, nulled, mutated_numeric);
            scan_expr_field_mutations(index, class_fields, locals, nulled, mutated_numeric);
        }
        _ => {}
    }
}

fn expr_path_key(expr: &Expr, env: &Env) -> Option<String> {
    match expr {
        Expr::Ident(name, _) => {
            if env.local_vars.contains(name) {
                return Some(name.clone());
            }
            if env.class_fields.contains(name) {
                return Some(format!("this.{name}"));
            }
            let is_tracked = env.null_states.contains_key(name) || env.intervals.contains_key(name);
            let starts_upper = name.chars().next().map_or(false, |c| c.is_uppercase());
            if !is_tracked && (starts_upper || env.known_classes.contains(name)) {
                return None;
            }
            Some(name.clone())
        }
        Expr::FieldAccess { target, field, .. } => {
            if field == "length" {
                return None;
            }
            match &**target {
                Expr::This(_) => Some(format!("this.{field}")),
                Expr::Ident(obj_name, _) => {
                    let is_local_or_field = env.local_vars.contains(obj_name)
                        || env.class_fields.contains(obj_name)
                        || env.null_states.contains_key(obj_name)
                        || env.intervals.contains_key(obj_name);
                    let starts_upper = obj_name.chars().next().map_or(false, |c| c.is_uppercase());
                    if !is_local_or_field
                        && (starts_upper || env.known_classes.contains(obj_name))
                    {
                        return None;
                    }
                    let base = if !env.local_vars.contains(obj_name)
                        && env.class_fields.contains(obj_name)
                    {
                        format!("this.{obj_name}")
                    } else {
                        obj_name.clone()
                    };
                    Some(format!("{base}.{field}"))
                }
                Expr::FieldAccess { .. } => {
                    let base = expr_path_key(target, env)?;
                    Some(format!("{base}.{field}"))
                }
                _ => None,
            }
        }
        _ => None,
    }
}

fn resolve_raw_key(raw: &str, env: &Env) -> String {
    if !raw.contains('.') && !env.local_vars.contains(raw) && env.class_fields.contains(raw) {
        format!("this.{raw}")
    } else {
        raw.to_string()
    }
}

fn resolve_modified_map(
    raw_map: &HashMap<String, VarMod>,
    env: &Env,
) -> HashMap<String, VarMod> {
    let mut out = HashMap::new();
    for (raw_k, kind) in raw_map {
        let k = resolve_raw_key(raw_k, env);
        let entry = out.entry(k).or_insert(*kind);
        *entry = entry.merge(*kind);
    }
    out
}

fn is_objects_require_non_null(target: Option<&Expr>, method: &str, args: &[Expr]) -> bool {
    if method != "requireNonNull" || args.is_empty() {
        return false;
    }
    match target {
        None => true,
        Some(Expr::Ident(id, _)) => id == "Objects" || id.ends_with(".Objects"),
        Some(Expr::FieldAccess { field, .. }) => field == "Objects",
        _ => false,
    }
}

fn eval_bitand_interval(liv: &Interval, riv: &Interval) -> Interval {
    if liv.is_constant() && riv.is_constant() {
        return Interval::point(liv.min & riv.min);
    }
    if riv.is_constant() && riv.min >= 0 {
        return Interval::new(0, riv.min);
    }
    if liv.is_constant() && liv.min >= 0 {
        return Interval::new(0, liv.min);
    }
    if liv.min >= 0 && riv.min >= 0 {
        let max = liv.max.min(riv.max);
        return Interval::new(0, max);
    }
    Interval::unknown()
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
        _ => false,
    }
}

fn get_int_constant(expr: &Expr) -> Option<i64> {
    match expr {
        Expr::Int(val, _) => Some(*val),
        Expr::Unary {
            op: UnaryOp::Minus,
            expr: inner,
            ..
        } => {
            if let Expr::Int(val, _) = **inner {
                Some(-val)
            } else {
                None
            }
        }
        Expr::Unary {
            op: UnaryOp::Plus,
            expr: inner,
            ..
        } => {
            if let Expr::Int(val, _) = **inner {
                Some(val)
            } else {
                None
            }
        }
        _ => None,
    }
}

fn is_known_non_null_method(method: &str) -> bool {
    matches!(
        method,
        "append"
            | "toString"
            | "valueOf"
            | "substring"
            | "trim"
            | "toLowerCase"
            | "toUpperCase"
            | "replace"
            | "split"
            | "format"
            | "concat"
            | "charAt"
            | "strip"
            | "stripLeading"
            | "stripTrailing"
            | "repeat"
            | "formatted"
            | "indent"
            | "of"
            | "copyOf"
            | "asList"
            | "emptyList"
            | "emptySet"
            | "emptyMap"
            | "size"
            | "length"
            | "hashCode"
            | "equals"
            | "isEmpty"
            | "contains"
            | "iterator"
            | "stream"
            | "requireNonNull"
            | "assertThat"
            | "map"
            | "filter"
            | "mapToInt"
            | "mapToLong"
            | "mapToDouble"
            | "flatMap"
            | "sorted"
            | "distinct"
            | "limit"
            | "skip"
            | "range"
            | "rangeClosed"
            | "multiply"
            | "add"
            | "subtract"
            | "divide"
            | "negate"
            | "abs"
            | "pow"
            | "mod"
            | "shiftLeft"
            | "shiftRight"
    )
}

fn block_or_expr_line(expr: &Expr) -> usize {
    expr.line()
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
    env.loop_bounds.retain(|_, arr| arr != name);
    env.guarded_bounds.retain(|(idx, arr)| idx != name && arr != name);
    env.path_assumptions
        .retain(|(_, vars, _)| !vars.iter().any(|v| v == name));
    env.length_rel_assumptions
        .retain(|(arr, _, vars)| arr != name && !vars.iter().any(|v| v == name));
    env.len_aliases.remove(name);
    env.len_aliases.retain(|_, arr| arr != name);
}

fn extract_java_len_target(expr: &Expr, env: &Env, allow_sub_one: bool) -> Option<String> {
    match expr {
        Expr::FieldAccess { target, field, .. } if field == "length" => {
            expr_path_key(target, env)
        }
        Expr::MethodCall { target: Some(t), method, args, .. }
            if args.is_empty() && (method == "size" || method == "length") =>
        {
            expr_path_key(t, env)
        }
        Expr::Ident(n, _) => env.len_aliases.get(n).cloned(),
        Expr::Binary { op: BinaryOp::Sub, left, right, .. } if allow_sub_one => {
            if matches!(**right, Expr::Int(v, _) if v >= 1) {
                extract_java_len_target(left, env, false)
            } else {
                None
            }
        }
        _ => None,
    }
}

fn invalidate_var(name: &str, env: &mut Env) {
    invalidate_numeric_var(name, env);
    env.null_states.remove(name);
    env.guarded_non_null.remove(name);
    env.array_sizes.remove(name);
    env.length_intervals.remove(name);
    env.instanceof_guards.retain(|(v, _)| v != name);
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

fn refine_len_min(arr: &str, min: i64, env: &mut Env) {
    let mut iv = env
        .length_intervals
        .get(arr)
        .cloned()
        .unwrap_or_else(Interval::non_negative);
    if min > iv.min {
        iv.min = min;
    }
    if iv.min >= 1 {
        env.guarded_bounds.insert(("0".to_string(), arr.to_string()));
        env.guarded_non_null.insert(arr.to_string());
        env.null_states
            .insert(arr.to_string(), NullState::DefinitelyNonNull);
    }
    env.length_intervals.insert(arr.to_string(), iv);
}

fn refine_len_max(arr: &str, max: i64, env: &mut Env) {
    let mut iv = env
        .length_intervals
        .get(arr)
        .cloned()
        .unwrap_or_else(Interval::non_negative);
    if max < iv.max {
        iv.max = max;
    }
    env.length_intervals.insert(arr.to_string(), iv);
}

fn raw_expr_key(expr: &Expr) -> Option<String> {
    match expr {
        Expr::Ident(name, _) => Some(name.clone()),
        Expr::FieldAccess { target, field, .. } => match &**target {
            Expr::This(_) => Some(format!("this.{field}")),
            Expr::Ident(obj, _) => Some(format!("{obj}.{field}")),
            _ => None,
        },
        _ => None,
    }
}

fn collect_modified_vars_expr(expr: &Expr, out: &mut HashMap<String, VarMod>) {
    let mut record = |name: &str, kind: VarMod| {
        let entry = out.entry(name.to_string()).or_insert(kind);
        *entry = entry.merge(kind);
    };
    match expr {
        Expr::Unary {
            op, expr: inner, ..
        } => {
            if let Some(name) = raw_expr_key(inner) {
                match op {
                    UnaryOp::PreInc | UnaryOp::PostInc => record(&name, VarMod::Inc),
                    UnaryOp::PreDec | UnaryOp::PostDec => record(&name, VarMod::Dec),
                    _ => {}
                }
            }
            collect_modified_vars_expr(inner, out);
        }
        Expr::Assign {
            op, target, value, ..
        } => {
            if let Some(name) = raw_expr_key(target) {
                let kind = match op {
                    AssignOp::AddAssign => match get_int_constant(value) {
                        Some(k) if k > 0 => VarMod::Inc,
                        Some(k) if k < 0 => VarMod::Dec,
                        _ => VarMod::Any,
                    },
                    AssignOp::SubAssign => match get_int_constant(value) {
                        Some(k) if k > 0 => VarMod::Dec,
                        Some(k) if k < 0 => VarMod::Inc,
                        _ => VarMod::Any,
                    },
                    _ => VarMod::Any,
                };
                record(&name, kind);
            }
            collect_modified_vars_expr(target, out);
            collect_modified_vars_expr(value, out);
        }
        Expr::Binary { left, right, .. } => {
            collect_modified_vars_expr(left, out);
            collect_modified_vars_expr(right, out);
        }
        Expr::Ternary {
            cond,
            then_expr,
            else_expr,
            ..
        } => {
            collect_modified_vars_expr(cond, out);
            collect_modified_vars_expr(then_expr, out);
            collect_modified_vars_expr(else_expr, out);
        }
        Expr::FieldAccess { target, .. } | Expr::MethodRef { target, .. } => {
            collect_modified_vars_expr(target, out);
        }
        Expr::MethodCall { target, args, .. } => {
            if let Some(t) = target {
                collect_modified_vars_expr(t, out);
            }
            for a in args {
                collect_modified_vars_expr(a, out);
            }
        }
        Expr::ArrayAccess { array, index, .. } => {
            collect_modified_vars_expr(array, out);
            collect_modified_vars_expr(index, out);
        }
        Expr::NewObject { args, .. } => {
            for a in args {
                collect_modified_vars_expr(a, out);
            }
        }
        Expr::NewArray {
            dims, initializer, ..
        } => {
            for d in dims {
                collect_modified_vars_expr(d, out);
            }
            if let Some(inits) = initializer {
                for a in inits {
                    collect_modified_vars_expr(a, out);
                }
            }
        }
        Expr::Cast { expr: inner, .. } | Expr::InstanceOf { expr: inner, .. } => {
            collect_modified_vars_expr(inner, out);
        }
        _ => {}
    }
}

fn collect_modified_vars_stmt(stmt: &Stmt) -> HashMap<String, VarMod> {
    let mut out = HashMap::new();
    collect_modified_vars_stmt_into(stmt, &mut out);
    out
}

fn collect_modified_vars_stmt_into(stmt: &Stmt, out: &mut HashMap<String, VarMod>) {
    match stmt {
        Stmt::Block(b) => {
            for s in &b.stmts {
                collect_modified_vars_stmt_into(s, out);
            }
        }
        Stmt::VarDecl { vars, .. } => {
            for (name, init) in vars {
                let entry = out.entry(name.clone()).or_insert(VarMod::Any);
                *entry = VarMod::Any;
                if let Some(e) = init {
                    collect_modified_vars_expr(e, out);
                }
            }
        }
        Stmt::Expr(e, _) => collect_modified_vars_expr(e, out),
        Stmt::If {
            cond,
            then_branch,
            else_branch,
            ..
        } => {
            collect_modified_vars_expr(cond, out);
            collect_modified_vars_stmt_into(then_branch, out);
            if let Some(el) = else_branch {
                collect_modified_vars_stmt_into(el, out);
            }
        }
        Stmt::While { cond, body, .. } | Stmt::DoWhile { cond, body, .. } => {
            collect_modified_vars_expr(cond, out);
            collect_modified_vars_stmt_into(body, out);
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
                    collect_modified_vars_stmt_into(s, out);
                }
            }
            if let Some(c) = cond {
                collect_modified_vars_expr(c, out);
            }
            if let Some(ups) = update {
                for u in ups {
                    collect_modified_vars_expr(u, out);
                }
            }
            collect_modified_vars_stmt_into(body, out);
        }
        Stmt::ForEach {
            var_name,
            iterable,
            body,
            ..
        } => {
            out.insert(var_name.clone(), VarMod::Any);
            collect_modified_vars_expr(iterable, out);
            collect_modified_vars_stmt_into(body, out);
        }
        Stmt::Switch {
            selector, cases, ..
        } => {
            collect_modified_vars_expr(selector, out);
            for c in cases {
                for s in &c.stmts {
                    collect_modified_vars_stmt_into(s, out);
                }
            }
        }
        Stmt::Return(Some(e), _) | Stmt::Throw(e, _) => collect_modified_vars_expr(e, out),
        Stmt::Try {
            resources,
            body,
            catches,
            finally_body,
            ..
        } => {
            for r in resources {
                collect_modified_vars_stmt_into(r, out);
            }
            for s in &body.stmts {
                collect_modified_vars_stmt_into(s, out);
            }
            for c in catches {
                for s in &c.body.stmts {
                    collect_modified_vars_stmt_into(s, out);
                }
            }
            if let Some(fin) = finally_body {
                for s in &fin.stmts {
                    collect_modified_vars_stmt_into(s, out);
                }
            }
        }
        Stmt::Assert { cond, msg, .. } => {
            collect_modified_vars_expr(cond, out);
            if let Some(m) = msg {
                collect_modified_vars_expr(m, out);
            }
        }
        Stmt::Synchronized { lock, body, .. } => {
            collect_modified_vars_expr(lock, out);
            for s in &body.stmts {
                collect_modified_vars_stmt_into(s, out);
            }
        }
        Stmt::Return(None, _) | Stmt::Break(_, _) | Stmt::Continue(_, _) | Stmt::Empty(_) => {}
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
        Stmt::Break(_, _) => true,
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
        Stmt::Synchronized { body, .. } => body.stmts.iter().any(stmt_has_break),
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

fn len_smt_var(arr_name: &str) -> String {
    format!("__kv_len_{}", smt_safe_ident(arr_name))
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

fn java_int_expr_to_vir(
    expr: &Expr,
    env: &Env,
    vars: &mut HashMap<String, String>,
    arrs: &mut Vec<String>,
) -> Option<VirExpr> {
    match expr {
        Expr::Int(v, _) => Some(VirExpr::ConstInt(*v as i128, 64)),
        Expr::CharLit(c, _) => Some(VirExpr::ConstInt((*c as u32) as i128, 64)),
        Expr::Ident(_, _) => {
            let key = expr_path_key(expr, env)?;
            let sv = smt_safe_ident(&key);
            vars.insert(sv.clone(), key);
            Some(VirExpr::Var(sv))
        }
        Expr::FieldAccess { target, field, .. } => {
            if field == "length" {
                let arr_name = expr_path_key(target, env)?;
                if !arrs.contains(&arr_name) {
                    arrs.push(arr_name.clone());
                }
                Some(VirExpr::Var(len_smt_var(&arr_name)))
            } else {
                let key = expr_path_key(expr, env)?;
                let sv = smt_safe_ident(&key);
                vars.insert(sv.clone(), key);
                Some(VirExpr::Var(sv))
            }
        }
        Expr::Unary {
            op, expr: inner, ..
        } => {
            let iv = java_int_expr_to_vir(inner, env, vars, arrs)?;
            match op {
                UnaryOp::Plus => Some(iv),
                UnaryOp::Minus => Some(VirExpr::Unary(VirUnaryOp::Neg, Box::new(iv))),
                _ => None,
            }
        }
        Expr::Cast {
            target_ty,
            expr: inner,
            ..
        } if target_ty.is_primitive
            && matches!(target_ty.name.as_str(), "int" | "long" | "short" | "byte") =>
        {
            java_int_expr_to_vir(inner, env, vars, arrs)
        }
        Expr::Binary {
            op, left, right, ..
        } => {
            let lv = java_int_expr_to_vir(left, env, vars, arrs)?;
            let rv = java_int_expr_to_vir(right, env, vars, arrs)?;
            match op {
                BinaryOp::Add => Some(VirExpr::Binary(VirBinaryOp::Add, Box::new(lv), Box::new(rv))),
                BinaryOp::Sub => Some(VirExpr::Binary(VirBinaryOp::Sub, Box::new(lv), Box::new(rv))),
                BinaryOp::Mul => {
                    let l_const = get_int_constant(left).is_some();
                    let r_const = get_int_constant(right).is_some();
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
                BinaryOp::Shl => Some(VirExpr::Binary(VirBinaryOp::Shl, Box::new(lv), Box::new(rv))),
                BinaryOp::Shr | BinaryOp::Ushr => {
                    Some(VirExpr::Binary(VirBinaryOp::Shr, Box::new(lv), Box::new(rv)))
                }
                _ => None,
            }
        }
        _ => None,
    }
}

fn record_array_len_relation(arr_name: &str, dim_expr: &Expr, env: &mut Env) {
    let mut vars = HashMap::new();
    let mut arrs = Vec::new();
    if let Some(dim_vir) = java_int_expr_to_vir(dim_expr, env, &mut vars, &mut arrs) {
        if !vars.is_empty() {
            let eq = VirExpr::Binary(
                VirBinaryOp::Eq,
                Box::new(VirExpr::Var(len_smt_var(arr_name))),
                Box::new(dim_vir),
            );
            let var_names: Vec<String> = vars.into_values().collect();
            env.length_rel_assumptions
                .push((arr_name.to_string(), eq, var_names));
        }
    }
}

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

fn apply_interval_guard(name: &str, op: BinaryOp, rhs_iv: &Interval, env: &mut Env) {
    match op {
        BinaryOp::Eq if rhs_iv.is_constant() => refine_eq(name, rhs_iv.min, env),
        BinaryOp::Lt if rhs_iv.has_upper_bound() => {
            refine_max(name, rhs_iv.max.saturating_sub(1), env)
        }
        BinaryOp::Le if rhs_iv.has_upper_bound() => refine_max(name, rhs_iv.max, env),
        BinaryOp::Gt if rhs_iv.has_lower_bound() => {
            refine_min(name, rhs_iv.min.saturating_add(1), env)
        }
        BinaryOp::Ge if rhs_iv.has_lower_bound() => refine_min(name, rhs_iv.min, env),
        _ => {}
    }
}

fn apply_len_const_guard(arr: &str, op: BinaryOp, c: i64, env: &mut Env) {
    match op {
        BinaryOp::Eq => {
            if c >= 0 {
                refine_len_min(arr, c, env);
                refine_len_max(arr, c, env);
            }
        }
        BinaryOp::Gt => refine_len_min(arr, c.saturating_add(1).max(0), env),
        BinaryOp::Ge => refine_len_min(arr, c.max(0), env),
        BinaryOp::Lt => refine_len_max(arr, c.saturating_sub(1), env),
        BinaryOp::Le => refine_len_max(arr, c, env),
        _ => {}
    }
}

// ─── JAVA-TO-VIR LOWERING ────────────────────────────────────────────────────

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
            ty: java_type_to_vir(&p.ty),
        })
        .collect();
    let return_type = method
        .return_ty
        .as_ref()
        .map(java_type_to_vir)
        .unwrap_or_else(|| VirType::Tuple(vec![]));

    let mut builder = JavaVirBuilder::new();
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
            ty: java_type_to_vir(&p.ty),
        })
        .collect();

    let mut builder = JavaVirBuilder::new();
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

fn java_type_to_vir(ty: &JavaType) -> VirType {
    let base = if ty.is_primitive {
        match ty.name.as_str() {
            "boolean" => VirType::Bool,
            "byte" => VirType::Int(8),
            "short" => VirType::Int(16),
            "char" => VirType::Uint(16),
            "int" => VirType::Int(32),
            "long" => VirType::Int(64),
            "float" => VirType::Float(32),
            "double" => VirType::Float(64),
            "void" => VirType::Tuple(vec![]),
            _ => VirType::Custom(ty.name.clone()),
        }
    } else {
        VirType::Custom(ty.name.clone())
    };
    let mut wrapped = base;
    for _ in 0..ty.array_dims {
        wrapped = VirType::Array(Box::new(wrapped), 0);
    }
    wrapped
}

struct JavaVirBuilder {
    blocks: Vec<VirBasicBlock>,
    cur_label: String,
    cur_stmts: Vec<VirStatement>,
    sealed: bool,
    next_id: usize,
}

impl JavaVirBuilder {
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

                let else_term = if let Some(el) = else_branch {
                    self.start_block(else_lbl);
                    let et = self.lower_stmt(el, break_target, continue_target);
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
                if let Some(Expr::Ternary {
                    cond,
                    then_expr,
                    else_expr,
                    line,
                }) = opt_e
                {
                    let cond_v = self.lower_expr(cond);
                    let then_lbl = self.fresh_label("ret_then");
                    let else_lbl = self.fresh_label("ret_else");
                    self.seal(VirTerminator::Branch {
                        guard: cond_v,
                        then_block: then_lbl.clone(),
                        else_block: else_lbl.clone(),
                    });
                    self.start_block(then_lbl);
                    let t_stmt = Stmt::Return(Some((**then_expr).clone()), *line);
                    self.lower_stmt(&t_stmt, break_target, continue_target);
                    self.start_block(else_lbl);
                    let e_stmt = Stmt::Return(Some((**else_expr).clone()), *line);
                    self.lower_stmt(&e_stmt, break_target, continue_target);
                    return true;
                }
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
                resources,
                body,
                catches,
                finally_body,
                ..
            } => {
                for r in resources {
                    self.lower_stmt(r, break_target, continue_target);
                }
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
            Stmt::Assert { cond, msg, .. } => {
                let cv = self.lower_expr(cond);
                if let Some(m) = msg {
                    let _ = self.lower_expr(m);
                }
                self.cur_stmts
                    .push(VirStatement::Assert(cv, DiagnosticKind::UserAssertion));
                false
            }
            Stmt::Synchronized { lock, body, .. } => {
                let lv = self.lower_expr(lock);
                let tok = self.fresh_tmp();
                self.cur_stmts.push(VirStatement::Acquire(tok.clone()));
                let _ = lv;
                let bt = self.lower_block(body, break_target, continue_target);
                if !bt {
                    self.cur_stmts.push(VirStatement::Release(tok));
                }
                bt
            }
            Stmt::Break(_, _) => {
                if let Some(bt) = break_target {
                    self.seal(VirTerminator::Goto(bt.to_string()));
                    true
                } else {
                    false
                }
            }
            Stmt::Continue(_, _) => {
                if let Some(ct) = continue_target {
                    self.seal(VirTerminator::Goto(ct.to_string()));
                    true
                } else {
                    false
                }
            }
            Stmt::Empty(_) => false,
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
                        AssignOp::ShrAssign | AssignOp::UshrAssign => VirExpr::Binary(
                            VirBinaryOp::Shr,
                            Box::new(VirExpr::Var(name.clone())),
                            Box::new(rhs),
                        ),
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
            Expr::Null(_) => VirExpr::ConstInt(0, 64),
            Expr::Bool(b, _) => VirExpr::ConstBool(*b),
            Expr::Int(v, _) => VirExpr::ConstInt(*v as i128, 64),
            Expr::Float(f, _) => VirExpr::ConstFloat(f.to_string()),
            Expr::StringLit(s, _) => VirExpr::Var(format!("__str_{}", s.len())),
            Expr::CharLit(c, _) => VirExpr::ConstInt((*c as u32) as i128, 16),
            Expr::ClassLiteral(c, _) => VirExpr::Var(c.clone()),
            Expr::Ident(name, _) => VirExpr::Var(name.clone()),
            Expr::This(_) => VirExpr::Var("this".to_string()),
            Expr::Super(_) => VirExpr::Var("super".to_string()),
            Expr::FieldAccess { target, field, .. } => {
                let t = self.lower_expr(target);
                if field == "length" {
                    if let VirExpr::Var(arr) = t {
                        return VirExpr::Var(format!("{arr}.length"));
                    }
                }
                VirExpr::Load {
                    mem_token: "heap".to_string(),
                    address: Box::new(t),
                    ty: VirType::Custom(field.clone()),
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
            Expr::ArrayAccess { array, index, .. } => {
                let arr_v = self.lower_expr(array);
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
                        Box::new(arr_v),
                        Box::new(idx_v),
                    )),
                    ty: VirType::Int(32),
                }
            }
            Expr::NewObject { ty, args, .. } => {
                let vargs: Vec<VirExpr> = args.iter().map(|a| self.lower_expr(a)).collect();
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
            Expr::Cast { expr: inner, .. } => self.lower_expr(inner),
            Expr::InstanceOf { expr: inner, .. } => {
                let _ = self.lower_expr(inner);
                VirExpr::ConstBool(true)
            }
            Expr::Unary {
                op, expr: inner, ..
            } => {
                let v = self.lower_expr(inner);
                match op {
                    UnaryOp::Plus => v,
                    UnaryOp::Minus => VirExpr::Unary(VirUnaryOp::Neg, Box::new(v)),
                    UnaryOp::Not => VirExpr::Unary(VirUnaryOp::Not, Box::new(v)),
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
                    UnaryOp::BitNot => VirExpr::Unary(VirUnaryOp::Not, Box::new(v)),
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
                    BinaryOp::Shr | BinaryOp::Ushr => VirBinaryOp::Shr,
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
            Expr::Assign {
                op, target, value, ..
            } => {
                self.lower_expr_effects(expr);
                let _ = (op, value);
                self.lower_expr(target)
            }
            Expr::Lambda { .. } | Expr::MethodRef { .. } => VirExpr::ConstInt(0, 64),
        }
    }
}
