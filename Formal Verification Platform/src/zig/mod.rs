
use crate::langaudit::{collect_files, Finding, LangAudit};
use crate::python::solver::SolverVerdict;
use crate::vir::ast::{VirBinaryOp, VirExpr};
use crate::vir::obligations::discharge_vir_obligation_bv;
use std::collections::{HashMap, HashSet};
use std::fs;
use std::path::Path;

const IV_MIN: i64 = -1_000_000_000;
const IV_MAX: i64 = 1_000_000_000;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum NullState { DefinitelyNull, Nullable, NonNull, Unknown }

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Interval { min: i64, max: i64 }

impl Interval {
    fn top() -> Self { Self { min: IV_MIN, max: IV_MAX } }
    fn exact(v: i64) -> Self { Self { min: v, max: v } }
    fn contains(&self, v: i64) -> bool { v >= self.min && v <= self.max }
    fn add(self, rhs: Self) -> Self { Self { min: self.min.saturating_add(rhs.min), max: self.max.saturating_add(rhs.max) } }
    fn sub(self, rhs: Self) -> Self { Self { min: self.min.saturating_sub(rhs.max), max: self.max.saturating_sub(rhs.min) } }
    fn mul(self, rhs: Self) -> Self {
        let a = [self.min * rhs.min, self.min * rhs.max, self.max * rhs.min, self.max * rhs.max];
        Self { min: a.iter().copied().min().unwrap_or(IV_MIN), max: a.iter().copied().max().unwrap_or(IV_MAX) }
    }
}

#[derive(Debug, Clone, Default)]
struct ZigEnv {
    nulls: HashMap<String, NullState>,
    intervals: HashMap<String, Interval>,
    int_bits: HashMap<String, u32>,
    slice_lens: HashMap<String, i64>,
    loop_bounds: HashMap<String, String>,
    non_zero_vars: HashSet<String>,
}

#[derive(Debug, Clone)]
struct ZigFunction {
    params: Vec<(String, String)>,
    body_lines: Vec<(usize, String)>,
}

pub fn audit_path(path: &Path) -> Result<LangAudit, String> {
    let mut audit = LangAudit::new("zig", path);
    let files = collect_files(path, &["zig"]);
    for f in files {
        let src = fs::read_to_string(&f).map_err(|e| e.to_string())?;
        audit.files_scanned += 1;
        let funcs = extract_functions(&src);
        let mut analyzer = ZigAnalyzer { file: f.display().to_string(), obligations_total: 0, obligations_proved_safe: 0, findings: Vec::new() };
        for func in &funcs {
            analyzer.analyze_function(func);
        }
        audit.functions_lowered += funcs.len();
        audit.obligations_total += analyzer.obligations_total;
        audit.obligations_proved_safe += analyzer.obligations_proved_safe;
        audit.findings.extend(analyzer.findings);
    }
    Ok(audit)
}

fn strip_zig_comments(src: &str) -> Vec<(usize, String)> {
    src.lines().enumerate().map(|(i, l)| (i + 1, l.trim_end().to_string())).collect()
}

fn count_braces(s: &str) -> isize {
    s.chars().fold(0, |acc, c| match c { '{' => acc + 1, '}' => acc - 1, _ => acc })
}

fn extract_functions(src: &str) -> Vec<ZigFunction> {
    let mut funcs = Vec::new();
    let lines: Vec<&str> = src.lines().collect();
    let mut i = 0;
    while i < lines.len() {
        let line = lines[i];
        if line.trim_start().starts_with("pub fn ") || line.trim_start().starts_with("fn ") {
            let name = line.trim_start().trim_start_matches("pub ").trim_start_matches("fn ").split_whitespace().next().unwrap_or("").to_string();
            let params_str = line.split('(').nth(1).and_then(|s| s.rsplit(')').next()).unwrap_or("");
            let params: Vec<(String, String)> = params_str.split(',').filter_map(|p| {
                let p = p.trim();
                if p.is_empty() { return None; }
                let parts: Vec<&str> = p.split_whitespace().collect();
                if parts.len() >= 2 { Some((parts[0].to_string(), parts[1..].join(" "))) } else { None }
            }).collect();
            let mut body_lines = Vec::new();
            let mut depth = 0;
            let mut j = i;
            while j < lines.len() {
                let l = lines[j];
                depth += count_braces(l);
                if j > i || (j == i && l.contains('{')) { body_lines.push((j + 1, l.to_string())); }
                if depth <= 0 && j > i { break; }
                j += 1;
            }
            funcs.push(ZigFunction { params, body_lines });
            i = j + 1;
        } else { i += 1; }
    }
    funcs
}

pub struct ZigAnalyzer {
    pub file: String,
    pub obligations_total: usize,
    pub obligations_proved_safe: usize,
    pub findings: Vec<Finding>,
}

impl ZigAnalyzer {
    pub fn new(file: &str) -> Self {
        ZigAnalyzer {
            file: file.to_string(),
            obligations_total: 0,
            obligations_proved_safe: 0,
            findings: Vec::new(),
        }
    }

    fn emit(&mut self, line: usize, class: &str, verdict: &str, message: String) {
        self.obligations_total += 1;
        if verdict == "safe" {
            self.obligations_proved_safe += 1;
        }
        self.findings.push(Finding {
            file: self.file.clone(),
            line,
            class: class.to_string(),
            verdict: verdict.to_string(),
            message,
        });
    }

    pub fn analyze_function(&mut self, func: &ZigFunction) {
        let mut env = ZigEnv::default();
        for (name, ty) in &func.params {
            if ty.starts_with('?') {
                env.nulls.insert(name.clone(), NullState::Nullable);
            } else {
                env.nulls.insert(name.clone(), NullState::NonNull);
            }
            match ty.as_str() {
                "i8" => { env.int_bits.insert(name.clone(), 8); }
                "i16" => { env.int_bits.insert(name.clone(), 16); }
                "i32" => { env.int_bits.insert(name.clone(), 32); }
                "i64" => { env.int_bits.insert(name.clone(), 64); }
                _ => {}
            }
        }
        self.analyze_block(&func.body_lines, env);
    }

    pub fn analyze_block(&mut self, lines: &[(usize, String)], mut env: ZigEnv) {
        let mut i = 0;
        while i < lines.len() {
            let (line_no, stmt) = &lines[i];
            let trimmed = stmt.trim();

            if trimmed.starts_with("while") && trimmed.contains('{') {
                let mut loop_env = env.clone();
                if let Some(cond) = extract_if_paren(trimmed) {
                    if let Some((lhs, rhs)) = cond.split_once('<') {
                        let ivar = lhs.trim().to_string();
                        if let Some(arr) = rhs.trim().strip_suffix(".len") {
                            loop_env.loop_bounds.insert(ivar.clone(), arr.trim().to_string());
                            loop_env.intervals.insert(ivar, Interval { min: 0, max: IV_MAX });
                        }
                    }
                }
                let (block, next) = collect_brace_block(lines, i);
                self.analyze_block(&block, loop_env);
                i = next.max(i + 1);
                continue;
            }

            if trimmed.starts_with("if") && trimmed.contains('{') {
                let mut then_env = env.clone();
                if let Some(cond) = extract_if_paren(trimmed) {
                    if let Some((lhs, rhs)) = cond.split_once("!=") {
                        if rhs.trim() == "0" {
                            then_env.non_zero_vars.insert(lhs.trim().to_string());
                        } else if rhs.trim() == "null" {
                            then_env.nulls.insert(lhs.trim().to_string(), NullState::NonNull);
                        }
                    }
                }
                if trimmed.contains('|') {
                    if let Some((_, rest)) = trimmed.split_once('|') {
                        if let Some((cap, _)) = rest.split_once('|') {
                            then_env.nulls.insert(cap.trim().to_string(), NullState::NonNull);
                        }
                    }
                }
                let (block, next) = collect_brace_block(lines, i);
                self.analyze_block(&block, then_env);
                i = next.max(i + 1);
                continue;
            }

            self.check_null_unwrap(trimmed, &env, *line_no);
            self.check_div_by_zero(trimmed, &env, *line_no);
            self.check_slice_oob(trimmed, &env, *line_no);
            self.check_overflow(trimmed, &env, *line_no);
            self.update_state(trimmed, &mut env);
            i += 1;
        }
    }

    pub fn update_state(&self, stmt: &str, env: &mut ZigEnv) {
        let trimmed = stmt.trim();
        if let Some(rest) = trimmed.strip_prefix("const ") {
            if let Some(colon_pos) = rest.find(':') {
                let name = rest[..colon_pos].trim().to_string();
                let ty_val = rest[colon_pos + 1..].trim();
                if let Some(eq_pos) = ty_val.find('=') {
                    let ty = ty_val[..eq_pos].trim().to_string();
                    let val = ty_val[eq_pos + 1..].trim().to_string();
                    if ty.starts_with('?') {
                        env.nulls.insert(name.clone(), NullState::Nullable);
                    } else {
                        env.nulls.insert(name.clone(), NullState::NonNull);
                    }
                    match ty.as_str() {
                        "i8" => { env.int_bits.insert(name.clone(), 8); }
                        "i16" => { env.int_bits.insert(name.clone(), 16); }
                        "i32" => { env.int_bits.insert(name.clone(), 32); }
                        "i64" => { env.int_bits.insert(name.clone(), 64); }
                        _ => {}
                    }
                    if let Ok(v) = val.trim_end_matches(';').trim().parse::<i64>() {
                        env.intervals.insert(name.clone(), Interval::exact(v));
                    }
                }
            }
        }
        if let Some(rest) = trimmed.strip_prefix("var ") {
            if let Some(colon_pos) = rest.find(':') {
                let name = rest[..colon_pos].trim().to_string();
                let ty_val = rest[colon_pos + 1..].trim();
                if let Some(eq_pos) = ty_val.find('=') {
                    let ty = ty_val[..eq_pos].trim().to_string();
                    let val = ty_val[eq_pos + 1..].trim().to_string();
                    env.nulls.insert(name.clone(), NullState::NonNull);
                    match ty.as_str() {
                        "i8" => { env.int_bits.insert(name.clone(), 8); }
                        "i16" => { env.int_bits.insert(name.clone(), 16); }
                        "i32" => { env.int_bits.insert(name.clone(), 32); }
                        "i64" => { env.int_bits.insert(name.clone(), 64); }
                        _ => {}
                    }
                    if let Ok(v) = val.trim_end_matches(';').trim().parse::<i64>() {
                        env.intervals.insert(name.clone(), Interval::exact(v));
                    }
                }
            }
        }
        if trimmed.starts_with("const ") && trimmed.contains("[_]") {
            let name_part = &trimmed[6..];
            if let Some(eq_pos) = name_part.find('=') {
                let name = name_part[..eq_pos].trim().to_string();
                let len = if let (Some(l), Some(r)) = (trimmed.find('{'), trimmed.rfind('}')) {
                    let inner = trimmed[l + 1..r].trim();
                    if inner.is_empty() { 0 } else { inner.split(',').count() as i64 }
                } else {
                    0
                };
                env.slice_lens.insert(name, len);
            }
        }
    }

    pub fn eval_interval(&self, expr: &str, env: &ZigEnv) -> Interval {
        let trimmed = expr.trim();
        if let Ok(v) = trimmed.parse::<i64>() {
            return Interval::exact(v);
        }
        if let Some(iv) = env.intervals.get(trimmed) {
            return iv.clone();
        }
        Interval::top()
    }
}

pub fn collect_brace_block(lines: &[(usize, String)], start_idx: usize) -> (Vec<(usize, String)>, usize) {
    let mut depth = count_braces(&lines[start_idx].1);
    let mut block = Vec::new();
    let mut k = start_idx + 1;
    while k < lines.len() && depth > 0 {
        let (ln, ref txt) = lines[k];
        depth += count_braces(txt);
        if depth > 0 {
            block.push((ln, txt.clone()));
        } else if let Some(pos) = txt.rfind('}') {
            let pre = txt[..pos].trim();
            if !pre.is_empty() {
                block.push((ln, pre.to_string()));
            }
        }
        k += 1;
    }
    (block, k)
}

pub fn extract_if_paren(t: &str) -> Option<&str> {
    let t = t.trim();
    if let Some(start) = t.find('(') {
        let rest = &t[start + 1..];
        if let Some(end) = rest.rfind(')') {
            return Some(&rest[..end]);
        }
    }
    None
}


impl ZigAnalyzer {
    fn check_null_unwrap(&mut self, t: &str, env: &ZigEnv, line: usize) {
        let Some(pos) = t.find(".?") else { return };
        let ident = extract_trailing_ident(&t[..pos]);
        if let Some(ns) = env.nulls.get(ident) {
            match ns {
                NullState::DefinitelyNull => {
                    self.emit(line, "zig-null-unwrap", "proved-defect", format!("'{}' is definitely null at unwrap", ident));
                }
                NullState::Nullable | NullState::Unknown => {
                    self.emit(line, "zig-null-unwrap", "possible-defect", format!("'{}' may be null at unwrap", ident));
                }
                NullState::NonNull => {
                    self.obligations_total += 1;
                    self.obligations_proved_safe += 1;
                }
            }
        }
    }

    fn check_div_by_zero(&mut self, t: &str, env: &ZigEnv, line: usize) {
        let divisor = if t.contains("@divTrunc(") || t.contains("@divFloor(") || t.contains("@mod(") {
            let start = t.find('(').unwrap_or(0);
            let after = &t[start + 1..];
            let Some(comma) = after.find(',') else { return };
            extract_leading_expr(&after[comma + 1..]).trim()
        } else if t.contains(" / ") || t.contains(" % ") {
            let op_pos = if t.contains(" / ") { t.find(" / ") } else { t.find(" % ") };
            match op_pos {
                Some(p) => extract_leading_expr(&t[p + 3..]).trim(),
                None => return,
            }
        } else {
            return;
        };

        if divisor.is_empty() { return; }

        if let Some(lit) = parse_zig_int_literal(divisor) {
            self.obligations_total += 1;
            if lit != 0 {
                self.obligations_proved_safe += 1;
            } else {
                self.emit(line, "zig-div-by-zero", "proved-defect", format!("divisor '{}' is zero", divisor));
            }
            return;
        }

        if env.non_zero_vars.contains(divisor) {
            self.obligations_total += 1;
            self.obligations_proved_safe += 1;
            return;
        }

        let iv = env.intervals.get(divisor);
        match iv {
            Some(iv) => {
                if !iv.contains(0) {
                    self.obligations_total += 1;
                    self.obligations_proved_safe += 1;
                    return;
                }
            }
            None => {}
        }

        let zero_expr = VirExpr::ConstInt(0, 64);
        let var_expr = VirExpr::Var(divisor.to_string());
        let violation = VirExpr::Binary(VirBinaryOp::Eq, Box::new(var_expr), Box::new(zero_expr));
        let bv_vars = vec![divisor.to_string()];
        let bits = env.int_bits.get(divisor).copied().unwrap_or(64);
        let verdict = discharge_vir_obligation_bv(&[], &violation, &bv_vars, bits, true, 100);
        match verdict {
            SolverVerdict::Pass => {
                self.obligations_total += 1;
                self.obligations_proved_safe += 1;
            }
            SolverVerdict::Fail { .. } => {
                self.emit(line, "zig-div-by-zero", "proved-defect", format!("divisor '{}' can be zero", divisor));
            }
            SolverVerdict::Warn { .. } => {
                self.emit(line, "zig-div-by-zero", "possible-defect", format!("divisor '{}' may be zero", divisor));
            }
        }
    }

    fn check_slice_oob(&mut self, t: &str, env: &ZigEnv, line: usize) {
        let bracket = match t.find('[') { Some(p) => p, None => return };
        let close = match t[bracket..].find(']') { Some(p) => bracket + p, None => return };
        let idx_str = &t[bracket + 1..close];
        let idx_ident = extract_trailing_ident(idx_str.trim());
        if idx_ident.is_empty() { return; }

        let arr_name = extract_trailing_ident(&t[..bracket]).trim();
        let len = match env.slice_lens.get(arr_name) { Some(l) => *l, None => return };

        let iv = self.eval_interval(idx_str, env);
        if iv.min >= 0 && iv.max < len {
            self.obligations_total += 1;
            self.obligations_proved_safe += 1;
            return;
        }
        if iv.min >= len || iv.max < 0 {
            self.emit(line, "zig-slice-oob", "proved-defect", format!("index '{}' out of bounds for len {}", idx_str.trim(), len));
            return;
        }

        let zero = VirExpr::ConstInt(0, 64);
        let idx_e = VirExpr::Var(idx_ident.to_string());
        let len_e = VirExpr::ConstInt(len as i128, 64);
        let ge_zero = VirExpr::Binary(VirBinaryOp::Ge, Box::new(idx_e.clone()), Box::new(zero.clone()));
        let lt_len = VirExpr::Binary(VirBinaryOp::Lt, Box::new(idx_e), Box::new(len_e));
        let safe_cond = VirExpr::Binary(VirBinaryOp::Or, Box::new(ge_zero), Box::new(lt_len));

        let bv_vars = vec![idx_ident.to_string()];
        let bits = env.int_bits.get(idx_ident).copied().unwrap_or(64);
        let verdict = discharge_vir_obligation_bv(&[], &safe_cond, &bv_vars, bits, true, 100);
        match verdict {
            SolverVerdict::Pass => {
                self.obligations_total += 1;
                self.obligations_proved_safe += 1;
            }
            SolverVerdict::Fail { .. } => {
                self.emit(line, "zig-slice-oob", "proved-defect", format!("index '{}' out of bounds for len {}", idx_ident, len));
            }
            SolverVerdict::Warn { .. } => {
                self.emit(line, "zig-slice-oob", "possible-defect", format!("index '{}' may be out of bounds for len {}", idx_ident, len));
            }
        }
    }

    fn check_overflow(&mut self, t: &str, env: &ZigEnv, line: usize) {
        let op = if t.contains(" + ") { " + " } else if t.contains(" - ") { " - " } else if t.contains(" * ") { " * " } else { return };
        let pos = match t.find(op) { Some(p) => p, None => return };
        let lhs_str = extract_trailing_ident(&t[..pos]).trim();
        let rhs_str = extract_leading_expr(&t[pos + op.len()..]);
        if lhs_str.is_empty() || rhs_str.is_empty() { return; }

        let bits = match env.int_bits.get(lhs_str) { Some(b) => *b, None => return };
        let max_val: i128 = (1i128 << (bits - 1)) - 1;
        let min_val: i128 = -(1i128 << (bits - 1));

        let l_iv = self.eval_interval(lhs_str, env);
        let r_iv = self.eval_interval(rhs_str, env);
        let res_iv = match op {
            " + " => l_iv.add(r_iv),
            " - " => l_iv.sub(r_iv),
            _ => l_iv.mul(r_iv),
        };
        if i128::from(res_iv.min) >= min_val && i128::from(res_iv.max) <= max_val {
            self.obligations_total += 1;
            self.obligations_proved_safe += 1;
            return;
        }

        self.emit(line, "zig-overflow", "proved-defect", format!("'{}' may overflow {}-bit signed int", lhs_str, bits));
    }
}

fn extract_trailing_ident(s: &str) -> &str {
    let s = s.trim_end();
    let bytes = s.as_bytes();
    let mut end = bytes.len();
    while end > 0 && (bytes[end - 1].is_ascii_alphanumeric() || bytes[end - 1] == b'_') {
        end -= 1;
    }
    &s[end..]
}

fn extract_leading_expr(s: &str) -> &str {
    let s = s.trim_start();
    let bytes = s.as_bytes();
    let mut start = 0;
    while start < bytes.len() && (bytes[start].is_ascii_alphanumeric() || bytes[start] == b'_') {
        start += 1;
    }
    &s[..start]
}

fn parse_zig_int_literal(s: &str) -> Option<i64> {
    let clean: String = s.trim().chars().filter(|&c| c != '_').collect();
    if clean.is_empty() {
        return None;
    }
    let (neg, rest) = if let Some(r) = clean.strip_prefix('-') {
        (true, r)
    } else {
        (false, clean.as_str())
    };
    let val = if let Some(h) = rest.strip_prefix("0x").or_else(|| rest.strip_prefix("0X")) {
        i64::from_str_radix(h, 16).ok()?
    } else if let Some(b) = rest.strip_prefix("0b").or_else(|| rest.strip_prefix("0B")) {
        i64::from_str_radix(b, 2).ok()?
    } else if let Some(o) = rest.strip_prefix("0o").or_else(|| rest.strip_prefix("0O")) {
        i64::from_str_radix(o, 8).ok()?
    } else {
        rest.parse::<i64>().ok()?
    };
    Some(if neg { -val } else { val })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run_zig(src: &str) -> Vec<Finding> {
        let fns = extract_functions(src);
        let mut a = ZigAnalyzer::new("test.zig");
        for f in &fns {
            a.analyze_function(f);
        }
        a.findings
    }

    #[test]
    fn test_zig_unwrap() {
        let findings = run_zig("pub fn bad() i32 {\n    const x: ?i32 = null;\n    return x.?;\n}\n");
        assert!(findings.iter().any(|f| f.class == "zig-null-unwrap"));
    }

    #[test]
    fn test_zig_div() {
        let findings = run_zig("pub fn bad(a: i32) i32 {\n    const d: i32 = 0;\n    return @divTrunc(a, d);\n}\n");
        assert!(findings.iter().any(|f| f.class == "zig-div-by-zero"));
    }

    #[test]
    fn test_zig_oob() {
        let findings = run_zig("pub fn bad() i32 {\n    const arr = [_]i32{ 1, 2, 3 };\n    return arr[5];\n}\n");
        assert!(findings.iter().any(|f| f.class == "zig-slice-oob"));
    }

    #[test]
    fn test_zig_overflow() {
        let findings = run_zig("pub fn bad() i8 {\n    const x: i8 = 127;\n    return x + 1;\n}\n");
        assert!(findings.iter().any(|f| f.class == "zig-overflow"));
    }
}

