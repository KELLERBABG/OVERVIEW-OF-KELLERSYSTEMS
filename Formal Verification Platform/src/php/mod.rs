#![allow(dead_code, unused_variables, unused_imports)]

//! PHP source language frontend for Keller-VIR (`D2`).
//!
//! Covers 4 core PHP defect classes with `QF_BV` Z3 discharge and `ProgramSummaries`:
//! 1. `php-null-deref`: `$obj->prop` / `$obj->method()` on nullable/null values without guard (`?->` is safe).
//! 2. `php-div-by-zero`: `$a / $b`, `$a % $b`, `intdiv($a, $b)` by zero without guard.
//! 3. `php-oob`: `$arr[$i]` outside `[0, count($arr))` without `isset` / loop bound.
//! 4. `php-type-error`: arithmetic/string/array type mismatch (e.g. string/null in int arithmetic, `strlen(null)`).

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
enum PhpTy {
    Int,
    Float,
    String,
    Bool,
    Array,
    Object,
    Null,
    Mixed,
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
struct PhpEnv {
    nulls: HashMap<String, NullState>,
    types: HashMap<String, PhpTy>,
    intervals: HashMap<String, Interval>,
    array_sizes: HashMap<String, usize>,
    loop_bounds: HashMap<String, String>,
    non_zero: HashSet<String>,
    isset_vars: HashSet<String>,
}

struct PhpAnalyzer<'a> {
    file: &'a str,
    summaries: &'a ProgramSummaries,
    non_null_methods: &'a HashSet<String>,
    obligations_total: usize,
    obligations_proved_safe: usize,
    findings: Vec<Finding>,
}

impl<'a> PhpAnalyzer<'a> {
    fn new(file: &'a str, summaries: &'a ProgramSummaries, non_null_methods: &'a HashSet<String>) -> Self {
        Self {
            file,
            summaries,
            non_null_methods,
            obligations_total: 0,
            obligations_proved_safe: 0,
            findings: Vec::new(),
        }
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

    fn eval_interval(&self, expr: &str, env: &PhpEnv) -> Interval {
        let t = expr.trim().trim_end_matches(';').trim();
        if let Ok(v) = t.parse::<i64>() {
            return Interval::point(v.clamp(IV_MIN, IV_MAX));
        }
        if let Some(iv) = env.intervals.get(t) {
            return *iv;
        }
        if let Some(inner) = t.strip_prefix("count(").and_then(|s| s.strip_suffix(')')) {
            let arr = inner.trim();
            if let Some(&sz) = env.array_sizes.get(arr) {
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

    fn eval_type(&self, expr: &str, env: &PhpEnv) -> PhpTy {
        let t = expr.trim().trim_end_matches(';').trim();
        if t.eq_ignore_ascii_case("null") {
            return PhpTy::Null;
        }
        if t.eq_ignore_ascii_case("true") || t.eq_ignore_ascii_case("false") {
            return PhpTy::Bool;
        }
        if t.parse::<i64>().is_ok() {
            return PhpTy::Int;
        }
        if t.parse::<f64>().is_ok() {
            return PhpTy::Float;
        }
        if (t.starts_with('"') && t.ends_with('"')) || (t.starts_with('\'') && t.ends_with('\'')) {
            return PhpTy::String;
        }
        if t.starts_with('[') || t.starts_with("array(") {
            return PhpTy::Array;
        }
        if t.starts_with("new ") {
            return PhpTy::Object;
        }
        if let Some(&ty) = env.types.get(t) {
            return ty;
        }
        PhpTy::Mixed
    }

    fn eval_null(&self, expr: &str, env: &PhpEnv) -> NullState {
        let t = expr.trim().trim_end_matches(';').trim();
        if t.eq_ignore_ascii_case("null") {
            return NullState::DefinitelyNull;
        }
        if t.starts_with('"')
            || t.starts_with('\'')
            || t.starts_with('[')
            || t.starts_with("array(")
            || t.starts_with("new ")
            || t.parse::<i64>().is_ok()
            || t.parse::<f64>().is_ok()
        {
            return NullState::NonNull;
        }
        if let Some(pos) = t.find("??") {
            let rhs = t[pos + 2..].trim();
            if self.eval_null(rhs, env) == NullState::NonNull {
                return NullState::NonNull;
            }
        }
        if let Some((_cond, rest)) = t.split_once('?') {
            if let Some((a, b)) = rest.split_once(':') {
                if self.eval_null(a.trim(), env) == NullState::NonNull
                    && self.eval_null(b.trim(), env) == NullState::NonNull
                {
                    return NullState::NonNull;
                }
            }
        }
        if let Some(lp) = t.rfind('(') {
            let before = t[..lp].trim();
            let mname = before
                .rsplit("->")
                .next()
                .and_then(|s| s.rsplit("::").next())
                .unwrap_or("")
                .trim();
            if !mname.is_empty() && self.non_null_methods.contains(mname) {
                return NullState::NonNull;
            }
        }
        if let Some(&st) = env.nulls.get(t) {
            return st;
        }
        NullState::Unknown
    }

    fn check_null_deref(&mut self, line_txt: &str, env: &PhpEnv, line: usize) {
        let cleaned = strip_php_strings(line_txt);
        let mut rest = cleaned.as_str();
        while let Some(pos) = rest.find("->") {
            let is_safe = pos > 0 && rest.as_bytes()[pos - 1] == b'?';
            if !is_safe {
                let target = extract_trailing_php_var(&rest[..pos]);
                if !target.is_empty() && target != "$this" {
                    self.obligations_total += 1;
                    match env.nulls.get(&target).copied().unwrap_or(NullState::Unknown) {
                        NullState::NonNull => self.obligations_proved_safe += 1,
                        NullState::DefinitelyNull => self.emit(
                            line,
                            "php-null-deref",
                            "proved-defect",
                            format!("Null pointer dereference on `{target}->...` (definitely null)"),
                        ),
                        NullState::Nullable | NullState::Unknown => self.emit(
                            line,
                            "php-null-deref",
                            "possible-defect",
                            format!("Potential null dereference on `{target}->...` without null check (use `?->` or `!== null`)"),
                        ),
                    }
                }
            }
            rest = &rest[pos + 2..];
        }
    }

    fn check_div_zero(&mut self, line_txt: &str, env: &PhpEnv, line: usize) {
        let cleaned = strip_php_strings(line_txt);
        if let Some(pos) = cleaned.find("intdiv(") {
            if let Some(arg_str) = extract_paren_inner(&cleaned[pos..]) {
                let parts: Vec<&str> = arg_str.split(',').collect();
                if parts.len() == 2 {
                    self.verify_divisor(parts[1].trim(), env, line);
                }
            }
        }
        let bytes = cleaned.as_bytes();
        for (idx, &b) in bytes.iter().enumerate() {
            if (b == b'/' || b == b'%')
                && (b != b'/' || (bytes.get(idx + 1) != Some(&b'/') && idx.checked_sub(1).and_then(|p| bytes.get(p)) != Some(&b'/')))
            {
                let rhs_tok = extract_leading_php_expr(&cleaned[idx + 1..]);
                if !rhs_tok.is_empty() {
                    self.verify_divisor(&rhs_tok, env, line);
                }
            }
        }
    }

    fn verify_divisor(&mut self, rhs_tok: &str, env: &PhpEnv, line: usize) {
        self.obligations_total += 1;
        if env.non_zero.contains(rhs_tok) {
            self.obligations_proved_safe += 1;
            return;
        }
        let iv = self.eval_interval(rhs_tok, env);
        if !iv.contains_zero() {
            self.obligations_proved_safe += 1;
            return;
        }
        let var_name = if rhs_tok.starts_with('$') {
            rhs_tok.trim_start_matches('$').to_string()
        } else {
            "divisor".to_string()
        };
        let mut assumptions = Vec::new();
        if iv.is_constant() {
            assumptions.push(VirExpr::Binary(
                VirBinaryOp::Eq,
                Box::new(VirExpr::Var(var_name.clone())),
                Box::new(VirExpr::ConstInt(iv.min as i128, 32)),
            ));
        }
        let violation = VirExpr::Binary(
            VirBinaryOp::Eq,
            Box::new(VirExpr::Var(var_name.clone())),
            Box::new(VirExpr::ConstInt(0, 32)),
        );
        match discharge_vir_obligation_bv(&assumptions, &violation, &[var_name], 32, true, 2000) {
            SolverVerdict::Pass => self.obligations_proved_safe += 1,
            SolverVerdict::Fail { model } if iv.is_constant() => {
                let w = format_z3_witness(&model);
                self.emit(
                    line,
                    "php-div-by-zero",
                    "proved-defect",
                    format!("Division by zero on `{rhs_tok}`{w}"),
                );
            }
            SolverVerdict::Fail { .. } | SolverVerdict::Warn { .. } => self.emit(
                line,
                "php-div-by-zero",
                "possible-defect",
                format!("Potential division by zero on `{rhs_tok}`"),
            ),
        }
    }

    fn check_oob(&mut self, line_txt: &str, env: &PhpEnv, line: usize) {
        if line_txt.contains("isset(")
            || line_txt.contains("empty(")
            || line_txt.contains("unset(")
            || line_txt.contains("array_key_exists(")
        {
            return;
        }
        let mut search = line_txt;
        while let Some(lb) = search.find('[') {
            if let Some(rb_rel) = search[lb + 1..].find(']') {
                let after_rb = search[lb + 1 + rb_rel + 1..].trim_start();
                let is_write = after_rb.starts_with('=')
                    && !after_rb.starts_with("==")
                    && !after_rb.starts_with("=>");
                let arr_name = extract_trailing_php_var(&search[..lb]);
                let idx_expr = search[lb + 1..lb + 1 + rb_rel].trim();
                if !is_write && !arr_name.is_empty() && !idx_expr.is_empty() {
                    // A string key is a hash lookup, not a positional index: there is no
                    // `count()` for it to exceed, so it cannot be an out-of-bounds access.
                    // The same holds for the engine's string-keyed superglobals.
                    let string_key = idx_expr.starts_with('\'') || idx_expr.starts_with('"');
                    if string_key || is_php_string_keyed_array(&arr_name) {
                        self.obligations_total += 1;
                        self.obligations_proved_safe += 1;
                        search = &search[lb + 1 + rb_rel + 1..];
                        continue;
                    }
                    self.obligations_total += 1;
                    let bounded = env.loop_bounds.get(idx_expr).map(|s| s.as_str()) == Some(arr_name.as_str());
                    let idx_iv = self.eval_interval(idx_expr, env);
                    if bounded && idx_iv.min >= 0 {
                        self.obligations_proved_safe += 1;
                    } else if let Some(&sz) = env.array_sizes.get(&arr_name) {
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
                                "php-oob",
                                "proved-defect",
                                format!("Array index {} out of bounds for `{arr_name}` (size {sz}){suffix}", idx_iv.min),
                            );
                        } else {
                            self.emit(
                                line,
                                "php-oob",
                                "possible-defect",
                                format!("Potential out-of-bounds access `{arr_name}[{idx_expr}]` (size {sz})"),
                            );
                        }
                    } else {
                        self.emit(
                            line,
                            "php-oob",
                            "possible-defect",
                            format!("Unchecked array access `{arr_name}[{idx_expr}]` without `isset` or bounds guard"),
                        );
                    }
                }
                search = &search[lb + 1 + rb_rel + 1..];
            } else {
                break;
            }
        }
    }

    fn check_type_errors(&mut self, line_txt: &str, env: &PhpEnv, line: usize) {
        if let Some(pos) = line_txt.find("strlen(") {
            if let Some(arg) = extract_paren_inner(&line_txt[pos..]) {
                let arg_t = arg.trim();
                self.obligations_total += 1;
                let nst = self.eval_null(arg_t, env);
                let ty = self.eval_type(arg_t, env);
                if nst == NullState::DefinitelyNull || matches!(ty, PhpTy::Null | PhpTy::Array) {
                    self.emit(
                        line,
                        "php-type-error",
                        "proved-defect",
                        format!("`strlen({arg_t})` expects string, got {ty:?}"),
                    );
                } else if nst == NullState::Nullable {
                    self.emit(
                        line,
                        "php-type-error",
                        "possible-defect",
                        format!("`strlen({arg_t})` may receive null in PHP 8+"),
                    );
                } else {
                    self.obligations_proved_safe += 1;
                }
            }
        }
        for op in [" + ", " - ", " * "] {
            if let Some((lhs, rhs)) = line_txt.split_once(op) {
                let l_tok = extract_trailing_php_var(lhs);
                let r_tok = extract_leading_php_expr(rhs);
                let r_indexed = !r_tok.is_empty()
                    && rhs
                        .trim_start()
                        .get(r_tok.len()..)
                        .is_some_and(|s| s.starts_with('['));
                if !l_tok.is_empty() && !r_tok.is_empty() && !r_indexed {
                    let lt = self.eval_type(&l_tok, env);
                    let rt = self.eval_type(&r_tok, env);
                    if matches!(lt, PhpTy::String | PhpTy::Array) || matches!(rt, PhpTy::String | PhpTy::Array) {
                        self.obligations_total += 1;
                        self.emit(
                            line,
                            "php-type-error",
                            "proved-defect",
                            format!("Arithmetic `{l_tok}{op}{r_tok}` with non-numeric type ({lt:?}, {rt:?})"),
                        );
                    }
                }
            }
        }
    }

    fn analyze_function(&mut self, f: &PhpFunction) -> FunctionSummary {
        let mut env = PhpEnv::default();
        for (pname, pty) in &f.params {
            let (ty, nst) = parse_php_type_hint(pty);
            env.types.insert(pname.clone(), ty);
            env.nulls.insert(pname.clone(), nst);
            env.intervals.insert(pname.clone(), Interval::unknown());
        }

        let mut scope_stack: Vec<PhpEnv> = Vec::new();
        let mut ret_iv: Option<Interval> = None;
        let mut pending_regex_groups: Option<usize> = None;

        for (line_num, raw) in &f.lines {
            let line = strip_php_comment(raw).trim();
            if line.is_empty() || line == "<?php" {
                continue;
            }
            if line.contains("replaceCallback(") || line.contains("preg_replace_callback(") {
                pending_regex_groups = Some(1);
            }
            if let Some(cur_sz) = pending_regex_groups {
                if (line.contains("'/") || line.contains("\"/")) && line.contains('(') {
                    let groups = count_regex_capture_groups(line);
                    pending_regex_groups = Some(cur_sz.max(1 + groups));
                }
                if line.contains("function") {
                    if let Some(inner) = extract_paren_inner(line) {
                        for (mvar, _) in parse_php_params(inner) {
                            env.array_sizes.insert(mvar, pending_regex_groups.unwrap_or(1));
                        }
                        pending_regex_groups = None;
                    }
                }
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
            if line.starts_with("if ") || line.starts_with("if(") {
                if let Some(pm_pos) = line.find("preg_match(") {
                    if let Some(close) = line[pm_pos..].find(')') {
                        let inner = &line[pm_pos + 11..pm_pos + close];
                        let parts: Vec<&str> = inner.split(',').collect();
                        if parts.len() >= 3 {
                            let mvar = parts[2].trim();
                            if mvar.starts_with('$') {
                                let sz = if parts[0].contains('(') { 2 } else { 1 };
                                env.array_sizes.insert(mvar.to_string(), sz);
                            }
                        }
                    }
                }
                let cond = extract_paren_inner(line).unwrap_or("");
                if (line.contains("return") || line.contains("throw")) && !line.ends_with('{') {
                    apply_php_guard(cond, false, &mut env);
                } else {
                    scope_stack.push(env.clone());
                    apply_php_guard(cond, true, &mut env);
                }
                continue;
            }
            if line.starts_with("foreach ") || line.starts_with("foreach(") {
                scope_stack.push(env.clone());
                if let Some(inner) = extract_paren_inner(line) {
                    if let Some((arr_part, elem_part)) = inner.split_once(" as ") {
                        let arr_v = arr_part.trim();
                        if f.non_null_elem_params.contains(arr_v) {
                            let elem_v = elem_part
                                .rsplit("=>")
                                .next()
                                .unwrap_or(elem_part)
                                .trim();
                            if elem_v.starts_with('$') {
                                env.nulls.insert(elem_v.to_string(), NullState::NonNull);
                            }
                        }
                    }
                }
                continue;
            }
            if line.starts_with("for ") || line.starts_with("for(") {
                scope_stack.push(env.clone());
                if let Some(inner) = extract_paren_inner(line) {
                    apply_php_for_loop(inner, &mut env);
                }
                continue;
            }

            if let Some((vname, rhs)) = parse_php_assign(line) {
                if let Some(sz) = parse_php_array_size(rhs) {
                    env.array_sizes.insert(vname.clone(), sz);
                }
                let ty = self.eval_type(rhs, &env);
                env.types.insert(vname.clone(), ty);
                let iv = self.eval_interval(rhs, &env);
                env.intervals.insert(vname.clone(), iv);
                if !iv.contains_zero() {
                    env.non_zero.insert(vname.clone());
                } else {
                    env.non_zero.remove(&vname);
                }
                let nst = self.eval_null(rhs, &env);
                env.nulls.insert(vname, nst);
            }

            self.check_null_deref(line, &env, *line_num);
            self.check_div_zero(line, &env, *line_num);
            self.check_oob(line, &env, *line_num);
            self.check_type_errors(line, &env, *line_num);

            if let Some(ret_expr) = line.strip_prefix("return ") {
                let iv = self.eval_interval(ret_expr, &env);
                ret_iv = Some(match ret_iv {
                    Some(prev) => prev.union(iv),
                    None => iv,
                });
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
            returns_alloc_extent: None,
            returns_alloc_param: None,
            field_writes: Vec::new(),
            allocs_param_fields: Vec::new(),
        }
    }
}

#[derive(Debug, Clone)]
struct PhpFunction {
    name: String,
    params: Vec<(String, String)>,
    lines: Vec<(usize, String)>,
    return_non_null: bool,
    non_null_elem_params: HashSet<String>,
}

fn parse_phpdoc_above(lines: &[&str], fn_idx: usize) -> (bool, HashSet<String>) {
    let mut return_non_null = false;
    let mut non_null_elems = HashSet::new();
    let mut k = fn_idx;
    while k > 0 {
        k -= 1;
        let t = lines[k].trim();
        if t.starts_with("/**") {
            for doc_line in &lines[k..fn_idx] {
                let d = doc_line.trim().trim_start_matches('*').trim();
                if let Some(ret) = d.strip_prefix("@return ") {
                    let ty = ret.split_whitespace().next().unwrap_or("");
                    let lower = ty.to_ascii_lowercase();
                    if !ty.is_empty()
                        && !ty.starts_with('?')
                        && !lower.contains("null")
                        && lower != "void"
                        && lower != "mixed"
                    {
                        return_non_null = true;
                    }
                } else if let Some(param) = d.strip_prefix("@param ") {
                    let mut parts = param.split_whitespace();
                    let ty = parts.next().unwrap_or("");
                    let pname = parts.next().unwrap_or("");
                    let lower = ty.to_ascii_lowercase();
                    if ty.ends_with("[]")
                        && !lower.contains("null")
                        && pname.starts_with('$')
                    {
                        non_null_elems.insert(pname.to_string());
                    }
                }
            }
            break;
        }
        if !(t.starts_with('*') || t.starts_with("//") || t.starts_with('#') || t.is_empty()) {
            break;
        }
    }
    (return_non_null, non_null_elems)
}

fn parse_php_functions(src: &str) -> Vec<PhpFunction> {
    let mut out = Vec::new();
    let lines: Vec<&str> = src.lines().collect();
    let mut i = 0usize;
    while i < lines.len() {
        let trimmed = strip_php_comment(lines[i]).trim();
        if let Some(fn_pos) = find_function_kw(trimmed) {
            let after = trimmed[fn_pos + 8..].trim();
            if let Some(lp) = after.find('(') {
                let name = after[..lp].trim().to_string();
                if let Some(rp) = after[lp + 1..].find(')') {
                    let params = parse_php_params(&after[lp + 1..lp + 1 + rp]);
                    let after_rp = after[lp + 1 + rp + 1..].trim();
                    let hint_non_null = after_rp
                        .strip_prefix(':')
                        .map(|r| {
                            let rty = r.trim().trim_end_matches('{').trim();
                            let rl = rty.to_ascii_lowercase();
                            !rty.is_empty()
                                && !rty.starts_with('?')
                                && !rl.contains("null")
                                && rl != "void"
                                && rl != "mixed"
                        })
                        .unwrap_or(false);
                    let (doc_non_null, non_null_elem_params) = parse_phpdoc_above(&lines, i);
                    let return_non_null = hint_non_null || doc_non_null;
                    let mut depth = count_braces(trimmed);
                    let mut body_lines = Vec::new();
                    i += 1;
                    while i < lines.len() && depth == 0 {
                        let l = lines[i];
                        depth += count_braces(l);
                        body_lines.push((i + 1, l.to_string()));
                        i += 1;
                        if l.contains(';') && depth == 0 {
                            break;
                        }
                    }
                    while i < lines.len() && depth > 0 {
                        let l = lines[i];
                        depth += count_braces(l);
                        body_lines.push((i + 1, l.to_string()));
                        i += 1;
                    }
                    out.push(PhpFunction {
                        name,
                        params,
                        lines: body_lines,
                        return_non_null,
                        non_null_elem_params,
                    });
                    continue;
                }
            }
        }
        i += 1;
    }
    out
}

fn find_function_kw(s: &str) -> Option<usize> {
    if s.starts_with("function ") {
        return Some(0);
    }
    s.find(" function ").map(|p| p + 1)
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

fn parse_php_params(s: &str) -> Vec<(String, String)> {
    s.split(',')
        .filter_map(|p| {
            let t = p.trim();
            let dollar = t.find('$')?;
            let ty = t[..dollar].trim().to_string();
            let var: String = t[dollar..]
                .chars()
                .take_while(|c| *c == '$' || c.is_ascii_alphanumeric() || *c == '_')
                .collect();
            if var.len() > 1 { Some((var, ty)) } else { None }
        })
        .collect()
}

fn parse_php_type_hint(ty: &str) -> (PhpTy, NullState) {
    let t = ty.trim();
    if t.is_empty() {
        return (PhpTy::Mixed, NullState::Unknown);
    }
    let nullable = t.starts_with('?') || t.contains("null");
    let base = t.trim_start_matches('?').split('|').next().unwrap_or("").trim();
    let pty = match base {
        "int" => PhpTy::Int,
        "float" => PhpTy::Float,
        "string" => PhpTy::String,
        "bool" => PhpTy::Bool,
        "array" => PhpTy::Array,
        "object" => PhpTy::Object,
        _ => PhpTy::Mixed,
    };
    let nst = if nullable { NullState::Nullable } else { NullState::NonNull };
    (pty, nst)
}

fn parse_php_assign(line: &str) -> Option<(String, &str)> {
    if !line.starts_with('$') {
        return None;
    }
    // The assignment `=` is the first one that is not part of `==`, `=>`, `!=`, `<=`,
    // `>=` or a compound assignment. Only the left-hand side is checked, so a right-hand
    // side that itself compares (`$b = $x === null ? ... : ...`) still assigns.
    let bytes = line.as_bytes();
    let mut eq_pos = None;
    for i in 0..bytes.len() {
        if bytes[i] != b'=' {
            continue;
        }
        let next = bytes.get(i + 1).copied();
        let prev = i.checked_sub(1).map(|p| bytes[p]);
        if next == Some(b'=') || next == Some(b'>') {
            continue;
        }
        if matches!(prev, Some(b'=') | Some(b'!') | Some(b'<') | Some(b'>') | Some(b'+') | Some(b'-') | Some(b'*') | Some(b'/') | Some(b'.')) {
            continue;
        }
        eq_pos = Some(i);
        break;
    }
    let eq = eq_pos?;
    let lhs = line[..eq].trim();
    if lhs.starts_with('$') && lhs[1..].chars().all(|c| c.is_ascii_alphanumeric() || c == '_') {
        Some((lhs.to_string(), line[eq + 1..].trim().trim_end_matches(';').trim()))
    } else {
        None
    }
}

fn parse_php_array_size(rhs: &str) -> Option<usize> {
    let t = rhs.trim();
    let inner = if let Some(after) = t.strip_prefix('[') {
        after.strip_suffix(']')?
    } else if let Some(after) = t.strip_prefix("array(") {
        after.strip_suffix(')')?
    } else {
        return None;
    };
    if inner.trim().is_empty() {
        Some(0)
    } else {
        Some(inner.split(',').count())
    }
}

fn apply_php_guard(cond: &str, positive: bool, env: &mut PhpEnv) {
    for part in cond.split("&&") {
        let p = part.trim();
        if let Some((lhs, rhs)) = p.split_once("!==").or_else(|| p.split_once("!=")) {
            let l = lhs.trim();
            let r = rhs.trim();
            if positive && r.eq_ignore_ascii_case("null") {
                env.nulls.insert(l.to_string(), NullState::NonNull);
            } else if positive && r == "0" {
                env.non_zero.insert(l.to_string());
            }
        } else if let Some((lhs, rhs)) = p.split_once("===").or_else(|| p.split_once("==")) {
            let l = lhs.trim();
            let r = rhs.trim();
            if !positive && r.eq_ignore_ascii_case("null") {
                env.nulls.insert(l.to_string(), NullState::NonNull);
            } else if !positive && r == "0" {
                env.non_zero.insert(l.to_string());
            }
        } else if let Some(inner) = p.strip_prefix("is_int(").and_then(|s| s.strip_suffix(')')) {
            if positive {
                let v = inner.trim().to_string();
                env.types.insert(v.clone(), PhpTy::Int);
                env.nulls.insert(v, NullState::NonNull);
            }
        } else if let Some(inner) = p.strip_prefix("is_string(").and_then(|s| s.strip_suffix(')')) {
            if positive {
                let v = inner.trim().to_string();
                env.types.insert(v.clone(), PhpTy::String);
                env.nulls.insert(v, NullState::NonNull);
            }
        } else if let Some(inner) = p.strip_prefix("is_array(").and_then(|s| s.strip_suffix(')')) {
            if positive {
                let v = inner.trim().to_string();
                env.types.insert(v.clone(), PhpTy::Array);
                env.nulls.insert(v, NullState::NonNull);
            }
        }
    }
}

fn apply_php_for_loop(inner: &str, env: &mut PhpEnv) {
    let parts: Vec<&str> = inner.split(';').collect();
    if parts.len() < 2 {
        return;
    }
    if let Some((vname, rhs)) = parse_php_assign(parts[0].trim()) {
        if let Ok(init_v) = rhs.parse::<i64>() {
            env.intervals.insert(vname.clone(), Interval { min: init_v, max: IV_MAX });
        }
    }
    let cond = parts[1].trim();
    if let Some((lhs, rhs)) = cond.split_once('<') {
        let idx = lhs.trim();
        let r = rhs.trim();
        if let Some(arr) = r.strip_prefix("count(").and_then(|s| s.strip_suffix(')')) {
            env.loop_bounds.insert(idx.to_string(), arr.trim().to_string());
        }
    }
}

fn strip_php_comment(s: &str) -> &str {
    s.split("//").next().unwrap_or(s)
}

fn strip_php_strings(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut chars = s.chars().peekable();
    let mut quote: Option<char> = None;
    let mut escaped = false;
    while let Some(c) = chars.next() {
        if let Some(q) = quote {
            if escaped {
                escaped = false;
                out.push(' ');
            } else if c == '\\' {
                escaped = true;
                out.push(' ');
            } else if c == q {
                quote = None;
                out.push(c);
            } else {
                out.push(' ');
            }
        } else if c == '\'' || c == '"' {
            quote = Some(c);
            out.push(c);
        } else {
            out.push(c);
        }
    }
    out
}

fn count_regex_capture_groups(s: &str) -> usize {
    let bytes = s.as_bytes();
    let mut count = 0usize;
    let mut i = 0usize;
    while i < bytes.len() {
        if bytes[i] == b'\\' {
            i += 2;
            continue;
        }
        if bytes[i] == b'(' && bytes.get(i + 1) != Some(&b'?') {
            count += 1;
        }
        i += 1;
    }
    count
}

fn extract_paren_inner(s: &str) -> Option<&str> {
    let lp = s.find('(')?;
    let rp = s.rfind(')')?;
    (rp > lp).then(|| &s[lp + 1..rp])
}

fn extract_trailing_php_var(s: &str) -> String {
    let t = s.trim();
    let rev: String = t
        .chars()
        .rev()
        .take_while(|c| *c == '$' || c.is_ascii_alphanumeric() || *c == '_')
        .collect();
    let v: String = rev.chars().rev().collect();
    if v.starts_with('$') && v.len() > 1 { v } else { String::new() }
}

fn extract_leading_php_expr(s: &str) -> String {
    let t = s.trim();
    t.chars()
        .take_while(|c| *c == '$' || c.is_ascii_alphanumeric() || *c == '_')
        .collect()
}

/// PHP's superglobals are associative arrays keyed by name, never positional lists.
fn is_php_string_keyed_array(name: &str) -> bool {
    matches!(
        name,
        "$_SERVER"
            | "$_ENV"
            | "$_GET"
            | "$_POST"
            | "$_FILES"
            | "$_COOKIE"
            | "$_SESSION"
            | "$_REQUEST"
            | "$GLOBALS"
    )
}

fn split_binop(s: &str, op: char) -> Option<(&str, &str)> {
    let pos = s.rfind(op)?;
    if pos == 0 { None } else { Some((&s[..pos], &s[pos + 1..])) }
}

fn format_z3_witness(model: &HashMap<String, String>) -> String {
    if model.is_empty() {
        return String::new();
    }
    let mut pairs: Vec<String> = model.iter().map(|(k, v)| format!("{k}={v}")).collect();
    pairs.sort();
    format!(" [Z3 witness: {}]", pairs.join(", "))
}

/// Audit a path (`.php` file or directory) in audit-only mode.
pub fn audit_path(path: &Path) -> Result<LangAudit, String> {
    let mut audit = LangAudit::new("php", path);
    let files = collect_files(path, &["php"]);
    audit.files_scanned = files.len();

    let mut parsed_files: Vec<(String, Vec<PhpFunction>)> = Vec::new();
    let mut non_null_methods: HashSet<String> = HashSet::new();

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
        let src = String::from_utf8_lossy(&bytes);
        let funcs = parse_php_functions(&src);
        for f in &funcs {
            if f.return_non_null && !f.name.is_empty() {
                non_null_methods.insert(f.name.clone());
            }
        }
        parsed_files.push((file_str, funcs));
    }

    for (file_str, funcs) in parsed_files {
        let mut summaries = ProgramSummaries::default();
        let mut analyzer = PhpAnalyzer::new(&file_str, &summaries, &non_null_methods);
        let mut local_sums = Vec::new();
        for f in &funcs {
            local_sums.push(analyzer.analyze_function(f));
        }
        for s in local_sums {
            summaries.summaries.insert(s.name.clone(), s);
        }
        let mut final_analyzer = PhpAnalyzer::new(&file_str, &summaries, &non_null_methods);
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

#[cfg(test)]
mod tests {
    use super::*;

    fn analyze_src(src: &str) -> LangAudit {
        let funcs = parse_php_functions(src);
        let summaries = ProgramSummaries::default();
        let non_null_methods = HashSet::new();
        let mut analyzer = PhpAnalyzer::new("test.php", &summaries, &non_null_methods);
        for f in &funcs {
            let _ = analyzer.analyze_function(f);
        }
        LangAudit {
            language: "php".to_string(),
            root: "test.php".to_string(),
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
    fn test_php_null_deref_and_safe_nav() {
        let vuln = analyze_src("<?php\nfunction bad(?object $u) {\n    return $u->name;\n}\n");
        assert!(vuln.findings.iter().any(|f| f.class == "php-null-deref"));

        let safe = analyze_src("<?php\nfunction ok(?object $u) {\n    if ($u === null) return 0;\n    return $u->name;\n}\n");
        assert!(safe.findings.is_empty());
    }

    #[test]
    fn test_php_div_by_zero_z3_and_guard() {
        let vuln = analyze_src("<?php\nfunction bad(int $a) {\n    $d = 0;\n    return $a / $d;\n}\n");
        assert!(vuln.findings.iter().any(|f| f.class == "php-div-by-zero" && f.verdict == "proved-defect"));

        let safe = analyze_src("<?php\nfunction ok(int $a, int $d) {\n    if ($d !== 0) {\n        return $a / $d;\n    }\n    return 0;\n}\n");
        assert!(safe.findings.is_empty());
    }

    #[test]
    fn test_php_oob_and_for_count() {
        let vuln = analyze_src("<?php\nfunction bad() {\n    $arr = [10, 20, 30];\n    return $arr[5];\n}\n");
        assert!(vuln.findings.iter().any(|f| f.class == "php-oob" && f.verdict == "proved-defect"));

        let safe = analyze_src("<?php\nfunction ok() {\n    $arr = [10, 20, 30];\n    $sum = 0;\n    for ($i = 0; $i < count($arr); $i++) {\n        $sum = $sum + $arr[$i];\n    }\n    return $sum;\n}\n");
        assert!(safe.findings.is_empty());
    }

    #[test]
    fn test_php_type_error_and_is_int_guard() {
        let vuln = analyze_src("<?php\nfunction bad() {\n    $s = \"abc\";\n    return $s + 5;\n}\n");
        assert!(vuln.findings.iter().any(|f| f.class == "php-type-error" && f.verdict == "proved-defect"));

        let safe = analyze_src("<?php\nfunction ok(mixed $x) {\n    if (is_int($x)) {\n        return $x + 1;\n    }\n    return 0;\n}\n");
        assert!(safe.findings.is_empty());
    }
}
