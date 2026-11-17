#![allow(dead_code, unused_variables, unused_imports)]

//! Kotlin source language frontend for Keller-VIR (`D1`).
//!
//! Covers 4 core Kotlin defect classes with `QF_BV` Z3 discharge and `ProgramSummaries`:
//! 1. `kotlin-npe`: unsafe `!!` on nullable/unknown values, or `requireNotNull(null)` / `checkNotNull(null)`.
//! 2. `kotlin-array-oob`: array/list indexing `arr[i]` outside `[0, size)`.
//! 3. `kotlin-div-by-zero`: integer division/modulo by zero without guard.
//! 4. `kotlin-cast`: unsafe `x as T` without `is T` smart-cast guard (`x as? T` is safe).

use crate::langaudit::{collect_files, Finding, LangAudit};
use crate::python::solver::SolverVerdict;
use crate::vir::ast::{VirBinaryOp, VirExpr};
use crate::vir::interproc::{FunctionSummary, ProgramSummaries, VirInterval};
use crate::vir::obligations::discharge_vir_obligation_bv;
use std::collections::{HashMap, HashSet};
use std::fs;
use std::path::Path;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum NullState {
    NonNull,
    Nullable,
    DefinitelyNull,
    Unknown,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Interval {
    min: i64,
    max: i64,
}

const IV_MIN: i64 = -1_000_000_000;
const IV_MAX: i64 = 1_000_000_000;

impl Interval {
    fn point(v: i64) -> Self {
        Self { min: v, max: v }
    }
    fn unknown() -> Self {
        Self { min: IV_MIN, max: IV_MAX }
    }
    fn is_constant(self) -> bool {
        self.min == self.max
    }
    fn contains_zero(self) -> bool {
        self.min <= 0 && self.max >= 0
    }
    fn union(self, other: Self) -> Self {
        Self {
            min: self.min.min(other.min),
            max: self.max.max(other.max),
        }
    }
}

#[derive(Debug, Clone, Default)]
struct KtEnv {
    nulls: HashMap<String, NullState>,
    intervals: HashMap<String, Interval>,
    array_sizes: HashMap<String, usize>,
    loop_bounds: HashMap<String, String>,
    non_zero: HashSet<String>,
    type_guards: HashSet<(String, String)>,
    /// Parameters and `val`/`var` names of the current function.  A bare identifier that
    /// is not declared here is a type or companion reference, not a value.
    locals: HashSet<String>,
    /// Receivers known to be `Map`-like (`Map`, `Headers`, `Attributes`, `CoroutineContext`):
    /// their `[]` is an `operator get`, never an array index.
    map_like: HashSet<String>,
    /// Containers proven non-empty (`isNotEmpty()`, `String.lines()`, `String.split(...)`):
    /// for them index `0` is in range, larger constant indices are not implied.
    non_empty: HashSet<String>,
    /// `val n = arr.size`: `n` names the length of `arr`, so `i < n` bounds `i` by `arr`.
    /// Only declared once — the length is re-read wherever it is used to index.
    len_alias: HashMap<String, String>,
}

struct KtAnalyzer<'a> {
    file: &'a str,
    summaries: &'a ProgramSummaries,
    map_vars: HashSet<String>,
    /// `const val` names of the current file folded to their integer value.
    consts: HashMap<String, i64>,
    obligations_total: usize,
    obligations_proved_safe: usize,
    findings: Vec<Finding>,
    next_id: usize,
}

impl<'a> KtAnalyzer<'a> {
    fn new(file: &'a str, summaries: &'a ProgramSummaries) -> Self {
        Self {
            file,
            summaries,
            map_vars: HashSet::new(),
            consts: HashMap::new(),
            obligations_total: 0,
            obligations_proved_safe: 0,
            findings: Vec::new(),
            next_id: 0,
        }
    }

    fn fresh_id(&mut self, tag: &str) -> String {
        self.next_id += 1;
        format!("kt_{tag}_{}", self.next_id)
    }

    fn emit(&mut self, line: usize, class: &str, verdict: &str, message: String) {
        self.findings.push(Finding {
            file: self.file.to_string(),
            line,
            class: class.to_string(),
            verdict: verdict.to_string(),
            message,
        });
    }

    fn eval_interval(&self, expr: &str, env: &KtEnv) -> Interval {
        let t = expr.trim();
        if let Some(v) = parse_kt_int_literal(t) {
            return Interval::point(v.clamp(IV_MIN, IV_MAX));
        }
        if let Some(&v) = self.consts.get(t) {
            return Interval::point(v.clamp(IV_MIN, IV_MAX));
        }
        if let Some(iv) = env.intervals.get(t) {
            return *iv;
        }
        if let Some(dot_pos) = t.strip_suffix(".size").or_else(|| t.strip_suffix(".length")) {
            let base = dot_pos.trim();
            if let Some(&sz) = env.array_sizes.get(base) {
                return Interval::point(sz as i64);
            }
            return Interval { min: 0, max: IV_MAX };
        }
        if let Some(lp) = t.find('(') {
            let fname = t[..lp].trim();
            if let Some(sum) = self.summaries.get(fname) {
                if let Some(riv) = sum.return_interval {
                    return Interval {
                        min: riv.min.clamp(IV_MIN as i128, IV_MAX as i128) as i64,
                        max: riv.max.clamp(IV_MIN as i128, IV_MAX as i128) as i64,
                    };
                }
            }
        }
        if let Some((l, r)) = split_binop(t, '+') {
            let a = self.eval_interval(l, env);
            let b = self.eval_interval(r, env);
            return Interval {
                min: a.min.saturating_add(b.min).clamp(IV_MIN, IV_MAX),
                max: a.max.saturating_add(b.max).clamp(IV_MIN, IV_MAX),
            };
        }
        if let Some((l, r)) = split_binop(t, '-') {
            let a = self.eval_interval(l, env);
            let b = self.eval_interval(r, env);
            return Interval {
                min: a.min.saturating_sub(b.max).clamp(IV_MIN, IV_MAX),
                max: a.max.saturating_sub(b.min).clamp(IV_MIN, IV_MAX),
            };
        }
        Interval::unknown()
    }

    fn eval_null(&self, expr: &str, env: &KtEnv) -> NullState {
        let t = expr.trim();
        if t == "null" {
            return NullState::DefinitelyNull;
        }
        if t.starts_with('"')
            || t.parse::<i64>().is_ok()
            || t == "true"
            || t == "false"
            || t.starts_with("intArrayOf(")
            || t.starts_with("arrayOf(")
            || t.starts_with("listOf(")
            || t.starts_with("mutableListOf(")
            || t.starts_with("IntArray(")
        {
            return NullState::NonNull;
        }
        if let Some(pos) = t.find("?:") {
            let rhs = t[pos + 2..].trim();
            if !rhs.starts_with("return") && !rhs.starts_with("throw") {
                let rnull = self.eval_null(rhs, env);
                if rnull == NullState::NonNull {
                    return NullState::NonNull;
                }
            }
        }
        if let Some(&st) = env.nulls.get(t) {
            return st;
        }
        if let Some(lp) = t.find('(') {
            let fname = t[..lp].trim();
            if fname.chars().next().is_some_and(|c| c.is_ascii_uppercase())
                && fname.chars().all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '.')
            {
                return NullState::NonNull;
            }
            if let Some(sum) = self.summaries.get(fname) {
                if sum.returns_alloc_extent.is_some() {
                    return NullState::NonNull;
                }
            }
        }
        NullState::Unknown
    }

    fn check_not_null_assert(&mut self, expr: &str, env: &KtEnv, line: usize) {
        let mut rest = expr;
        while let Some(pos) = rest.find("!!") {
            let target = extract_trailing_ident(&rest[..pos]);
            if !target.is_empty() {
                self.obligations_total += 1;
                match env.nulls.get(&target).copied().unwrap_or(NullState::Unknown) {
                    NullState::NonNull => {
                        self.obligations_proved_safe += 1;
                    }
                    NullState::DefinitelyNull => {
                        self.emit(
                            line,
                            "kotlin-npe",
                            "proved-defect",
                            format!("Unsafe not-null assertion `{target}!!` on definitely null value"),
                        );
                    }
                    NullState::Nullable | NullState::Unknown => {
                        self.emit(
                            line,
                            "kotlin-npe",
                            "possible-defect",
                            format!("Unsafe not-null assertion `{target}!!` without prior null check"),
                        );
                    }
                }
            }
            rest = &rest[pos + 2..];
        }
    }

    fn check_div_zero(&mut self, line_txt: &str, env: &KtEnv, fn_name: &str, line: usize) {
        let cleaned = strip_kotlin_strings(line_txt);
        let line_txt = cleaned.as_str();
        for op in ['/', '%'] {
            let mut idx = 0usize;
            let bytes = line_txt.as_bytes();
            while idx < bytes.len() {
                if bytes[idx] == op as u8
                    && (op != '/' || (bytes.get(idx + 1) != Some(&b'/') && idx.checked_sub(1).and_then(|p| bytes.get(p)) != Some(&b'/')))
                {
                    let rhs_raw = line_txt[idx + 1..].trim();
                    let rhs_tok = extract_leading_expr(rhs_raw);
                    if !rhs_tok.is_empty() {
                        self.obligations_total += 1;
                        if env.non_zero.contains(&rhs_tok)
                            || self.consts.get(&rhs_tok).map_or(false, |v| *v != 0)
                            || kt_float_literal_nonzero(&rhs_tok) == Some(true)
                        {
                            self.obligations_proved_safe += 1;
                        } else {
                            let iv = self.eval_interval(&rhs_tok, env);
                            if !iv.contains_zero() {
                                self.obligations_proved_safe += 1;
                            } else {
                                let var_name = if is_ident(&rhs_tok) {
                                    rhs_tok.clone()
                                } else {
                                    "divisor".to_string()
                                };
                                let path_cond = if iv.is_constant() {
                                    Some(VirExpr::Binary(
                                        VirBinaryOp::Eq,
                                        Box::new(VirExpr::Var(var_name.clone())),
                                        Box::new(VirExpr::ConstInt(iv.min as i128, 32)),
                                    ))
                                } else if iv.min > IV_MIN && iv.max < IV_MAX {
                                    Some(VirExpr::Binary(
                                        VirBinaryOp::And,
                                        Box::new(VirExpr::Binary(
                                            VirBinaryOp::Ge,
                                            Box::new(VirExpr::Var(var_name.clone())),
                                            Box::new(VirExpr::ConstInt(iv.min as i128, 32)),
                                        )),
                                        Box::new(VirExpr::Binary(
                                            VirBinaryOp::Le,
                                            Box::new(VirExpr::Var(var_name.clone())),
                                            Box::new(VirExpr::ConstInt(iv.max as i128, 32)),
                                        )),
                                    ))
                                } else {
                                    None
                                };
                                let mut assumptions = Vec::new();
                                if let Some(pc) = path_cond {
                                    assumptions.push(pc);
                                }
                                let violation = VirExpr::Binary(
                                    VirBinaryOp::Eq,
                                    Box::new(VirExpr::Var(var_name.clone())),
                                    Box::new(VirExpr::ConstInt(0, 32)),
                                );
                                match discharge_vir_obligation_bv(
                                    &assumptions,
                                    &violation,
                                    &[var_name],
                                    32,
                                    true,
                                    2000,
                                ) {
                                    SolverVerdict::Pass => {
                                        self.obligations_proved_safe += 1;
                                    }
                                    SolverVerdict::Fail { model } if iv.is_constant() => {
                                        let w = format_z3_witness(&model);
                                        self.emit(
                                            line,
                                            "kotlin-div-by-zero",
                                            "proved-defect",
                                            format!("Division by zero on `{rhs_tok}`{w}"),
                                        );
                                    }
                                    SolverVerdict::Fail { .. } | SolverVerdict::Warn { .. } => {
                                        self.emit(
                                            line,
                                            "kotlin-div-by-zero",
                                            "possible-defect",
                                            format!("Potential division by zero on `{rhs_tok}`"),
                                        );
                                    }
                                }
                            }
                        }
                    }
                }
                idx += 1;
            }
        }
    }

    fn check_array_access(&mut self, line_txt: &str, env: &KtEnv, fn_name: &str, line: usize) {
        let cleaned = strip_kotlin_strings(line_txt);
        let mut search = cleaned.as_str();
        while let Some(lb) = search.find('[') {
            if let Some(rb_rel) = search[lb + 1..].find(']') {
                let arr_name = extract_trailing_ident(&search[..lb]);
                let idx_expr = search[lb + 1..lb + 1 + rb_rel].trim();
                if !arr_name.is_empty()
                    && !idx_expr.is_empty()
                    && !is_map_or_string_key(idx_expr)
                    && !is_non_int_index(idx_expr, env)
                    && !self.map_vars.contains(&arr_name)
                    && !env.map_like.contains(&arr_name)
                {
                    self.obligations_total += 1;
                    let bounded = env.loop_bounds.get(idx_expr).map(|s| s.as_str()) == Some(arr_name.as_str());
                    let idx_iv = self.eval_interval(idx_expr, env);
                    let known_sz = env.array_sizes.get(&arr_name).copied();

                    if (bounded && idx_iv.min >= 0)
                        || (env.non_empty.contains(&arr_name)
                            && idx_iv.is_constant()
                            && idx_iv.min == 0)
                    {
                        self.obligations_proved_safe += 1;
                    } else if let Some(sz) = known_sz {
                        if idx_iv.min >= 0 && idx_iv.max < sz as i64 {
                            self.obligations_proved_safe += 1;
                        } else if idx_iv.is_constant() && (idx_iv.min < 0 || idx_iv.min >= sz as i64) {
                            let assumption = VirExpr::Binary(
                                VirBinaryOp::Eq,
                                Box::new(VirExpr::Var("idx".to_string())),
                                Box::new(VirExpr::ConstInt(idx_iv.min as i128, 32)),
                            );
                            let violation = VirExpr::Binary(
                                VirBinaryOp::Or,
                                Box::new(VirExpr::Binary(
                                    VirBinaryOp::Lt,
                                    Box::new(VirExpr::Var("idx".to_string())),
                                    Box::new(VirExpr::ConstInt(0, 32)),
                                )),
                                Box::new(VirExpr::Binary(
                                    VirBinaryOp::Ge,
                                    Box::new(VirExpr::Var("idx".to_string())),
                                    Box::new(VirExpr::ConstInt(sz as i128, 32)),
                                )),
                            );
                            let suffix = match discharge_vir_obligation_bv(
                                &[assumption],
                                &violation,
                                &["idx".to_string()],
                                32,
                                true,
                                2000,
                            ) {
                                SolverVerdict::Fail { model } => format_z3_witness(&model),
                                _ => String::new(),
                            };
                            self.emit(
                                line,
                                "kotlin-array-oob",
                                "proved-defect",
                                format!("Index {} out of bounds for `{arr_name}` (size {sz}){suffix}", idx_iv.min),
                            );
                        } else {
                            self.emit(
                                line,
                                "kotlin-array-oob",
                                "possible-defect",
                                format!("Potential out-of-bounds access `{arr_name}[{idx_expr}]` (size {sz})"),
                            );
                        }
                    } else {
                        self.emit(
                            line,
                            "kotlin-array-oob",
                            "possible-defect",
                            format!("Unchecked index access `{arr_name}[{idx_expr}]` without bounds guard"),
                        );
                    }
                }
                search = &search[lb + 1 + rb_rel + 1..];
            } else {
                break;
            }
        }
    }

    fn check_cast(&mut self, line_txt: &str, env: &KtEnv, line: usize) {
        let cleaned = strip_kotlin_strings(line_txt);
        let mut rest = cleaned.as_str();
        while let Some(pos) = rest.find(" as ") {
            let after = rest[pos + 4..].trim();
            if !after.starts_with('?') {
                let var = extract_trailing_ident(&rest[..pos]);
                let target_ty: String = after
                    .chars()
                    .take_while(|c| c.is_ascii_alphanumeric() || *c == '_' || *c == '?')
                    .collect();
                if !var.is_empty() && !target_ty.is_empty() {
                    self.obligations_total += 1;
                    let base_ty = target_ty.trim_end_matches('?').to_string();
                    // A cast to a type parameter (`as T`, `as E`) is erased on the JVM and
                    // therefore cannot throw a ClassCastException.
                    let erased = base_ty.len() == 1
                        && base_ty.chars().next().map(|c| c.is_uppercase()).unwrap_or(false)
                        && !target_ty.contains('<');
                    if erased || env.type_guards.contains(&(var.clone(), base_ty.clone())) {
                        self.obligations_proved_safe += 1;
                    } else {
                        self.emit(
                            line,
                            "kotlin-cast",
                            "possible-defect",
                            format!("Unsafe cast `{var} as {target_ty}` without `is {base_ty}` check"),
                        );
                    }
                }
            }
            rest = &rest[pos + 4..];
        }
    }

    fn analyze_function(&mut self, f: &KtFunction) -> FunctionSummary {
        let mut env = KtEnv::default();
        for (pname, pty) in &f.params {
            let is_nullable = pty.trim().ends_with('?');
            env.nulls.insert(
                pname.clone(),
                if is_nullable { NullState::Nullable } else { NullState::NonNull },
            );
            env.intervals.insert(pname.clone(), Interval::unknown());
            env.locals.insert(pname.clone());
            if is_map_like_type(pty) {
                env.map_like.insert(pname.clone());
            }
        }
        // Every `val`/`var` of the body counts as a declared value, so an uppercase name is
        // only treated as a type reference when nothing declares it.
        for (_, l) in &f.lines {
            let t = strip_line_comment(l).trim();
            for kw in ["val ", "var "] {
                if let Some(pos) = t.find(kw) {
                    let name: String = t[pos + kw.len()..]
                        .trim_start()
                        .chars()
                        .take_while(|c| c.is_alphanumeric() || *c == '_')
                        .collect();
                    if !name.is_empty() {
                        env.locals.insert(name);
                    }
                }
            }
            if let Some(inner) = t.strip_prefix("for (").or_else(|| t.strip_prefix("for(")) {
                if let Some((v, _)) = inner.split_once(" in ") {
                    let v = v.trim();
                    if is_ident(v) {
                        env.locals.insert(v.to_string());
                    }
                }
            }
        }

        let mut scope_stack: Vec<KtEnv> = Vec::new();
        let mut ret_iv: Option<Interval> = None;
        let mut ret_non_null = true;
        let mut in_raw_string = false;
        let mut last_by_var: Option<String> = None;

        for (idx, (line_num, raw)) in f.lines.iter().enumerate() {
            let tq_count = raw.matches("\"\"\"").count();
            if in_raw_string {
                if tq_count % 2 == 1 {
                    in_raw_string = false;
                }
                continue;
            }
            if tq_count % 2 == 1 {
                in_raw_string = true;
                continue;
            }

            let line = strip_line_comment(raw).trim();
            if line.is_empty() {
                continue;
            }

            if line == "}" || line.starts_with("} else") {
                if let Some(prev) = scope_stack.pop() {
                    env = prev;
                }
                if line.starts_with("} else") {
                    scope_stack.push(env.clone());
                }
                continue;
            }

            // Early-return null/type/size guards: if (x == null) return ...
            if line.starts_with("if ") || line.starts_with("if(") {
                let cond = extract_paren_inner(line).unwrap_or("");
                let next_is_exit = !line.ends_with('{')
                    && f.lines[idx + 1..]
                        .iter()
                        .map(|(_, l)| strip_line_comment(l).trim())
                        .find(|l| !l.is_empty())
                        .map_or(false, |l| l.starts_with("return") || l.starts_with("throw"));
                if ((line.contains("return") || line.contains("throw")) && !line.ends_with('{')) || next_is_exit {
                    apply_kt_guard(cond, false, &mut env);
                } else if line.ends_with('{') {
                    scope_stack.push(env.clone());
                    apply_kt_guard(cond, true, &mut env);
                }
                continue;
            }

            // `while (i < arr.size) {` — the body only runs with the condition true.
            if (line.starts_with("while ") || line.starts_with("while(")) && line.ends_with('{') {
                scope_stack.push(env.clone());
                if let Some(cond) = extract_paren_inner(line) {
                    apply_kt_guard(cond, true, &mut env);
                }
                continue;
            }

            // Loops: for (i in 0 until arr.size) / for (i in 0..arr.size - 1) / for (i in arr.indices)
            if line.starts_with("for ") || line.starts_with("for(") {
                scope_stack.push(env.clone());
                if let Some(inner) = extract_paren_inner(line) {
                    apply_kt_for_loop(inner, &mut env);
                }
                continue;
            }

            // Preconditions: require / requireNotNull / check / checkNotNull
            for req in ["requireNotNull(", "checkNotNull("] {
                if let Some(pos) = line.find(req) {
                    if let Some(arg) = extract_call_arg(&line[pos + req.len()..]) {
                        self.obligations_total += 1;
                        let st = self.eval_null(arg, &env);
                        if st == NullState::DefinitelyNull {
                            self.emit(
                                *line_num,
                                "kotlin-npe",
                                "proved-defect",
                                format!("`{req}null)` will always throw IllegalArgumentException/IllegalStateException"),
                            );
                        } else {
                            self.obligations_proved_safe += 1;
                            if is_ident(arg) {
                                env.nulls.insert(arg.to_string(), NullState::NonNull);
                            }
                        }
                    }
                }
            }
            for req in ["require(", "check("] {
                if let Some(pos) = line.find(req) {
                    if let Some(arg) = extract_call_arg(&line[pos + req.len()..]) {
                        apply_kt_guard(arg, true, &mut env);
                    }
                }
            }

            // Elvis early return narrowing: val v = x ?: return ...
            if let Some(elvis_pos) = line.find("?:") {
                let rhs = line[elvis_pos + 2..].trim();
                if rhs.starts_with("return") || rhs.starts_with("throw") {
                    let lhs_ident = extract_trailing_ident(&line[..elvis_pos]);
                    if !lhs_ident.is_empty() {
                        env.nulls.insert(lhs_ident, NullState::NonNull);
                    }
                }
            }

            // Variable declarations: val/var name[: Type] = expr
            if let Some((vname, decl_ty, rhs)) = parse_val_var_decl(line) {
                let rhs_l = rhs.trim();
                if rhs_l.starts_with("mapOf(")
                    || rhs_l.starts_with("mutableMapOf(")
                    || rhs_l.starts_with("hashMapOf(")
                    || rhs_l.starts_with("linkedMapOf(")
                    || rhs_l.starts_with("sortedMapOf(")
                    || rhs_l.starts_with("emptyMap(")
                    || decl_ty.as_deref().map_or(false, is_map_like_type)
                {
                    env.map_like.insert(vname.clone());
                }
                if let Some(sz) = parse_kt_array_size(rhs) {
                    env.array_sizes.insert(vname.clone(), sz);
                }
                if let Some(arr) = rhs_l.strip_suffix(".size").or_else(|| rhs_l.strip_suffix(".length")) {
                    let b = arr.trim();
                    if is_ident(b) {
                        env.len_alias.insert(vname.clone(), b.to_string());
                    }
                }
                if rhs_l.ends_with(".lines()")
                    || rhs_l.ends_with(".linesSequence()")
                    || rhs_l.contains(".split(")
                {
                    // `String.lines()`/`linesSequence()`/`split(...)` always yield at least
                    // one element, even for the empty string.
                    env.non_empty.insert(vname.clone());
                }
                let iv = self.eval_interval(rhs, &env);
                env.intervals.insert(vname.clone(), iv);
                if !iv.contains_zero() {
                    env.non_zero.insert(vname.clone());
                } else {
                    env.non_zero.remove(&vname);
                }
                let nst = if decl_ty.as_deref().map_or(false, |t| t.trim().ends_with('?'))
                    && rhs.trim() == "null"
                {
                    NullState::DefinitelyNull
                } else {
                    self.eval_null(rhs, &env)
                };
                env.nulls.insert(vname, nst);
            } else if let Some(by_pos) = line.find(" by ") {
                let lhs = line[..by_pos].trim();
                if let Some(vname) = lhs
                    .strip_prefix("val ")
                    .or_else(|| lhs.strip_prefix("var "))
                    .map(|s| s.trim())
                    .filter(|s| is_ident(s))
                {
                    let rhs = line[by_pos + 4..].trim();
                    if let Some(def_pos) = rhs.find(".default(") {
                        let def_raw = rhs[def_pos + 9..].trim();
                        let def_arg = def_raw.strip_suffix(')').unwrap_or(def_raw).trim();
                        if let Some(sz) = parse_kt_array_size(def_arg) {
                            env.array_sizes.insert(vname.to_string(), sz);
                        }
                    } else {
                        last_by_var = Some(vname.to_string());
                    }
                    env.nulls.insert(vname.to_string(), NullState::NonNull);
                }
            } else if let Some(def_pos) = line.find(".default(") {
                if let Some(vname) = last_by_var.take() {
                    let def_raw = line[def_pos + 9..].trim();
                    let def_arg = def_raw.strip_suffix(')').unwrap_or(def_raw).trim();
                    if let Some(sz) = parse_kt_array_size(def_arg) {
                        env.array_sizes.insert(vname, sz);
                    }
                }
            } else if let Some((lhs, rhs)) = line.split_once('=') {
                let lhs_t = lhs.trim();
                let rhs_t = rhs.trim();
                if !rhs_t.starts_with('=')
                    && !lhs_t.ends_with('!')
                    && !lhs_t.ends_with('<')
                    && !lhs_t.ends_with('>')
                    && !lhs_t.ends_with('+')
                    && !lhs_t.ends_with('-')
                    && !lhs_t.ends_with('*')
                    && !lhs_t.ends_with('/')
                    && is_ident(lhs_t)
                {
                    if let Some(sz) = parse_kt_array_size(rhs_t) {
                        env.array_sizes.insert(lhs_t.to_string(), sz);
                    }
                    let iv = self.eval_interval(rhs_t, &env);
                    env.intervals.insert(lhs_t.to_string(), iv);
                    if !iv.contains_zero() {
                        env.non_zero.insert(lhs_t.to_string());
                    } else {
                        env.non_zero.remove(lhs_t);
                    }
                    let nst = if rhs_t == "null" {
                        NullState::DefinitelyNull
                    } else {
                        self.eval_null(rhs_t, &env)
                    };
                    env.nulls.insert(lhs_t.to_string(), nst);
                }
            }

            self.check_not_null_assert(line, &env, *line_num);
            self.check_div_zero(line, &env, &f.name, *line_num);
            self.check_array_access(line, &env, &f.name, *line_num);
            self.check_cast(line, &env, *line_num);

            if let Some(ret_expr) = line.strip_prefix("return ") {
                let iv = self.eval_interval(ret_expr, &env);
                ret_iv = Some(match ret_iv {
                    Some(prev) => prev.union(iv),
                    None => iv,
                });
                if self.eval_null(ret_expr, &env) != NullState::NonNull {
                    ret_non_null = false;
                }
            }
        }

        FunctionSummary {
            name: f.name.clone(),
            params: f.params.iter().map(|(n, _)| n.clone()).collect(),
            return_interval: ret_iv.map(|iv| VirInterval::new(iv.min as i128, iv.max as i128)),
            non_zero_return: ret_iv.map_or(false, |iv| !iv.contains_zero()),
            guard_constraints: Vec::new(),
            frees_params: Vec::new(),
            frees_param_fields: Vec::new(),
            returns_alloc_extent: if ret_non_null { Some(None) } else { None },
            returns_alloc_param: None,
            field_writes: Vec::new(),
            allocs_param_fields: Vec::new(),
        }
    }
}

#[derive(Debug, Clone)]
struct KtFunction {
    name: String,
    params: Vec<(String, String)>,
    lines: Vec<(usize, String)>,
}

fn parse_kotlin_functions(src: &str) -> Vec<KtFunction> {
    let mut out = Vec::new();
    let lines: Vec<&str> = src.lines().collect();
    let mut i = 0usize;
    while i < lines.len() {
        let trimmed = strip_line_comment(lines[i]).trim();
        if let Some(fun_pos) = find_fun_keyword(trimmed) {
            let after_fun = trimmed[fun_pos + 3..].trim();
            if let Some(lp) = after_fun.find('(') {
                let name = after_fun[..lp].trim().to_string();
                if let Some(rp) = after_fun[lp + 1..].find(')') {
                    let params_str = &after_fun[lp + 1..lp + 1 + rp];
                    let params = parse_kt_params(params_str);
                    let rest = after_fun[lp + 1 + rp + 1..].trim();
                    let mut body_lines = Vec::new();
                    if rest.contains('{') {
                        let mut depth = count_braces(trimmed);
                        if let Some(open) = trimmed.find('{') {
                            let inline = trimmed[open + 1..].trim();
                            if !inline.is_empty() && inline != "}" {
                                body_lines.push((i + 1, inline.trim_end_matches('}').trim().to_string()));
                            }
                        }
                        i += 1;
                        while i < lines.len() && depth > 0 {
                            let l = lines[i];
                            depth += count_braces(l);
                            if depth > 0 || !l.trim().ends_with('}') {
                                body_lines.push((i + 1, l.to_string()));
                            } else {
                                let without_end = l.trim().trim_end_matches('}').trim();
                                if !without_end.is_empty() {
                                    body_lines.push((i + 1, without_end.to_string()));
                                }
                            }
                            i += 1;
                        }
                        out.push(KtFunction { name, params, lines: body_lines });
                        continue;
                    } else if let Some(eq_pos) = rest.find('=') {
                        let expr = rest[eq_pos + 1..].trim();
                        body_lines.push((i + 1, format!("return {expr}")));
                        out.push(KtFunction { name, params, lines: body_lines });
                    }
                }
            }
        }
        i += 1;
    }
    out
}

fn find_fun_keyword(line: &str) -> Option<usize> {
    if line.starts_with("fun ") {
        return Some(0);
    }
    line.find(" fun ").map(|p| p + 1)
}

fn count_braces(s: &str) -> isize {
    let mut d = 0isize;
    for ch in s.chars() {
        match ch {
            '{' => d += 1,
            '}' => d -= 1,
            _ => {}
        }
    }
    d
}

fn parse_kt_params(s: &str) -> Vec<(String, String)> {
    s.split(',')
        .filter_map(|p| {
            let mut parts = p.splitn(2, ':');
            let n = parts.next()?.trim().trim_start_matches("val ").trim_start_matches("var ").trim();
            let ty = parts.next()?.trim();
            if n.is_empty() { None } else { Some((n.to_string(), ty.to_string())) }
        })
        .collect()
}

fn parse_val_var_decl(line: &str) -> Option<(String, Option<String>, &str)> {
    let rest = line.strip_prefix("val ").or_else(|| line.strip_prefix("var "))?;
    let eq_pos = rest.find('=')?;
    let lhs = rest[..eq_pos].trim();
    let rhs = rest[eq_pos + 1..].trim();
    if let Some(colon) = lhs.find(':') {
        let name = lhs[..colon].trim().to_string();
        let ty = lhs[colon + 1..].trim().to_string();
        Some((name, Some(ty), rhs))
    } else {
        Some((lhs.to_string(), None, rhs))
    }
}

fn parse_kt_array_size(rhs: &str) -> Option<usize> {
    let t = rhs.trim();
    for prefix in ["intArrayOf(", "arrayOf(", "listOf(", "mutableListOf("] {
        if let Some(after) = t.strip_prefix(prefix) {
            if let Some(close) = after.rfind(')') {
                let inner = after[..close].trim();
                if inner.is_empty() {
                    return Some(0);
                }
                return Some(inner.split(',').count());
            }
        }
    }
    if let Some(after) = t.strip_prefix("IntArray(") {
        if let Some(close) = after.find([',', ')']) {
            if let Ok(sz) = after[..close].trim().parse::<usize>() {
                return Some(sz);
            }
        }
    }
    None
}

/// The container whose length `expr` denotes (`x.size`, `x.length`, `x.lastIndex - k`).
fn kt_length_container(expr: &str, env: &KtEnv) -> Option<String> {
    let t = expr.trim();
    if let Some(arr) = t.strip_suffix(".size").or_else(|| t.strip_suffix(".length")) {
        let b = arr.trim();
        if is_ident(b) {
            return Some(b.to_string());
        }
        return None;
    }
    if let Some(arr) = t.strip_suffix(".lastIndex") {
        let b = arr.trim();
        if is_ident(b) {
            return Some(b.to_string());
        }
        return None;
    }
    if let Some((base, sub)) = t.split_once('-') {
        if sub.trim().parse::<i64>().map_or(false, |v| v >= 0) {
            return kt_length_container(base, env);
        }
    }
    if is_ident(t) {
        return env.len_alias.get(t).cloned();
    }
    None
}

fn apply_kt_guard(cond: &str, positive: bool, env: &mut KtEnv) {
    if !positive {
        // `if (a || b) return` makes `!a && !b` true for the rest of the function.
        let parts: Vec<&str> = cond.split("||").collect();
        if parts.len() > 1 {
            for part in parts {
                apply_kt_guard(part, false, env);
            }
            return;
        }
    }
    for part in cond.split("&&") {
        let p = part.trim();
        // `x.isNotEmpty()` / `!x.isEmpty()`: at least one element.
        if let Some(base) = p
            .strip_suffix(".isNotEmpty()")
            .or_else(|| p.strip_prefix('!').and_then(|r| r.strip_suffix(".isEmpty()")))
        {
            let b = base.trim();
            if positive && is_ident(b) {
                env.non_empty.insert(b.to_string());
            }
            continue;
        }
        // `!x.isNullOrEmpty()`: at least one element.
        if let Some(base) = p.strip_suffix(".isNullOrEmpty()") {
            let b = base.strip_prefix('!').map(|r| r.trim()).unwrap_or("").trim();
            if !positive && is_ident(b) {
                env.non_empty.insert(b.to_string());
            }
            continue;
        }
        // `i < arr.size` / `i <= arr.size - 1`: `i` is a valid index of `arr` once `i >= 0`
        // is known (that lower bound is required separately, never assumed).
        if let Some((lhs, rhs)) = p.split_once("<=") {
            let l = lhs.trim();
            if positive && is_ident(l) {
                if let Some(arr) = kt_length_container(rhs.trim(), env) {
                    env.loop_bounds.insert(l.to_string(), arr);
                }
            }
            continue;
        }
        if let Some((lhs, rhs)) = p.split_once('<') {
            let l = lhs.trim();
            if !positive && is_ident(l) && rhs.trim() == "0" {
                // `if (i < 0) return` leaves `i >= 0`.
                env.intervals.insert(l.to_string(), Interval { min: 0, max: IV_MAX });
            }
            if positive && is_ident(l) {
                let len_expr = rhs.trim();
                let arr = len_expr
                    .strip_suffix(".size")
                    .or_else(|| len_expr.strip_suffix(".length"))
                    .map(|b| b.trim())
                    .filter(|b| is_ident(b))
                    .map(|b| b.to_string())
                    .or_else(|| {
                        if is_ident(len_expr) {
                            env.len_alias.get(len_expr).cloned()
                        } else {
                            None
                        }
                    });
                if let Some(arr) = arr {
                    env.loop_bounds.insert(l.to_string(), arr);
                }
            }
            continue;
        }
        if let Some((lhs, rhs)) = p.split_once(" in ") {
            let l = lhs.trim();
            if positive && is_ident(l) {
                if let Some(arr) = rhs.trim().strip_suffix(".indices") {
                    let b = arr.trim();
                    if is_ident(b) {
                        env.loop_bounds.insert(l.to_string(), b.to_string());
                        env.intervals.insert(l.to_string(), Interval { min: 0, max: IV_MAX });
                    }
                }
            }
            continue;
        }
        if let Some((lhs, rhs)) = p.split_once("!=") {
            let l = lhs.trim();
            let r = rhs.trim();
            if positive && r == "null" {
                env.nulls.insert(l.to_string(), NullState::NonNull);
            } else if positive && r == "0" {
                env.non_zero.insert(l.to_string());
            } else if !positive {
                if let Some(arr) = l.strip_suffix(".size").or_else(|| l.strip_suffix(".length")) {
                    if let Ok(sz) = r.parse::<usize>() {
                        env.array_sizes.insert(arr.trim().to_string(), sz);
                    }
                }
            }
        } else if let Some((lhs, rhs)) = p.split_once("==") {
            let l = lhs.trim();
            let r = rhs.trim();
            if !positive && r == "null" {
                env.nulls.insert(l.to_string(), NullState::NonNull);
            } else if !positive && r == "0" {
                env.non_zero.insert(l.to_string());
            } else if positive {
                if let Some(arr) = l.strip_suffix(".size").or_else(|| l.strip_suffix(".length")) {
                    if let Ok(sz) = r.parse::<usize>() {
                        env.array_sizes.insert(arr.trim().to_string(), sz);
                    }
                }
            }
        } else if let Some((lhs, rhs)) = p.split_once(">=") {
            if !positive {
                let l = lhs.trim();
                if is_ident(l) {
                    if let Some(arr) = kt_length_container(rhs.trim(), env) {
                        // `if (i >= arr.size) return` leaves `i < arr.size`.
                        env.loop_bounds.insert(l.to_string(), arr);
                    }
                }
            }
            if positive {
                let l = lhs.trim();
                if rhs.trim() == "0" && is_ident(l) {
                    env.intervals.insert(l.to_string(), Interval { min: 0, max: IV_MAX });
                }
                if let Some(arr) = lhs.trim().strip_suffix(".size").or_else(|| lhs.trim().strip_suffix(".length")) {
                    if let Ok(sz) = rhs.trim().parse::<usize>() {
                        env.array_sizes.insert(arr.trim().to_string(), sz);
                    }
                }
            }
        } else if let Some((lhs, rhs)) = p.split_once(" is ") {
            if positive {
                let var = lhs.trim().to_string();
                let ty = rhs.trim().to_string();
                env.type_guards.insert((var, ty));
            }
        } else if let Some((lhs, rhs)) = p.split_once(" > ") {
            if !positive {
                let l = lhs.trim();
                if is_ident(l) {
                    if let Some(arr) = kt_length_container(rhs.trim(), env) {
                        env.loop_bounds.insert(l.to_string(), arr);
                    }
                }
            }
            if positive {
                if let Some(arr) = lhs.trim().strip_suffix(".size").or_else(|| lhs.trim().strip_suffix(".length")) {
                    if let Ok(sz) = rhs.trim().parse::<usize>() {
                        env.array_sizes.insert(arr.trim().to_string(), sz + 1);
                    }
                } else if rhs.trim() == "0" {
                    env.non_zero.insert(lhs.trim().to_string());
                    env.intervals.insert(lhs.trim().to_string(), Interval { min: 1, max: IV_MAX });
                }
            }
        }
    }
}

fn apply_kt_for_loop(inner: &str, env: &mut KtEnv) {
    let Some((var_part, range_part)) = inner.split_once(" in ") else {
        return;
    };
    let var = var_part.trim().to_string();
    let range = range_part.trim();
    if let Some(arr) = range.strip_suffix(".indices") {
        let arr_name = arr.trim().to_string();
        env.intervals.insert(var.clone(), Interval { min: 0, max: IV_MAX });
        env.loop_bounds.insert(var, arr_name);
        return;
    }
    if let Some((lo_s, hi_s)) = range.split_once(" until ") {
        let lo = lo_s.trim().parse::<i64>().unwrap_or(0);
        if lo >= 0 {
            env.intervals.insert(var.clone(), Interval { min: lo, max: IV_MAX });
            if let Some(arr) = kt_length_container(hi_s.trim(), env) {
                env.loop_bounds.insert(var, arr);
            }
        }
        return;
    }
    if let Some((lo_s, hi_s)) = range.split_once("..") {
        let lo = lo_s.trim().parse::<i64>().unwrap_or(0);
        if lo >= 0 {
            env.intervals.insert(var.clone(), Interval { min: lo, max: IV_MAX });
            if let Some((base, sub)) = hi_s.split_once('-') {
                if sub.trim().parse::<i64>().map_or(false, |v| v >= 1) {
                    if let Some(arr) = kt_length_container(base.trim(), env) {
                        env.loop_bounds.insert(var, arr);
                    }
                }
            }
        }
    }
}

fn format_z3_witness(model: &HashMap<String, String>) -> String {
    if model.is_empty() {
        return String::new();
    }
    let mut pairs: Vec<String> = model.iter().map(|(k, v)| format!("{k}={v}")).collect();
    pairs.sort();
    format!(" [Z3 witness: {}]", pairs.join(", "))
}

fn strip_line_comment(s: &str) -> &str {
    s.split("//").next().unwrap_or(s)
}

fn extract_paren_inner(s: &str) -> Option<&str> {
    let lp = s.find('(')?;
    let rp = s.rfind(')')?;
    (rp > lp).then(|| &s[lp + 1..rp])
}

fn extract_call_arg(after_lp: &str) -> Option<&str> {
    let rp = after_lp.find(')')?;
    Some(after_lp[..rp].trim())
}

fn extract_trailing_ident(s: &str) -> String {
    let t = s.trim();
    let rev: String = t
        .chars()
        .rev()
        .take_while(|c| c.is_ascii_alphanumeric() || *c == '_')
        .collect();
    rev.chars().rev().collect()
}

fn extract_leading_expr(s: &str) -> String {
    let t = s.trim();
    if t.starts_with('-') {
        let rest: String = t[1..]
            .chars()
            .take_while(|c| c.is_ascii_digit())
            .collect();
        if !rest.is_empty() {
            return format!("-{rest}");
        }
    }
    t.chars()
        .take_while(|c| c.is_ascii_alphanumeric() || *c == '_' || *c == '.')
        .collect()
}

fn is_ident(s: &str) -> bool {
    !s.is_empty()
        && s.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')
        && !s.chars().next().unwrap().is_ascii_digit()
}

fn split_binop(s: &str, op: char) -> Option<(&str, &str)> {
    let pos = s.rfind(op)?;
    if pos == 0 {
        return None;
    }
    Some((&s[..pos], &s[pos + 1..]))
}

/// Audit a path (`.kt` / `.kts` file or directory) in audit-only mode.
pub fn audit_path(path: &Path) -> Result<LangAudit, String> {
    let mut audit = LangAudit::new("kotlin", path);
    let files = collect_files(path, &["kt", "kts"]);
    audit.files_scanned = files.len();

    for file in files {
        let file_str = file.display().to_string();
        let bytes = match fs::read(&file) {
            Ok(b) => b,
            Err(e) => {
                audit.files_unparsed += 1;
                audit.notes.push(format!("{file_str}: io error: {e}"));
                continue;
            }
        };
        // Block comments (KDoc included) are not code: `application/json` in a doc comment
        // must not be parsed as a division.
        let src = strip_kt_block_comments(&String::from_utf8_lossy(&bytes));
        let funcs = parse_kotlin_functions(&src);
        let mut summaries = ProgramSummaries::default();
        let mut analyzer = KtAnalyzer::new(&file_str, &summaries);
        analyzer.consts = collect_kt_consts(&src);
        let mut local_summaries = Vec::new();
        for f in &funcs {
            let sum = analyzer.analyze_function(f);
            local_summaries.push(sum);
        }
        for s in local_summaries {
            summaries.summaries.insert(s.name.clone(), s);
        }
        // Re-verify with populated intra-file summaries for interprocedural precision
        let mut final_analyzer = KtAnalyzer::new(&file_str, &summaries);
        final_analyzer.map_vars = collect_kotlin_map_vars(&src);
        final_analyzer.consts = collect_kt_consts(&src);
        for f in &funcs {
            let _ = final_analyzer.analyze_function(f);
        }
        audit.functions_lowered += funcs.len();
        audit.obligations_total += final_analyzer.obligations_total;
        audit.obligations_proved_safe += final_analyzer.obligations_proved_safe;
        audit.findings.extend(final_analyzer.findings);
    }

    Ok(audit)
}

fn collect_kotlin_map_vars(src: &str) -> HashSet<String> {
    let mut vars = HashSet::new();
    for line in src.lines() {
        let mut trimmed = line.trim();
        for m in ["private ", "internal ", "public ", "protected ", "override ", "open "] {
            trimmed = trimmed.strip_prefix(m).unwrap_or(trimmed).trim_start();
        }
        if !trimmed.starts_with("val ") && !trimmed.starts_with("var ") {
            continue;
        }
        let rest = &trimmed[4..];
        let name_end = rest.find(|c: char| c.is_whitespace() || c == ':' || c == '=').unwrap_or(rest.len());
        let name = rest[..name_end].trim();
        if name.is_empty() || !name.chars().next().map_or(false, |c| c.is_ascii_alphabetic() || c == '_') {
            continue;
        }
        let lower = trimmed.to_lowercase();
        if lower.contains("mapof") || lower.contains("map<") || lower.contains("hashmap") {
            vars.insert(name.to_string());
        }
    }
    vars
}

/// Blank out `/* ... */` block comments (Kotlin nests them) while keeping every newline,
/// so line numbers stay valid. String literals are skipped, so `"/*"` is not a comment.
fn strip_kt_block_comments(src: &str) -> String {
    let chars: Vec<char> = src.chars().collect();
    let mut out = String::with_capacity(src.len());
    let mut depth = 0usize;
    let mut i = 0usize;
    while i < chars.len() {
        let c = chars[i];
        if depth > 0 {
            if c == '/' && chars.get(i + 1) == Some(&'*') {
                depth += 1;
                out.push_str("  ");
                i += 2;
                continue;
            }
            if c == '*' && chars.get(i + 1) == Some(&'/') {
                depth -= 1;
                out.push_str("  ");
                i += 2;
                continue;
            }
            out.push(if c == '\n' { '\n' } else { ' ' });
            i += 1;
            continue;
        }
        if c == '/' && chars.get(i + 1) == Some(&'*') {
            depth = 1;
            out.push_str("  ");
            i += 2;
            continue;
        }
        if c == '"' || c == '\'' {
            let quote = c;
            out.push(c);
            i += 1;
            while i < chars.len() {
                let d = chars[i];
                if d == '\\' && i + 1 < chars.len() {
                    out.push(d);
                    out.push(chars[i + 1]);
                    i += 2;
                    continue;
                }
                out.push(d);
                i += 1;
                if d == quote {
                    break;
                }
            }
            continue;
        }
        out.push(c);
        i += 1;
    }
    out
}

/// Kotlin integer literal: `_` separators, `L`/`u`/`U` suffixes, hex and binary forms.
fn parse_kt_int_literal(s: &str) -> Option<i64> {
    let t = s.trim().replace('_', "");
    let t = t.trim_end_matches(|c: char| matches!(c, 'L' | 'l' | 'u' | 'U'));
    if t.is_empty() {
        return None;
    }
    if let Some(hex) = t.strip_prefix("0x").or_else(|| t.strip_prefix("0X")) {
        return i64::from_str_radix(hex, 16).ok();
    }
    if let Some(bin) = t.strip_prefix("0b").or_else(|| t.strip_prefix("0B")) {
        return i64::from_str_radix(bin, 2).ok();
    }
    t.parse::<i64>().ok()
}

/// `Some(true)` for a non-zero floating-point literal (`1000.0`, `2.0f`, `1e6`),
/// `Some(false)` for zero, `None` for anything else — a literal never changes at run time.
fn kt_float_literal_nonzero(s: &str) -> Option<bool> {
    let t = s.trim().replace('_', "");
    let t = t.trim_end_matches(|c: char| matches!(c, 'f' | 'F' | 'd' | 'D'));
    if !t.contains('.') && !t.contains('e') && !t.contains('E') {
        return None;
    }
    let v: f64 = t.parse().ok()?;
    Some(v != 0.0)
}

/// Rightmost operator of the given class that is not inside parentheses and is not a
/// unary sign.
fn split_const_op<'b>(s: &'b str, ops: &[char]) -> Option<(&'b str, char, &'b str)> {
    let mut depth = 0i32;
    let mut best: Option<(usize, char)> = None;
    for (i, c) in s.char_indices() {
        match c {
            '(' => depth += 1,
            ')' => depth -= 1,
            _ => {
                if depth == 0 && i > 0 && ops.contains(&c) {
                    let unary = matches!(
                        s[..i].chars().next_back(),
                        Some(p) if matches!(p, '+' | '-' | '*' | '/' | '%' | '(')
                    );
                    if !unary {
                        best = Some((i, c));
                    }
                }
            }
        }
    }
    best.map(|(i, c)| (&s[..i], c, &s[i + c.len_utf8()..]))
}

fn eval_const_expr(expr: &str, known: &HashMap<String, i64>) -> Option<i64> {
    let t = expr.trim();
    if t.is_empty() {
        return None;
    }
    if t.starts_with('(') && t.ends_with(')') && t.len() > 2 {
        let inner = &t[1..t.len() - 1];
        let mut depth = 0i32;
        let mut wraps = true;
        for c in inner.chars() {
            match c {
                '(' => depth += 1,
                ')' => {
                    depth -= 1;
                    if depth < 0 {
                        wraps = false;
                        break;
                    }
                }
                _ => {}
            }
        }
        if wraps && depth == 0 {
            return eval_const_expr(inner, known);
        }
    }
    if let Some((l, op, r)) = split_const_op(t, &['+', '-']) {
        let a = eval_const_expr(l, known)?;
        let b = eval_const_expr(r, known)?;
        return Some(if op == '+' {
            a.checked_add(b)?
        } else {
            a.checked_sub(b)?
        });
    }
    if let Some((l, op, r)) = split_const_op(t, &['*', '/', '%']) {
        let a = eval_const_expr(l, known)?;
        let b = eval_const_expr(r, known)?;
        return Some(match op {
            '*' => a.checked_mul(b)?,
            '/' if b != 0 => a / b,
            '%' if b != 0 => a % b,
            _ => return None,
        });
    }
    if let Some(rest) = t.strip_prefix('-') {
        return Some(eval_const_expr(rest, known)?.checked_neg()?);
    }
    if let Some(v) = parse_kt_int_literal(t) {
        return Some(v);
    }
    known.get(t).copied()
}

/// `const val NAME = <integer expression>` of a file, folded to values (references to
/// earlier constants are resolved iteratively).
fn collect_kt_consts(src: &str) -> HashMap<String, i64> {
    let mut exprs: Vec<(String, String)> = Vec::new();
    for line in src.lines() {
        let t = strip_line_comment(line).trim();
        let pos = match t.find("const val ") {
            Some(p) => p,
            None => continue,
        };
        let after = t[pos + "const val ".len()..].trim();
        let (lhs, rhs) = match after.split_once('=') {
            Some(v) => v,
            None => continue,
        };
        let name = lhs.split(':').next().unwrap_or("").trim();
        if is_ident(name) {
            exprs.push((name.to_string(), rhs.trim().to_string()));
        }
    }
    let mut known: HashMap<String, i64> = HashMap::new();
    for _ in 0..4 {
        let mut changed = false;
        for (name, expr) in &exprs {
            if known.contains_key(name) {
                continue;
            }
            if let Some(v) = eval_const_expr(expr, &known) {
                known.insert(name.clone(), v);
                changed = true;
            }
        }
        if !changed {
            break;
        }
    }
    known
}

fn strip_kotlin_strings(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let chars: Vec<char> = s.chars().collect();
    let mut i = 0;
    while i < chars.len() {
        if chars[i] == '"' || chars[i] == '\'' {
            let quote = chars[i];
            out.push(quote);
            i += 1;
            while i < chars.len() {
                if chars[i] == '\\' && i + 1 < chars.len() {
                    out.push(' ');
                    out.push(' ');
                    i += 2;
                    continue;
                }
                if chars[i] == quote {
                    out.push(quote);
                    i += 1;
                    break;
                }
                out.push(' ');
                i += 1;
            }
        } else {
            out.push(chars[i]);
            i += 1;
        }
    }
    out
}

/// `true` when `idx_expr` cannot be an `Int`, so `x[idx_expr]` is a `Map`-style
/// `operator get` rather than an array index (Kotlin's array `get` only accepts `Int`).
fn is_non_int_index(idx_expr: &str, env: &KtEnv) -> bool {
    let e = idx_expr.trim();
    if e.is_empty() {
        return true;
    }
    // String/char literal, or a class literal (`Foo::class`).
    if e.starts_with('"') || e.starts_with('\'') || e.contains("::") {
        return true;
    }
    let head = e
        .split(|c: char| !c.is_alphanumeric() && c != '_')
        .next()
        .unwrap_or("");
    if head.is_empty() || !head.chars().next().map(|c| c.is_uppercase()).unwrap_or(false) {
        return false;
    }
    if env.locals.contains(head) {
        return false;
    }
    // `HttpHeaders.ContentType`, `coroutineContext[Job]`: a type/companion reference used as
    // a map key, made only of identifier segments.
    e.split('.').all(|seg| {
        let t = seg.trim();
        !t.is_empty() && t.chars().all(|c| c.is_alphanumeric() || c == '_')
    })
}

fn is_map_like_type(ty: &str) -> bool {
    let t = ty.to_lowercase().replace(' ', "");
    t.contains("map<")
        || t.contains("mutablemap")
        || t.contains("hashmap")
        || t.contains("linkedhashmap")
        || t.contains("treemap")
        || t.contains("sortedmap")
        || t.contains("coroutinecontext")
        || t.contains("attributes")
        || t.contains("headers")
        || t.contains("parameters")
}

fn is_map_or_string_key(idx_expr: &str) -> bool {
    let trimmed = idx_expr.trim();
    if trimmed.starts_with('"') || trimmed.starts_with('\'') {
        return true;
    }
    let lower = trimmed.to_lowercase();
    ["parameter", "key", "name", "id"].iter().any(|kw| lower.contains(kw))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn analyze_src(src: &str) -> LangAudit {
        let funcs = parse_kotlin_functions(src);
        let summaries = ProgramSummaries::default();
        let mut analyzer = KtAnalyzer::new("test.kt", &summaries);
        analyzer.consts = collect_kt_consts(src);
        for f in &funcs {
            let _ = analyzer.analyze_function(f);
        }
        LangAudit {
            language: "kotlin".to_string(),
            root: "test.kt".to_string(),
            files_scanned: 1,
            files_unparsed: 0,
            functions_lowered: funcs.len(),
            obligations_total: analyzer.obligations_total,
            obligations_proved_safe: analyzer.obligations_proved_safe,
            findings: analyzer.findings,
            notes: Vec::new(),
        }
    }

    #[test]
    fn test_kotlin_npe_bang_vs_elvis_and_require() {
        let vuln = analyze_src("fun bad(s: String?): Int {\n    return s!!.length\n}\n");
        assert!(vuln.findings.iter().any(|f| f.class == "kotlin-npe"));

        let safe = analyze_src("fun ok(s: String?): Int {\n    requireNotNull(s)\n    return s!!.length\n}\n");
        assert!(!safe.findings.iter().any(|f| f.class == "kotlin-npe"));

        let elvis = analyze_src("fun okElvis(s: String?): Int {\n    val v = s ?: return 0\n    return v.length\n}\n");
        assert!(!elvis.findings.iter().any(|f| f.class == "kotlin-npe"));
    }

    #[test]
    fn test_kotlin_div_by_zero_z3_and_guarded() {
        let vuln = analyze_src("fun bad(): Int {\n    val d = 0\n    return 10 / d\n}\n");
        assert!(vuln.findings.iter().any(|f| f.class == "kotlin-div-by-zero" && f.verdict == "proved-defect"));

        let safe = analyze_src("fun ok(d: Int): Int {\n    if (d != 0) {\n        return 10 / d\n    }\n    return 0\n}\n");
        assert!(safe.findings.is_empty());
    }

    #[test]
    fn test_kotlin_array_oob_and_loop_bounds() {
        let vuln = analyze_src("fun bad(): Int {\n    val a = intArrayOf(1, 2, 3)\n    return a[5]\n}\n");
        assert!(vuln.findings.iter().any(|f| f.class == "kotlin-array-oob" && f.verdict == "proved-defect"));

        let safe = analyze_src("fun ok(arr: IntArray): Int {\n    var sum = 0\n    for (i in 0 until arr.size) {\n        sum += arr[i]\n    }\n    return sum\n}\n");
        assert!(safe.findings.is_empty());
    }

    #[test]
    fn test_kdoc_comment_is_not_a_division() {
        let src = "/**\n * @response 429 application/json\n */\nfun f(): Int {\n    return 1\n}\n";
        let clean = strip_kt_block_comments(src);
        assert!(!clean.contains("application/json"));
        assert_eq!(clean.lines().count(), src.lines().count());

        let aud = analyze_src(src);
        assert!(
            !aud.findings.iter().any(|f| f.class == "kotlin-div-by-zero"),
            "a slash inside a KDoc block must not become a division: {:?}",
            aud.findings
        );
        // A real division next to a closed comment is still an obligation.
        let real = analyze_src("fun g(d: Int): Int {\n    /* note: a / b */\n    return 8 / d\n}\n");
        assert!(real.findings.iter().any(|f| f.class == "kotlin-div-by-zero"));
    }

    #[test]
    fn test_literal_divisors_are_non_zero() {
        let ok = analyze_src(
            "fun f(ms: Long): Double {\n    val a = ms / 1000.0\n    val b = ms / 1000L\n    return a + b\n}\n",
        );
        assert!(
            !ok.findings.iter().any(|f| f.class == "kotlin-div-by-zero"),
            "{:?}",
            ok.findings
        );

        // A zero literal stays a proved defect.
        let bad = analyze_src("fun g(x: Int): Int {\n    return x / 0\n}\n");
        assert!(bad
            .findings
            .iter()
            .any(|f| f.class == "kotlin-div-by-zero" && f.verdict == "proved-defect"));
    }

    #[test]
    fn test_const_val_arithmetic_divisor() {
        let src = "const val QTY = 128\nconst val SIZE = 6\nconst val TOTAL = QTY * SIZE\nfun at(i: Int): Int {\n    return i % TOTAL\n}\n";
        let aud = analyze_src(src);
        assert!(
            !aud.findings.iter().any(|f| f.class == "kotlin-div-by-zero"),
            "{:?}",
            aud.findings
        );
        // A genuine zero constant is not proven.
        let zero = analyze_src("const val Z = 0\nfun g(i: Int): Int {\n    return i / Z\n}\n");
        assert!(zero.findings.iter().any(|f| f.class == "kotlin-div-by-zero"));
    }

    #[test]
    fn test_non_empty_sources_prove_index_zero_only() {
        let safe = analyze_src(
            "fun f(text: String): Char {\n    val lines = text.lines()\n    return lines[0][0]\n}\n",
        );
        // `lines[0]` is in range; a nested `lines[0][0]` is not even a separate
        // obligation (the scanner skips a lookup whose receiver ends in `]`).
        assert_eq!(safe.obligations_total, 1);
        assert_eq!(safe.obligations_proved_safe, 1);

        let guarded = analyze_src(
            "fun g(items: List<String>): String {\n    if (items.isNotEmpty()) {\n        return items[0]\n    }\n    return \"\"\n}\n",
        );
        assert!(guarded.findings.is_empty(), "{:?}", guarded.findings);
        assert_eq!(guarded.obligations_proved_safe, 1);

        // Non-emptiness says nothing about index 1, and an unguarded list is a finding.
        let unsafe1 = analyze_src(
            "fun h(items: List<String>): String {\n    if (items.isNotEmpty()) {\n        return items[1]\n    }\n    return \"\"\n}\n",
        );
        assert!(unsafe1.findings.iter().any(|f| f.class == "kotlin-array-oob"));
        let unsafe2 = analyze_src(
            "fun k(items: List<String>): String {\n    return items[0]\n}\n",
        );
        assert!(unsafe2.findings.iter().any(|f| f.class == "kotlin-array-oob"));
    }

    #[test]
    fn test_index_guards_and_while_loops() {
        // `if (i < arr.size)` plus a negative lower bound is a full bounds proof.
        let safe = analyze_src(
            "fun f(arr: IntArray, i: Int): Int {\n    if (i >= 0 && i < arr.size) {\n        return arr[i]\n    }\n    return 0\n}\n",
        );
        assert!(safe.findings.is_empty(), "{:?}", safe.findings);

        // Without the lower bound `i < arr.size` is not enough.
        let neg = analyze_src(
            "fun g(arr: IntArray, i: Int): Int {\n    if (i < arr.size) {\n        return arr[i]\n    }\n    return 0\n}\n",
        );
        assert!(neg.findings.iter().any(|f| f.class == "kotlin-array-oob"));

        // `i <= arr.size - 1` and `i in arr.indices` are the same bound.
        let le = analyze_src(
            "fun h(arr: IntArray, i: Int): Int {\n    if (i >= 0 && i <= arr.size - 1) {\n        return arr[i]\n    }\n    return 0\n}\n",
        );
        assert!(le.findings.is_empty(), "{:?}", le.findings);

        // A `while` body runs only under its condition.
        let w = analyze_src(
            "fun k(arr: IntArray): Int {\n    var i = 0\n    var sum = 0\n    while (i < arr.size) {\n        sum += arr[i]\n        i++\n    }\n    return sum\n}\n",
        );
        assert!(w.findings.is_empty(), "{:?}", w.findings);

        // The condition does not hold after the loop, and an unrelated container is not
        // proven just because some `while` was seen.
        let after = analyze_src(
            "fun m(a: IntArray, b: IntArray): Int {\n    var i = 0\n    while (i < a.size) {\n        i++\n    }\n    return b[i]\n}\n",
        );
        assert!(after.findings.iter().any(|f| f.class == "kotlin-array-oob"));
    }

    #[test]
    fn test_early_return_guards_are_negated_and_split() {
        // `if (i < 0 || i >= arr.size) return` leaves `i >= 0 && i < arr.size`.
        let safe = analyze_src(
            "fun f(arr: IntArray, i: Int): Int {\n    if (i < 0 || i >= arr.size) return 0\n    return arr[i]\n}\n",
        );
        assert!(safe.findings.is_empty(), "{:?}", safe.findings);

        // Only the upper half of the guard is not enough.
        let half = analyze_src(
            "fun g(arr: IntArray, i: Int): Int {\n    if (i >= arr.size) return 0\n    return arr[i]\n}\n",
        );
        assert!(half.findings.iter().any(|f| f.class == "kotlin-array-oob"));

        // A guard about a different container proves nothing.
        let other = analyze_src(
            "fun h(a: IntArray, b: IntArray, i: Int): Int {\n    if (i < 0 || i >= a.size) return 0\n    return b[i]\n}\n",
        );
        assert!(other.findings.iter().any(|f| f.class == "kotlin-array-oob"));
    }

    #[test]
    fn test_kotlin_unsafe_vs_guarded_cast() {
        let vuln = analyze_src("fun bad(x: Any): String {\n    return x as String\n}\n");
        assert!(vuln.findings.iter().any(|f| f.class == "kotlin-cast"));

        let safe = analyze_src("fun ok(x: Any): String {\n    if (x is String) {\n        return x as String\n    }\n    return \"\"\n}\n");
        assert!(safe.findings.is_empty());
    }
}
