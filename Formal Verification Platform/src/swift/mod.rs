//! Swift formal verification frontend (`lang-swift`).
//!
//! Analyses Swift sources for:
//! 1. `swift-force-unwrap` -- force-unwrapping (`x!`) of `nil` or unguarded `Optional` values
//!    (models `if let v = x`, `guard let v = x else { ... }`, `if x != nil`, `guard x != nil`).
//! 2. `swift-div-by-zero` -- `/` and `%` by zero (with interval + `!= 0` / `guard` sensitivity).
//! 3. `swift-oob` -- array indexing `arr[i]` out-of-bounds (models `0..<arr.count`, `0..<N`,
//!    `arr.count` guards, and fixed-size array literals).
//! 4. `swift-overflow` -- signed 64-bit integer overflow (`Int.max + ...`, `Int.min - ...`).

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
enum NullState {
    DefinitelyNull,
    Nullable,
    NonNull,
    Unknown,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Interval {
    min: i64,
    max: i64,
}

impl Interval {
    fn top() -> Self {
        Self { min: IV_MIN, max: IV_MAX }
    }
    fn exact(v: i64) -> Self {
        Self { min: v, max: v }
    }
    fn contains(&self, v: i64) -> bool {
        self.min <= v && v <= self.max
    }
    fn add(self, rhs: Self) -> Self {
        Self {
            min: self.min.saturating_add(rhs.min).max(IV_MIN),
            max: self.max.saturating_add(rhs.max).min(IV_MAX),
        }
    }
    fn sub(self, rhs: Self) -> Self {
        Self {
            min: self.min.saturating_sub(rhs.max).max(IV_MIN),
            max: self.max.saturating_sub(rhs.min).min(IV_MAX),
        }
    }
    fn mul(self, rhs: Self) -> Self {
        let prods = [
            self.min.saturating_mul(rhs.min),
            self.min.saturating_mul(rhs.max),
            self.max.saturating_mul(rhs.min),
            self.max.saturating_mul(rhs.max),
        ];
        Self {
            min: (*prods.iter().min().unwrap_or(&IV_MIN)).max(IV_MIN),
            max: (*prods.iter().max().unwrap_or(&IV_MAX)).min(IV_MAX),
        }
    }
}

#[derive(Debug, Clone, Default)]
struct SwiftEnv {
    nulls: HashMap<String, NullState>,
    intervals: HashMap<String, Interval>,
    /// Variables that hold `Int.max` or `Int.min` exactly (for overflow detection).
    extremes: HashMap<String, i64>,
    array_lens: HashMap<String, i64>,
    /// `var -> array_name` when bounded by `0..<arr.count`.
    loop_bounds: HashMap<String, String>,
    non_zero_vars: HashSet<String>,
}

#[derive(Debug, Clone, Default)]
struct SwiftCalleeSummary {
    can_return_null: bool,
    can_return_zero: bool,
}

type SwiftSummaries = HashMap<String, SwiftCalleeSummary>;

#[derive(Debug, Clone)]
struct SwiftFunction {
    name: String,
    params: Vec<(String, String)>,
    body_start_line: usize,
    body_lines: Vec<(usize, String)>,
}

pub fn audit_path(path: &Path) -> Result<LangAudit, String> {
    let mut audit = LangAudit::new("swift", path);
    let files = collect_files(path, &["swift"]);
    if files.is_empty() {
        audit.notes.push("no .swift files found under path".to_string());
        return Ok(audit);
    }

    let mut parsed_files = Vec::new();
    for f in &files {
        audit.files_scanned += 1;
        let Ok(src) = fs::read_to_string(f) else {
            audit.files_unparsed += 1;
            continue;
        };
        let funcs = extract_functions(&src);
        parsed_files.push((f.display().to_string(), funcs));
    }

    let mut summaries = SwiftSummaries::default();
    for (_file, funcs) in &parsed_files {
        for func in funcs {
            summaries.insert(func.name.clone(), summarize_function(func));
        }
    }

    for (file, funcs) in parsed_files {
        let mut engine = SwiftAnalyzer {
            file,
            obligations_total: 0,
            obligations_proved_safe: 0,
            findings: Vec::new(),
            summaries: &summaries,
        };
        for func in &funcs {
            audit.functions_lowered += 1;
            engine.analyze_function(func);
        }
        audit.obligations_total += engine.obligations_total;
        audit.obligations_proved_safe += engine.obligations_proved_safe;
        audit.findings.extend(engine.findings);
    }

    Ok(audit)
}

fn summarize_function(func: &SwiftFunction) -> SwiftCalleeSummary {
    let mut summary = SwiftCalleeSummary::default();
    for (_ln, raw) in &func.body_lines {
        let t = raw.trim();
        if let Some(rest) = t.strip_prefix("return ") {
            let expr = rest.trim();
            if expr == "nil" {
                summary.can_return_null = true;
            }
            if let Ok(v) = expr.parse::<i64>() {
                if v == 0 {
                    summary.can_return_zero = true;
                }
            }
        }
    }
    summary
}

fn strip_swift_comments(src: &str) -> Vec<(usize, String)> {
    let mut out = Vec::new();
    let mut in_block = false;
    for (idx, raw) in src.lines().enumerate() {
        let mut s = raw.to_string();
        if in_block {
            if let Some(end) = s.find("*/") {
                s = s[end + 2..].to_string();
                in_block = false;
            } else {
                out.push((idx + 1, String::new()));
                continue;
            }
        }
        while let Some(start) = s.find("/*") {
            if let Some(end) = s[start + 2..].find("*/") {
                let mut next = s[..start].to_string();
                next.push(' ');
                next.push_str(&s[start + 2 + end + 2..]);
                s = next;
            } else {
                s.truncate(start);
                in_block = true;
                break;
            }
        }
        if let Some(sl) = find_line_comment(&s) {
            s.truncate(sl);
        }
        out.push((idx + 1, s));
    }
    out
}

fn find_line_comment(s: &str) -> Option<usize> {
    let bytes = s.as_bytes();
    let mut in_str = false;
    let mut escape = false;
    let mut i = 0;
    while i < bytes.len() {
        let b = bytes[i];
        if in_str {
            if escape {
                escape = false;
            } else if b == b'\\' {
                escape = true;
            } else if b == b'"' {
                in_str = false;
            }
        } else if b == b'"' {
            in_str = true;
        } else if b == b'/' && i + 1 < bytes.len() && bytes[i + 1] == b'/' {
            return Some(i);
        }
        i += 1;
    }
    None
}

fn extract_functions(src: &str) -> Vec<SwiftFunction> {
    let lines = strip_swift_comments(src);
    let mut funcs = Vec::new();
    let mut i = 0;
    while i < lines.len() {
        let (ln, ref text) = lines[i];
        let trimmed = text.trim();
        if let Some(sig_rest) = trimmed.strip_prefix("func ") {
            if let Some((name, params)) = parse_swift_sig(sig_rest) {
                let mut brace_depth = count_braces(trimmed);
                let mut body = Vec::new();
                if brace_depth == 0 {
                    // Opening brace might be on next line.
                    let mut j = i + 1;
                    while j < lines.len() {
                        brace_depth += count_braces(&lines[j].1);
                        if brace_depth > 0 {
                            i = j;
                            break;
                        }
                        j += 1;
                    }
                }
                let mut k = i + 1;
                while k < lines.len() && brace_depth > 0 {
                    let (bln, ref btxt) = lines[k];
                    brace_depth += count_braces(btxt);
                    if brace_depth > 0 {
                        body.push((bln, btxt.clone()));
                    } else {
                        // Closing brace line may have statements before '}'.
                        if let Some(pos) = btxt.rfind('}') {
                            let pre = btxt[..pos].trim();
                            if !pre.is_empty() {
                                body.push((bln, pre.to_string()));
                            }
                        }
                    }
                    k += 1;
                }
                funcs.push(SwiftFunction {
                    name,
                    params,
                    body_start_line: ln,
                    body_lines: body,
                });
                i = k;
                continue;
            }
        }
        i += 1;
    }
    funcs
}

fn parse_swift_sig(sig: &str) -> Option<(String, Vec<(String, String)>)> {
    let lp = sig.find('(')?;
    let name = sig[..lp].trim().to_string();
    let rp = sig[lp + 1..].find(')')? + lp + 1;
    let params_str = &sig[lp + 1..rp];
    let mut params = Vec::new();
    for raw_p in params_str.split(',') {
        let p = raw_p.trim();
        if p.is_empty() {
            continue;
        }
        if let Some((lhs, ty)) = p.split_once(':') {
            // Swift param can be `_ x` or `label name` or `x`
            let pname = lhs.split_whitespace().last().unwrap_or("").trim();
            if !pname.is_empty() {
                params.push((pname.to_string(), ty.trim().to_string()));
            }
        }
    }
    Some((name, params))
}

fn count_braces(s: &str) -> isize {
    let mut d = 0isize;
    let mut in_str = false;
    let mut esc = false;
    for b in s.bytes() {
        if in_str {
            if esc {
                esc = false;
            } else if b == b'\\' {
                esc = true;
            } else if b == b'"' {
                in_str = false;
            }
            continue;
        }
        match b {
            b'"' => in_str = true,
            b'{' => d += 1,
            b'}' => d -= 1,
            _ => {}
        }
    }
    d
}

struct SwiftAnalyzer<'a> {
    file: String,
    obligations_total: usize,
    obligations_proved_safe: usize,
    findings: Vec<Finding>,
    summaries: &'a SwiftSummaries,
}

impl<'a> SwiftAnalyzer<'a> {
    fn emit(&mut self, line: usize, class: &str, verdict: &str, message: String) {
        self.findings.push(Finding {
            file: self.file.clone(),
            line,
            class: class.to_string(),
            verdict: verdict.to_string(),
            message,
        });
    }

    fn analyze_function(&mut self, func: &SwiftFunction) {
        let mut base_env = SwiftEnv::default();
        for (pname, pty) in &func.params {
            if pty.ends_with('?') {
                base_env.nulls.insert(pname.clone(), NullState::Nullable);
            } else {
                base_env.nulls.insert(pname.clone(), NullState::NonNull);
            }
            base_env.intervals.insert(pname.clone(), Interval::top());
        }
        let _ = func.body_start_line;
        self.analyze_block(&func.body_lines, base_env);
    }

    fn analyze_block(&mut self, lines: &[(usize, String)], mut env: SwiftEnv) {
        let mut i = 0;
        while i < lines.len() {
            let (ln, ref raw) = lines[i];
            let t = raw.trim();
            if t.is_empty() {
                i += 1;
                continue;
            }

            // `guard ... else { ... }`
            if t.starts_with("guard ") {
                self.apply_swift_guard(t, &mut env);
                if t.contains('{') && !t.contains('}') {
                    // skip guard else block (early return/throw)
                    let mut depth = count_braces(t);
                    i += 1;
                    while i < lines.len() && depth > 0 {
                        depth += count_braces(&lines[i].1);
                        i += 1;
                    }
                    continue;
                }
                i += 1;
                continue;
            }

            // `for i in 0..<arr.count` or `for i in 0..<N`
            if t.starts_with("for ") && t.contains(" in ") && t.contains('{') {
                let mut loop_env = env.clone();
                apply_swift_for_loop(t, &mut loop_env);
                let (body, next_i) = collect_brace_block(lines, i);
                self.analyze_block(&body, loop_env);
                i = next_i;
                continue;
            }

            // `if ... { ... } [else { ... }]`
            if t.starts_with("if ") && t.contains('{') {
                let (then_body, after_then) = collect_brace_block(lines, i);
                let mut then_env = env.clone();
                let mut else_env = env.clone();
                apply_swift_if_cond(t, &mut then_env, &mut else_env);
                self.analyze_block(&then_body, then_env);

                // Check for `} else {` on the closing line of then_body or next line
                let closing_line = if after_then > 0 && after_then <= lines.len() {
                    lines[after_then - 1].1.trim()
                } else {
                    ""
                };
                if closing_line.contains("else") && closing_line.contains('{') {
                    let (else_body, after_else) = collect_brace_block(lines, after_then - 1);
                    self.analyze_block(&else_body, else_env);
                    i = after_else;
                } else if after_then < lines.len() && lines[after_then].1.trim().starts_with("else") {
                    let (else_body, after_else) = collect_brace_block(lines, after_then);
                    self.analyze_block(&else_body, else_env);
                    i = after_else;
                } else {
                    i = after_then;
                }
                continue;
            }

            // Checks on this statement
            self.check_force_unwraps(t, &env, ln);
            self.check_div_by_zero(t, &env, ln);
            self.check_oob(t, &env, ln);
            self.check_overflow(t, &env, ln);

            // State update
            self.update_state(t, &mut env);
            i += 1;
        }
    }

    fn apply_swift_guard(&self, stmt: &str, env: &mut SwiftEnv) {
        let cond = stmt
            .strip_prefix("guard ")
            .unwrap_or(stmt)
            .split("else")
            .next()
            .unwrap_or("")
            .trim();
        // `guard let v = x` or `guard let x`
        if let Some(rest) = cond.strip_prefix("let ") {
            if let Some((lhs, rhs)) = rest.split_once('=') {
                let l = lhs.trim();
                let r = rhs.trim();
                env.nulls.insert(l.to_string(), NullState::NonNull);
                env.nulls.insert(r.to_string(), NullState::NonNull);
                if let Some(iv) = env.intervals.get(r).copied() {
                    env.intervals.insert(l.to_string(), iv);
                }
            } else {
                let v = rest.trim();
                env.nulls.insert(v.to_string(), NullState::NonNull);
            }
            return;
        }
        for part in cond.split("&&") {
            let p = part.trim();
            if let Some((lhs, rhs)) = p.split_once("!=") {
                let l = lhs.trim();
                let r = rhs.trim();
                if r == "nil" {
                    env.nulls.insert(l.to_string(), NullState::NonNull);
                } else if r == "0" {
                    env.non_zero_vars.insert(l.to_string());
                }
            } else if let Some((lhs, rhs)) = p.split_once('>') {
                if !lhs.ends_with('=') {
                    let l = lhs.trim();
                    if let Ok(v) = rhs.trim().parse::<i64>() {
                        let cur = env.intervals.get(l).copied().unwrap_or_else(Interval::top);
                        env.intervals.insert(l.to_string(), Interval { min: cur.min.max(v + 1), max: cur.max });
                    }
                }
            } else if let Some((lhs, rhs)) = p.split_once(">=") {
                let l = lhs.trim();
                if let Ok(v) = rhs.trim().parse::<i64>() {
                    let cur = env.intervals.get(l).copied().unwrap_or_else(Interval::top);
                    env.intervals.insert(l.to_string(), Interval { min: cur.min.max(v), max: cur.max });
                }
            } else if let Some((lhs, rhs)) = p.split_once('<') {
                if !lhs.ends_with('=') {
                    let l = lhs.trim();
                    let r = rhs.trim();
                    if let Some(arr) = r.strip_suffix(".count") {
                        env.loop_bounds.insert(l.to_string(), arr.trim().to_string());
                    } else if let Ok(v) = r.parse::<i64>() {
                        let cur = env.intervals.get(l).copied().unwrap_or_else(Interval::top);
                        env.intervals.insert(l.to_string(), Interval { min: cur.min, max: cur.max.min(v - 1) });
                    }
                }
            }
        }
    }

    fn check_force_unwraps(&mut self, line_txt: &str, env: &SwiftEnv, line: usize) {
        let bytes = line_txt.as_bytes();
        let mut in_str = false;
        let mut esc = false;
        let mut i = 0;
        while i < bytes.len() {
            let b = bytes[i];
            if in_str {
                if esc {
                    esc = false;
                } else if b == b'\\' {
                    esc = true;
                } else if b == b'"' {
                    in_str = false;
                }
                i += 1;
                continue;
            }
            if b == b'"' {
                in_str = true;
                i += 1;
                continue;
            }
            // Postfix `!` (not `!=`)
            if b == b'!' && (i + 1 >= bytes.len() || bytes[i + 1] != b'=') && i > 0 {
                let prev = bytes[i - 1];
                if prev.is_ascii_alphanumeric() || prev == b'_' || prev == b')' {
                    let prefix = &line_txt[..i];
                    let ident = extract_trailing_ident(prefix);
                    // `try!` disables error propagation and `as!` is a forced cast: both trap
                    // on a thrown error / type mismatch, but neither unwraps an Optional, so
                    // the optional-force-unwrap claim does not apply to them.
                    if matches!(ident, "try" | "as") {
                        i += 1;
                        continue;
                    }
                    if !ident.is_empty() {
                        self.obligations_total += 1;
                        let st = env.nulls.get(ident).copied().unwrap_or(NullState::Unknown);
                        match st {
                            NullState::NonNull => {
                                self.obligations_proved_safe += 1;
                            }
                            NullState::DefinitelyNull => {
                                self.emit(
                                    line,
                                    "swift-force-unwrap",
                                    "proved-defect",
                                    format!("Force-unwrap `{ident}!` on definitely nil value"),
                                );
                            }
                            NullState::Nullable | NullState::Unknown => {
                                self.emit(
                                    line,
                                    "swift-force-unwrap",
                                    "possible-defect",
                                    format!("Unguarded force-unwrap `{ident}!` on optional value"),
                                );
                            }
                        }
                    }
                }
            }
            i += 1;
        }
    }

    fn check_div_by_zero(&mut self, line_txt: &str, env: &SwiftEnv, line: usize) {
        // A `/` inside a string literal (`"POST / HTTP/1.1"`) is text, not a division.
        let masked = mask_swift_string_literals(line_txt);
        for op in [" / ", " % "] {
            if let Some((_lhs, rhs)) = masked.split_once(op) {
                let rhs_tok = extract_leading_expr(rhs);
                if rhs_tok.is_empty() {
                    continue;
                }
                self.obligations_total += 1;
                if env.non_zero_vars.contains(rhs_tok) {
                    self.obligations_proved_safe += 1;
                    continue;
                }
                // A numeric literal's value decides the obligation (`0` stays a defect);
                // `MemoryLayout<T>.size`/`.stride`/`.alignment` are at least 1.
                if swift_literal_nonzero(rhs_tok) == Some(true) {
                    self.obligations_proved_safe += 1;
                    continue;
                }
                if is_memory_layout_extent(rhs) {
                    self.obligations_proved_safe += 1;
                    continue;
                }
                let iv = self.eval_interval(rhs_tok, env);
                if iv.min == 0 && iv.max == 0 {
                    self.emit(
                        line,
                        "swift-div-by-zero",
                        "proved-defect",
                        format!("Division/modulo by zero: `{rhs_tok}` is 0"),
                    );
                } else if !iv.contains(0) {
                    self.obligations_proved_safe += 1;
                } else {
                    // Try Z3 bit-vector obligation discharge
                    let assumptions = vec![
                        VirExpr::Binary(
                            VirBinaryOp::Ge,
                            Box::new(VirExpr::Var(rhs_tok.to_string())),
                            Box::new(VirExpr::ConstInt(iv.min as i128, 64)),
                        ),
                        VirExpr::Binary(
                            VirBinaryOp::Le,
                            Box::new(VirExpr::Var(rhs_tok.to_string())),
                            Box::new(VirExpr::ConstInt(iv.max as i128, 64)),
                        ),
                    ];
                    let viol = VirExpr::Binary(
                        VirBinaryOp::Eq,
                        Box::new(VirExpr::Var(rhs_tok.to_string())),
                        Box::new(VirExpr::ConstInt(0, 64)),
                    );
                    let vars = vec![rhs_tok.to_string()];
                    match discharge_vir_obligation_bv(&assumptions, &viol, &vars, 64, true, 500) {
                        SolverVerdict::Pass => self.obligations_proved_safe += 1,
                        SolverVerdict::Fail { .. } => self.emit(
                            line,
                            "swift-div-by-zero",
                            "possible-defect",
                            format!("Potential division/modulo by zero: `{rhs_tok}` may be 0"),
                        ),
                        SolverVerdict::Warn { .. } => self.emit(
                            line,
                            "swift-div-by-zero",
                            "possible-defect",
                            format!("Unproven non-zero divisor `{rhs_tok}`"),
                        ),
                    }
                }
            }
        }
    }

    fn check_oob(&mut self, line_txt: &str, env: &SwiftEnv, line: usize) {
        // Ignore array literal declarations like `let arr = [1, 2, 3]`
        if let Some((_, rhs)) = line_txt.split_once('=') {
            if rhs.trim_start().starts_with('[') && !line_txt.trim_start().starts_with("return ") {
                // Could still contain indexing on rhs, but literal `[1, 2, 3]` has no preceding ident.
            }
        }
        let bytes = line_txt.as_bytes();
        let mut i = 0;
        while i < bytes.len() {
            if bytes[i] == b'[' && i > 0 {
                let prev = bytes[i - 1];
                if prev.is_ascii_alphanumeric() || prev == b'_' {
                    let arr = extract_trailing_ident(&line_txt[..i]);
                    if let Some(close_rel) = line_txt[i + 1..].find(']') {
                        let idx_expr = line_txt[i + 1..i + 1 + close_rel].trim();
                        if !arr.is_empty() && !idx_expr.is_empty() && !is_swift_dict_or_key_subscript(idx_expr) {
                            self.obligations_total += 1;
                            let idx_iv = self.eval_interval(idx_expr, env);
                            if let Some(&len) = env.array_lens.get(arr) {
                                if idx_iv.min >= 0 && idx_iv.max < len {
                                    self.obligations_proved_safe += 1;
                                } else if idx_iv.min >= len || idx_iv.max < 0 {
                                    self.emit(
                                        line,
                                        "swift-oob",
                                        "proved-defect",
                                        format!("Index `{idx_expr}` out of bounds for `{arr}` (len {len})"),
                                    );
                                } else {
                                    let assumptions = vec![
                                        VirExpr::Binary(
                                            VirBinaryOp::Ge,
                                            Box::new(VirExpr::Var("idx".to_string())),
                                            Box::new(VirExpr::ConstInt(idx_iv.min as i128, 64)),
                                        ),
                                        VirExpr::Binary(
                                            VirBinaryOp::Le,
                                            Box::new(VirExpr::Var("idx".to_string())),
                                            Box::new(VirExpr::ConstInt(idx_iv.max as i128, 64)),
                                        ),
                                    ];
                                    let viol = VirExpr::Binary(
                                        VirBinaryOp::Or,
                                        Box::new(VirExpr::Binary(
                                            VirBinaryOp::Lt,
                                            Box::new(VirExpr::Var("idx".to_string())),
                                            Box::new(VirExpr::ConstInt(0, 64)),
                                        )),
                                        Box::new(VirExpr::Binary(
                                            VirBinaryOp::Ge,
                                            Box::new(VirExpr::Var("idx".to_string())),
                                            Box::new(VirExpr::ConstInt(len as i128, 64)),
                                        )),
                                    );
                                    match discharge_vir_obligation_bv(
                                        &assumptions,
                                        &viol,
                                        &["idx".to_string()],
                                        64,
                                        true,
                                        500,
                                    ) {
                                        SolverVerdict::Pass => self.obligations_proved_safe += 1,
                                        _ => self.emit(
                                            line,
                                            "swift-oob",
                                            "possible-defect",
                                            format!("Index `{idx_expr}` may be out of bounds for `{arr}` (len {len})"),
                                        ),
                                    }
                                }
                            } else if env.loop_bounds.get(idx_expr).map(|s| s.as_str()) == Some(arr)
                                && idx_iv.min >= 0
                            {
                                self.obligations_proved_safe += 1;
                            } else if idx_iv.min < 0 && idx_iv.max < 0 {
                                self.emit(
                                    line,
                                    "swift-oob",
                                    "proved-defect",
                                    format!("Negative index `{idx_expr}` for `{arr}`"),
                                );
                            } else {
                                self.emit(
                                    line,
                                    "swift-oob",
                                    "possible-defect",
                                    format!("Unverified index `{idx_expr}` into `{arr}`"),
                                );
                            }
                        }
                        i += close_rel + 2;
                        continue;
                    }
                }
            }
            i += 1;
        }
    }

    fn check_overflow(&mut self, line_txt: &str, env: &SwiftEnv, line: usize) {
        if let Some((lhs, rhs)) = line_txt.split_once(" + ") {
            let l_tok = extract_trailing_ident(lhs);
            let r_tok = extract_leading_expr(rhs);
            if let Some(&l_ext) = env.extremes.get(l_tok) {
                if l_ext == i64::MAX {
                    let r_iv = self.eval_interval(r_tok, env);
                    if r_iv.min > 0 {
                        self.obligations_total += 1;
                        self.emit(
                            line,
                            "swift-overflow",
                            "proved-defect",
                            format!("Signed 64-bit integer overflow: `{l_tok}` (Int.max) + `{r_tok}`"),
                        );
                    }
                }
            }
        } else if let Some((lhs, rhs)) = line_txt.split_once(" - ") {
            let l_tok = extract_trailing_ident(lhs);
            let r_tok = extract_leading_expr(rhs);
            if let Some(&l_ext) = env.extremes.get(l_tok) {
                if l_ext == i64::MIN {
                    let r_iv = self.eval_interval(r_tok, env);
                    if r_iv.min > 0 {
                        self.obligations_total += 1;
                        self.emit(
                            line,
                            "swift-overflow",
                            "proved-defect",
                            format!("Signed 64-bit integer underflow: `{l_tok}` (Int.min) - `{r_tok}`"),
                        );
                    }
                }
            }
        }
    }

    fn update_state(&self, stmt: &str, env: &mut SwiftEnv) {
        let s = stmt.trim_end_matches(';').trim();
        if let Some((arr_name, min_len)) = extract_swift_count_assertion(s) {
            let cur = env.array_lens.get(&arr_name).copied().unwrap_or(0);
            if min_len > cur {
                env.array_lens.insert(arr_name, min_len);
            }
            return;
        }
        let decl = s
            .strip_prefix("let ")
            .or_else(|| s.strip_prefix("var "))
            .unwrap_or(s);

        if let Some((lhs_raw, rhs_raw)) = decl.split_once('=') {
            // Avoid `==` or `!=`
            if lhs_raw.ends_with('!') || lhs_raw.ends_with('=') || lhs_raw.ends_with('<') || lhs_raw.ends_with('>') || rhs_raw.starts_with('=') {
                return;
            }
            let var_name = lhs_raw.split(':').next().unwrap_or("").trim().to_string();
            if var_name.is_empty() {
                return;
            }
            let rhs = rhs_raw.trim();
            if rhs == "nil" {
                env.nulls.insert(var_name, NullState::DefinitelyNull);
                return;
            }
            if rhs == "Int.max" {
                env.nulls.insert(var_name.clone(), NullState::NonNull);
                env.extremes.insert(var_name, i64::MAX);
                return;
            }
            if rhs == "Int.min" {
                env.nulls.insert(var_name.clone(), NullState::NonNull);
                env.extremes.insert(var_name, i64::MIN);
                return;
            }
            if rhs.starts_with('[') && rhs.ends_with(']') {
                let inner = rhs[1..rhs.len() - 1].trim();
                let len = if inner.is_empty() {
                    0
                } else {
                    inner.split(',').count() as i64
                };
                env.array_lens.insert(var_name.clone(), len);
                env.nulls.insert(var_name, NullState::NonNull);
                return;
            }
            // Callee summary
            if let Some(lp) = rhs.find('(') {
                let callee = rhs[..lp].trim();
                if let Some(sum) = self.summaries.get(callee) {
                    if sum.can_return_null {
                        env.nulls.insert(var_name.clone(), NullState::Nullable);
                    } else {
                        env.nulls.insert(var_name.clone(), NullState::NonNull);
                    }
                    if sum.can_return_zero {
                        env.intervals.insert(var_name, Interval::exact(0));
                    } else {
                        env.intervals.insert(var_name, Interval::top());
                    }
                    return;
                }
            }
            let iv = self.eval_interval(rhs, env);
            env.intervals.insert(var_name.clone(), iv);
            env.nulls.insert(var_name, NullState::NonNull);
        }
    }

    fn eval_interval(&self, expr: &str, env: &SwiftEnv) -> Interval {
        let e = expr.trim();
        if e == "Int.max" {
            return Interval::exact(IV_MAX);
        }
        if e == "Int.min" {
            return Interval::exact(IV_MIN);
        }
        if let Ok(v) = e.parse::<i64>() {
            return Interval::exact(v.clamp(IV_MIN, IV_MAX));
        }
        if let Some(&iv) = env.intervals.get(e) {
            return iv;
        }
        if let Some((l, r)) = e.split_once(" + ") {
            return self.eval_interval(l, env).add(self.eval_interval(r, env));
        }
        if let Some((l, r)) = e.split_once(" - ") {
            return self.eval_interval(l, env).sub(self.eval_interval(r, env));
        }
        if let Some((l, r)) = e.split_once(" * ") {
            return self.eval_interval(l, env).mul(self.eval_interval(r, env));
        }
        Interval::top()
    }
}

fn apply_swift_for_loop(header: &str, env: &mut SwiftEnv) {
    // e.g. `for i in 0..<arr.count {` or `for i in 0..<5 {`
    let rest = header.strip_prefix("for ").unwrap_or(header);
    let Some((var_part, range_part)) = rest.split_once(" in ") else {
        return;
    };
    let var = var_part.trim().to_string();
    let range = range_part.split('{').next().unwrap_or("").trim();
    if let Some((lo_s, hi_s)) = range.split_once("..<") {
        let lo = lo_s.trim().parse::<i64>().unwrap_or(0);
        let hi_t = hi_s.trim();
        if let Some(arr) = hi_t.strip_suffix(".count") {
            let arr_name = arr.trim().to_string();
            env.loop_bounds.insert(var.clone(), arr_name.clone());
            let max = env.array_lens.get(&arr_name).map(|l| l - 1).unwrap_or(IV_MAX);
            env.intervals.insert(var, Interval { min: lo, max });
        } else if let Ok(hi) = hi_t.parse::<i64>() {
            env.intervals.insert(var, Interval { min: lo, max: hi - 1 });
        } else {
            env.intervals.insert(var, Interval { min: lo, max: IV_MAX });
        }
    }
}

fn apply_swift_if_cond(header: &str, then_env: &mut SwiftEnv, else_env: &mut SwiftEnv) {
    let cond = header
        .strip_prefix("if ")
        .unwrap_or(header)
        .split('{')
        .next()
        .unwrap_or("")
        .trim();
    if let Some(rest) = cond.strip_prefix("let ") {
        if let Some((lhs, rhs)) = rest.split_once('=') {
            let l = lhs.trim();
            let r = rhs.trim();
            then_env.nulls.insert(l.to_string(), NullState::NonNull);
            then_env.nulls.insert(r.to_string(), NullState::NonNull);
        } else {
            then_env.nulls.insert(rest.trim().to_string(), NullState::NonNull);
        }
        return;
    }
    for part in cond.split("&&") {
        let p = part.trim();
        if let Some((lhs, rhs)) = p.split_once("!=") {
            let l = lhs.trim();
            let r = rhs.trim();
            if r == "nil" {
                then_env.nulls.insert(l.to_string(), NullState::NonNull);
                else_env.nulls.insert(l.to_string(), NullState::DefinitelyNull);
            } else if r == "0" {
                then_env.non_zero_vars.insert(l.to_string());
                else_env.intervals.insert(l.to_string(), Interval::exact(0));
            }
        } else if let Some((lhs, rhs)) = p.split_once("==") {
            let l = lhs.trim();
            let r = rhs.trim();
            if r == "nil" {
                then_env.nulls.insert(l.to_string(), NullState::DefinitelyNull);
                else_env.nulls.insert(l.to_string(), NullState::NonNull);
            } else if r == "0" {
                then_env.intervals.insert(l.to_string(), Interval::exact(0));
                else_env.non_zero_vars.insert(l.to_string());
            }
        }
    }
}

fn collect_brace_block(lines: &[(usize, String)], start_idx: usize) -> (Vec<(usize, String)>, usize) {
    let mut body = Vec::new();
    let mut depth = count_braces(&lines[start_idx].1);
    let mut k = start_idx + 1;
    while k < lines.len() && depth > 0 {
        let (ln, ref txt) = lines[k];
        depth += count_braces(txt);
        if depth > 0 {
            body.push((ln, txt.clone()));
        } else if let Some(pos) = txt.rfind('}') {
            let pre = txt[..pos].trim();
            if !pre.is_empty() {
                body.push((ln, pre.to_string()));
            }
        }
        k += 1;
    }
    (body, k)
}

/// Replaces the contents of Swift string literals with spaces so line scanners do not read
/// string text as code. Escape sequences are blanked as well.
fn mask_swift_string_literals(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut in_str = false;
    let mut esc = false;
    for c in s.chars() {
        if in_str {
            if esc {
                esc = false;
                out.push(' ');
            } else if c == '\\' {
                esc = true;
                out.push(' ');
            } else if c == '"' {
                in_str = false;
                out.push('"');
            } else {
                out.push(' ');
            }
            continue;
        }
        if c == '"' {
            in_str = true;
            out.push('"');
            continue;
        }
        out.push(c);
    }
    out
}

/// Value of a Swift numeric literal: `Some(true)`/`Some(false)` for its non-zeroness,
/// `None` when the text is not a plain literal. Underscore separators, hex/binary/octal
/// prefixes and floating point forms are supported.
fn swift_literal_nonzero(text: &str) -> Option<bool> {
    let cleaned: String = text.chars().filter(|c| *c != '_').collect();
    let t = cleaned.trim();
    if t.is_empty() {
        return None;
    }
    let lower = t.to_ascii_lowercase();
    let (digits, radix) = if let Some(rest) = lower.strip_prefix("0x") {
        (rest, 16u32)
    } else if let Some(rest) = lower.strip_prefix("0b") {
        (rest, 2u32)
    } else if let Some(rest) = lower.strip_prefix("0o") {
        (rest, 8u32)
    } else {
        (lower.as_str(), 10u32)
    };
    if !digits.is_empty() && digits.chars().all(|c| c.is_digit(radix)) {
        let value = u128::from_str_radix(digits, radix).ok()?;
        return Some(value != 0);
    }
    if (lower.contains('.') || lower.contains('e'))
        && lower
            .chars()
            .all(|c| c.is_ascii_digit() || matches!(c, '.' | 'e' | '+' | '-'))
    {
        if let Ok(value) = lower.parse::<f64>() {
            return Some(value != 0.0);
        }
    }
    None
}

/// `MemoryLayout<T>.size` / `.stride` / `.alignment` are at least 1 for every type.
fn is_memory_layout_extent(rhs_after_op: &str) -> bool {
    let t = rhs_after_op.trim_start();
    if !t.starts_with("MemoryLayout") {
        return false;
    }
    let head = &t[..t.len().min(120)];
    head.contains(".size") || head.contains(".stride") || head.contains(".alignment")
}

fn extract_trailing_ident(s: &str) -> &str {
    let t = s.trim_end();
    let bytes = t.as_bytes();
    let mut start = bytes.len();
    while start > 0 {
        let b = bytes[start - 1];
        if b.is_ascii_alphanumeric() || b == b'_' {
            start -= 1;
        } else {
            break;
        }
    }
    &t[start..]
}

fn extract_leading_expr(s: &str) -> &str {
    let t = s.trim_start();
    let bytes = t.as_bytes();
    let mut end = 0;
    while end < bytes.len() {
        let b = bytes[end];
        if b.is_ascii_alphanumeric() || b == b'_' || b == b'.' {
            end += 1;
        } else if (b == b'-' || b == b'+')
            && end > 0
            && matches!(bytes[end - 1], b'e' | b'E')
        {
            // exponent sign of a floating point literal (`1e-9`)
            end += 1;
        } else {
            break;
        }
    }
    &t[..end]
}

fn extract_swift_count_assertion(stmt: &str) -> Option<(String, i64)> {
    let s = stmt.trim();
    for pat in ["#expect(", "XCTAssertEqual(", "guard ", "try #require("] {
        if let Some(rest) = s.strip_prefix(pat) {
            let rest = rest.trim().trim_end_matches([')', ' ', '\n', '\r']);
            if let Some(dot_count) = rest.rfind(".count") {
                let ident = rest[..dot_count].rsplit('.').next()?.trim();
                if !ident.is_empty() && ident.chars().all(|c| c.is_ascii_alphanumeric() || c == '_') {
                    let after = rest[dot_count + 6..].trim();
                    let (op_len, add) = if after.starts_with("==") || after.starts_with(">=") {
                        (2, 0)
                    } else if after.starts_with('>') || after.starts_with(',') {
                        (1, if after.starts_with('>') { 1 } else { 0 })
                    } else {
                        continue;
                    };
                    let num_str = after[op_len..].trim();
                    if let Ok(n) = num_str.parse::<i64>() {
                        return Some((ident.to_string(), n + add));
                    }
                }
            }
        }
    }
    if s.starts_with("#expect(!") || s.starts_with("XCTAssertFalse(") || (s.starts_with("guard ") && s.contains(".isEmpty")) {
        let rest = s
            .strip_prefix("#expect(!")
            .or_else(|| s.strip_prefix("XCTAssertFalse("))
            .or_else(|| s.strip_prefix("guard "))
            .unwrap_or(s)
            .trim();
        if let Some(dot_empty) = rest.find(".isEmpty") {
            let ident = rest[..dot_empty].rsplit('.').next()?.trim();
            if !ident.is_empty() && ident.chars().all(|c| c.is_ascii_alphanumeric() || c == '_') {
                return Some((ident.to_string(), 1));
            }
        }
    }
    None
}

fn is_swift_dict_or_key_subscript(idx_expr: &str) -> bool {
    let e = idx_expr.trim();
    if e.contains(':') || e.starts_with('"') || e.starts_with('\'') || e.starts_with('.') || e.ends_with(".self") {
        return true;
    }
    let lower = e.to_lowercase();
    ["key", "name", "id"].iter().any(|kw| lower.contains(kw))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn analyze_src(src: &str) -> LangAudit {
        let funcs = extract_functions(src);
        let mut summaries = SwiftSummaries::default();
        for f in &funcs {
            summaries.insert(f.name.clone(), summarize_function(f));
        }
        let mut a = SwiftAnalyzer {
            file: "test.swift".to_string(),
            obligations_total: 0,
            obligations_proved_safe: 0,
            findings: Vec::new(),
            summaries: &summaries,
        };
        for f in &funcs {
            a.analyze_function(f);
        }
        LangAudit {
            language: "swift".to_string(),
            root: "test.swift".to_string(),
            files_scanned: 1,
            files_unparsed: 0,
            functions_lowered: funcs.len(),
            obligations_total: a.obligations_total,
            obligations_proved_safe: a.obligations_proved_safe,
            findings: a.findings,
            notes: Vec::new(),
        }
    }

    #[test]
    fn test_swift_force_unwrap_and_guards() {
        let safe = analyze_src("func ok(_ x: Int?) -> Int {\n    guard let v = x else {\n        return 0\n    }\n    return x!\n}\n");
        assert!(safe.findings.is_empty(), "expected safe guard, got {:?}", safe.findings);

        let vuln = analyze_src("func bad() -> Int {\n    let x: Int? = nil\n    return x!\n}\n");
        assert!(vuln.findings.iter().any(|f| f.class == "swift-force-unwrap" && f.verdict == "proved-defect"));
    }

    #[test]
    fn test_swift_forced_try_and_cast_are_not_optional_unwraps() {
        // `try!` and `as!` trap on a thrown error / type mismatch, but do not unwrap an
        // Optional, so they are not `swift-force-unwrap` findings.
        let safe = analyze_src(
            "func ok() -> Int {\n    let v = try! load()\n    let n = v as! Int\n    return n\n}\n",
        );
        assert!(
            safe.findings.iter().all(|f| f.class != "swift-force-unwrap"),
            "findings: {:?}",
            safe.findings
        );

        // A real force-unwrap on an Optional parameter stays a finding.
        let vuln = analyze_src("func bad(_ x: Int?) -> Int {\n    return x!\n}\n");
        assert!(
            vuln.findings.iter().any(|f| f.class == "swift-force-unwrap"),
            "findings: {:?}",
            vuln.findings
        );
    }

    #[test]
    fn test_swift_string_and_numeric_divisors() {
        // `/` inside a string is text; numeric literals and MemoryLayout extents are non-zero.
        let safe = analyze_src(
            "func ok(_ a: Int) -> Int {\n    let req = \"POST / HTTP/1.1\"\n    let b = a / 1_000_000_000\n    let c = Double(a) / 2.5\n    let d = a / MemoryLayout<Int>.size\n    let e = Double(a) / 1e-9\n    return b + Int(c) + d + Int(e)\n}\n",
        );
        assert!(safe.findings.is_empty(), "findings: {:?}", safe.findings);

        // A divisor that is an unconstrained parameter, or a literal zero, stays a finding.
        let vuln = analyze_src(
            "func bad(_ a: Int, _ b: Int) -> Int {\n    let c = a / b\n    let d = a / 0\n    return c + d\n}\n",
        );
        let divs: Vec<_> = vuln
            .findings
            .iter()
            .filter(|f| f.class == "swift-div-by-zero")
            .collect();
        assert_eq!(divs.len(), 2, "findings: {:?}", vuln.findings);
        assert!(divs.iter().any(|f| f.verdict == "proved-defect"));
    }

    #[test]
    fn test_swift_div_by_zero() {
        let safe = analyze_src("func ok(_ a: Int, _ b: Int) -> Int {\n    if b != 0 {\n        return a / b\n    }\n    return 0\n}\n");
        assert!(safe.findings.is_empty());

        let vuln = analyze_src("func bad(_ a: Int) -> Int {\n    let d = 0\n    return a / d\n}\n");
        assert!(vuln.findings.iter().any(|f| f.class == "swift-div-by-zero" && f.verdict == "proved-defect"));
    }

    #[test]
    fn test_swift_oob_and_range() {
        let safe = analyze_src("func sum(_ arr: [Int]) -> Int {\n    var s = 0\n    for i in 0..<arr.count {\n        s = s + arr[i]\n    }\n    return s\n}\n");
        assert!(safe.findings.is_empty(), "expected safe range loop, got {:?}", safe.findings);

        let vuln = analyze_src("func bad() -> Int {\n    let arr = [1, 2, 3]\n    return arr[5]\n}\n");
        assert!(vuln.findings.iter().any(|f| f.class == "swift-oob" && f.verdict == "proved-defect"));
    }

    #[test]
    fn test_swift_overflow() {
        let vuln = analyze_src("func bad() -> Int {\n    let x = Int.max\n    return x + 1\n}\n");
        assert!(vuln.findings.iter().any(|f| f.class == "swift-overflow" && f.verdict == "proved-defect"));
    }
}
