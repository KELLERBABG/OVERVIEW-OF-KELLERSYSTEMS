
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
enum NaState {
    DefinitelyNa,
    MaybeNa,
    NonNa,
    Unknown,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Interval {
    min: i64,
    max: i64,
}

impl Interval {
    fn top() -> Self {
        Interval {
            min: IV_MIN,
            max: IV_MAX,
        }
    }

    fn exact(v: i64) -> Self {
        Interval {
            min: v,
            max: v,
        }
    }

    fn contains(&self, v: i64) -> bool {
        v >= self.min && v <= self.max
    }

    fn add(self, rhs: Self) -> Self {
        Interval {
            min: self.min.saturating_add(rhs.min),
            max: self.max.saturating_add(rhs.max),
        }
    }

    fn sub(self, rhs: Self) -> Self {
        Interval {
            min: self.min.saturating_sub(rhs.max),
            max: self.max.saturating_sub(rhs.min),
        }
    }

    fn mul(self, rhs: Self) -> Self {
        let candidates = [
            self.min * rhs.min,
            self.min * rhs.max,
            self.max * rhs.min,
            self.max * rhs.max,
        ];
        let min = candidates.iter().copied().min().unwrap_or(IV_MIN);
        let max = candidates.iter().copied().max().unwrap_or(IV_MAX);
        Interval {
            min: min.clamp(IV_MIN, IV_MAX),
            max: max.clamp(IV_MIN, IV_MAX),
        }
    }
}

#[derive(Debug, Clone, Default)]
struct REnv {
    nas: HashMap<String, NaState>,
    intervals: HashMap<String, Interval>,
    vec_lens: HashMap<String, i64>,
    loop_bounds: HashMap<String, String>,
    non_zero_vars: HashSet<String>,
}

#[derive(Debug, Clone)]
struct RFunction {
    name: String,
    params: Vec<String>,
    body_lines: Vec<(usize, String)>,
}

pub fn audit_path(path: &Path) -> Result<LangAudit, String> {
    let mut audit = LangAudit::new("r", path);
    let files = collect_files(path, &["r", "R"]);

    for f in &files {
        audit.files_scanned += 1;
        let content = match fs::read_to_string(f) {
            Ok(c) => c,
            Err(e) => {
                audit.files_unparsed += 1;
                audit.notes.push(format!("Failed to read {}: {}", f.display(), e));
                continue;
            }
        };

        // R comments are prose, not code: blanking them keeps the line numbering intact
        // while stopping the analysis from reporting divisors that only occur in comments.
        let without_comments = blank_r_comments(&content);
        let functions = extract_functions(&without_comments);

        for func in &functions {
            audit.functions_lowered += 1;
            let mut engine = RAnalyzer {
                file: f.display().to_string(),
                obligations_total: 0,
                obligations_proved_safe: 0,
                findings: Vec::new(),
            };
            engine.analyze_function(func);
            audit.obligations_total += engine.obligations_total;
            audit.obligations_proved_safe += engine.obligations_proved_safe;
            audit.findings.extend(engine.findings);
        }

        if functions.is_empty() {
            audit.files_unparsed += 1;
            audit.notes.push(format!(
                "No R functions found in {}",
                f.display()
            ));
        }
    }

    Ok(audit)
}

/// Blanks comment-only lines and strips inline comments, keeping every line in place so that
/// reported line numbers still match the file.
fn blank_r_comments(src: &str) -> String {
    let mut out = String::with_capacity(src.len());
    for line in src.lines() {
        if line.trim_start().starts_with('#') {
            out.push('\n');
            continue;
        }
        match find_comment_start(line) {
            Some(pos) => out.push_str(&line[..pos]),
            None => out.push_str(line),
        }
        out.push('\n');
    }
    out
}

fn find_comment_start(s: &str) -> Option<usize> {
    let bytes = s.as_bytes();
    let mut in_single = false;
    let mut in_double = false;
    for (i, &b) in bytes.iter().enumerate() {
        if in_single {
            if b == b'\'' {
                in_single = false;
            }
        } else if in_double {
            if b == b'"' {
                in_double = false;
            }
        } else {
            match b {
                b'\'' => in_single = true,
                b'"' => in_double = true,
                b'#' => return Some(i),
                _ => {}
            }
        }
    }
    None
}

fn count_braces(s: &str) -> isize {
    let mut depth = 0;
    let mut in_single = false;
    let mut in_double = false;
    for &b in s.as_bytes() {
        if in_single {
            if b == b'\'' {
                in_single = false;
            }
        } else if in_double {
            if b == b'"' {
                in_double = false;
            }
        } else {
            match b {
                b'\'' => in_single = true,
                b'"' => in_double = true,
                b'{' => depth += 1,
                b'}' => depth -= 1,
                _ => {}
            }
        }
    }
    depth
}

fn extract_functions(src: &str) -> Vec<RFunction> {
    let mut functions = Vec::new();
    let lines: Vec<&str> = src.lines().collect();
    let mut i = 0;
    while i < lines.len() {
        let line = lines[i];
        if let Some(func) = try_parse_function_at(line, &lines, i) {
            let step = func.body_lines.len().max(1);
            functions.push(func);
            i += step;
        } else {
            i += 1;
        }
    }
    functions
}

fn try_parse_function_at(
    line: &str,
    lines: &[&str],
    start_idx: usize,
) -> Option<RFunction> {
    let trimmed = line.trim();
    // Match pattern: name <- function(params) { ... }
    if !trimmed.contains("<-") && !trimmed.contains("=") {
        return None;
    }

    let arrow_pos = trimmed.find("<-").or_else(|| trimmed.find("="))?;
    let name_part = trimmed[..arrow_pos].trim().to_string();
    if name_part.is_empty() || !is_valid_r_name(&name_part) {
        return None;
    }

    let rest = &trimmed[arrow_pos + "<-".len()..];
    let rest = rest.trim();
    if !rest.starts_with("function") {
        return None;
    }

    let after_fn = &rest["function".len()..].trim_start();
    let paren_start = after_fn.find('(')?;
    let paren_end = find_matching_paren(after_fn, paren_start)?;
    let params_str = &after_fn[paren_start + 1..paren_end];
    let params: Vec<String> = params_str
        .split(',')
        .map(|p| p.trim().to_string())
        .filter(|p| !p.is_empty())
        .collect();

    let after_params = &after_fn[paren_end + 1..].trim_start();
    if !after_params.starts_with('{') {
        return None;
    }

    // Collect body lines starting from the opening brace
    let mut body_lines: Vec<(usize, String)> = Vec::new();
    let mut depth = 0;
    let mut j = start_idx;
    let mut found_open = false;

    while j < lines.len() {
        let cur = lines[j];
        if !found_open {
            // This is the line with the opening brace
            let brace_pos = cur.find('{');
            if let Some(bp) = brace_pos {
                found_open = true;
                depth += 1;
                let after_brace = &cur[bp + 1..];
                let close_pos = find_matching_close(after_brace);
                if let Some(cp) = close_pos {
                    // Single-line function: body is on the same line
                    let body_content = after_brace[..cp].trim().to_string();
                    if !body_content.is_empty() {
                        body_lines.push((j, body_content));
                    }
                    depth -= 1;
                    j += 1;
                    break;
                } else {
                    let first_part = after_brace.trim().to_string();
                    if !first_part.is_empty() { body_lines.push((j + 1, first_part)); }
                }
            }
        } else {
            depth += count_braces(cur);
            if depth <= 0 {
                if let Some(pos) = cur.rfind('}') { let pre = cur[..pos].trim().to_string(); if !pre.is_empty() { body_lines.push((j + 1, pre)); } }
                j += 1; break;
            }
            body_lines.push((j + 1, cur.trim().to_string()));
        }
        j += 1;
    }
    Some(RFunction { name: name_part, params, body_lines })
}
pub struct RAnalyzer {
    file: String,
    obligations_total: usize,
    obligations_proved_safe: usize,
    findings: Vec<Finding>,
}

impl RAnalyzer {
    pub fn new(file: String) -> Self {
        RAnalyzer {
            file,
            obligations_total: 0,
            obligations_proved_safe: 0,
            findings: Vec::new(),
        }
    }

    pub fn emit(&mut self, line: usize, class: &str, verdict: &str, message: String) {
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

    pub fn analyze_function(&mut self, func: &RFunction) {
        let mut env = REnv::default();
        for p in &func.params {
            env.nas.insert(p.clone(), NaState::Unknown);
            env.intervals.insert(p.clone(), Interval::top());
        }
        self.analyze_block(&func.body_lines, env);
    }

    pub fn analyze_block(&mut self, lines: &[(usize, String)], mut env: REnv) {
        let mut i = 0;
        while i < lines.len() {
            let (ln, t) = &lines[i];
            let trimmed = t.trim();

            if trimmed.starts_with("for ") || trimmed.starts_with("for(") {
                if let Some(paren_content) = extract_for_paren(trimmed) {
                    apply_r_for_loop(&paren_content, &mut env);
                }
                if trimmed.contains('{') {
                    let (block_lines, next_i) = collect_brace_block(lines, i);
                    self.analyze_block(&block_lines, env.clone());
                    i = next_i.max(i + 1);
                    continue;
                }
                i += 1;
                continue;
            } else if (trimmed.starts_with("if ") || trimmed.starts_with("if(")) && trimmed.contains('{') {
                let mut then_env = env.clone();
                let mut else_env = env.clone();
                if let Some(cond) = extract_if_paren(trimmed) {
                    apply_r_cond(&cond, &mut then_env, &mut else_env);
                }
                let (then_lines, after_then) = collect_brace_block(lines, i);
                self.analyze_block(&then_lines, then_env);

                let closing_line = if after_then > 0 && after_then <= lines.len() {
                    lines[after_then - 1].1.trim()
                } else {
                    ""
                };
                if closing_line.contains("else") && closing_line.contains('{') {
                    let (else_lines, after_else) = collect_brace_block(lines, after_then - 1);
                    self.analyze_block(&else_lines, else_env);
                    i = after_else.max(after_then);
                } else if after_then < lines.len() && lines[after_then].1.trim().starts_with("else") {
                    let (else_lines, after_else) = collect_brace_block(lines, after_then);
                    self.analyze_block(&else_lines, else_env);
                    i = after_else.max(after_then + 1);
                } else {
                    i = after_then.max(i + 1);
                }
                continue;
            }

            self.check_na_propagation(t, &env, *ln);
            self.check_div_by_zero(t, &env, *ln);
            self.check_oob(t, &env, *ln);
            self.update_state(t, &mut env);
            i += 1;
        }
    }

    pub fn update_state(&self, stmt: &str, env: &mut REnv) {
        let trimmed = stmt.trim();

        // Handle assignment with <- or =
        if let Some((lhs, rhs)) = split_assignment(trimmed) {
            let lhs = lhs.trim().to_string();
            let rhs = rhs.trim().to_string();

            // Check for NA
            if rhs == "NA" || rhs == "NA_integer_" || rhs == "NA_real_" || rhs == "NA_character_" {
                env.nas.insert(lhs.clone(), NaState::DefinitelyNa);
                env.intervals.insert(lhs.clone(), Interval::top());
                return;
            }

            // Check for c(...) call
            if let Some(args) = extract_c_call(&rhs) {
                let mut len: i64 = 0;
                for arg in &args {
                    let arg_trimmed = arg.trim();
                    if parse_integer(arg_trimmed).is_some() {
                        len += 1;
                    } else if let Some(v) = arg_trimmed.strip_prefix("length(").and_then(|s| s.strip_suffix(')').and_then(|s2| parse_integer(s2.trim()))) {
                        len += v;
                    } else {
                        // Assume at least one element for non-numeric
                        len += 1;
                    }
                }
                env.vec_lens.insert(lhs.clone(), len);
                env.nas.insert(lhs.clone(), NaState::NonNa);
                env.intervals.insert(lhs.clone(), Interval::exact(len));
                return;
            }

            // Check for is.na() call
            if rhs.starts_with("is.na(") {
                // The argument is only used to decide that the result is Unknown; its value is
                // not inspected here (an `is.na(x)` test never makes `x` non-NA).
                env.nas.insert(lhs.clone(), NaState::Unknown);
                return;
            }

            // Evaluate interval for the RHS
            let interval = self.eval_interval(&rhs, env);
            env.intervals.insert(lhs.clone(), interval);

            // Determine NA state
            if rhs == "NA" || rhs == "NA_integer_" || rhs == "NA_real_" || rhs == "NA_character_" {
                env.nas.insert(lhs.clone(), NaState::DefinitelyNa);
            } else if rhs.starts_with("is.na(") {
                env.nas.insert(lhs.clone(), NaState::Unknown);
            } else {
                // Check if RHS could be NA
                let could_be_na = could_be_na(&rhs, env);
                match could_be_na {
                    true => {
                        env.nas.insert(lhs.clone(), NaState::MaybeNa);
                    }
                    false => {
                        env.nas.insert(lhs.clone(), NaState::NonNa);
                    }
                }
            }

            // Track non-zero variables
            if let Some(n) = parse_integer(&rhs) {
                if n != 0 {
                    env.non_zero_vars.insert(lhs.clone());
                }
            }
        }
    }

    pub fn eval_interval(&self, expr: &str, env: &REnv) -> Interval {
        let trimmed = expr.trim();

        // Check for a simple integer literal
        if let Some(n) = parse_integer(trimmed) {
            return Interval::exact(n);
        }

        // Check for a variable reference
        if let Some(interval) = env.intervals.get(trimmed) {
            return interval.clone();
        }

        // Check for arithmetic expressions
        if let Some((left, op, right)) = split_arithmetic(trimmed) {
            let left_interval = self.eval_interval(left, env);
            let right_interval = self.eval_interval(right, env);
            match op {
                '+' => return left_interval.add(right_interval),
                '-' => return left_interval.sub(right_interval),
                '*' => return left_interval.mul(right_interval),
                _ => {}
            }
        }

        // Check for length() call
        if let Some(inner) = trimmed.strip_prefix("length(").and_then(|s| s.strip_suffix(')').and_then(|s2| Some(s2.trim()))) {
            if let Some(len) = env.vec_lens.get(inner) {
                return Interval::exact(*len);
            }
        }

        // Check for nrow() or ncol() calls
        if trimmed.starts_with("nrow(") || trimmed.starts_with("ncol(") {
            return Interval::top();
        }

        // Default: top interval
        Interval::top()
    }

}
impl RAnalyzer {
    fn check_na_propagation(&mut self, t: &str, env: &REnv, line: usize) {
        if !t.contains(" + ") && !t.contains(" - ") && !t.contains(" * ") && !t.contains(" / ") {
            return;
        }
        // Only the right-hand side reads values: paying `d[idx] <- ...` back as an NA
        // propagation of `d` would flag the assignment target, which is never read here.
        let read_part = match t.split_once("<-") {
            Some((_lhs, rhs)) => rhs,
            None => t,
        };
        for (var, state) in &env.nas {
            // `diff(all_breaks) / 2` reads `all_breaks` as a call argument and `df$xmax` as a
            // field: neither is an arithmetic operand of this expression, so neither propagates
            // NA here. Only a variable used directly in the arithmetic counts.
            if !r_is_arithmetic_operand(read_part, var) {
                continue;
            }
            if *state == NaState::DefinitelyNa {
                self.emit(
                    line,
                    "r-na-propagation",
                    "proved-defect",
                    format!("variable `{}` is definitely NA and may propagate through arithmetic", var),
                );
            } else if *state == NaState::MaybeNa {
                self.emit(
                    line,
                    "r-na-propagation",
                    "possible-defect",
                    format!("variable `{}` may be NA and could propagate through arithmetic", var),
                );
            } else if *state == NaState::NonNa {
                self.obligations_total += 1;
                self.obligations_proved_safe += 1;
            }
        }
    }

    fn check_div_by_zero(&mut self, t: &str, env: &REnv, line: usize) {
        let stripped = strip_r_strings(t);
        let t = stripped.as_str();
        if !t.contains('/') && !t.contains("%%") {
            return;
        }
        // Extract the divisor expression (the part after / or %% that is a simple identifier)
        let divisor = if let Some(pos) = t.find('/') {
            &t[pos + 1..].trim()
        } else if let Some(pos) = t.find("%%") {
            &t[pos + 2..].trim()
        } else {
            return;
        };

        // Classify what is being divided by. A call result (`x / diff(y)`), a field access
        // (`x / params$ncol`), an index or any other expression is something the model has no
        // evidence about: naming its first word ("division by potentially zero value `diff`") would
        // invent both the name and the claim, so those create no obligation at all.
        let divisor_ident = match classify_r_divisor(divisor) {
            Some(RDivisor::Num(tok)) => tok,
            Some(RDivisor::Name(name)) => name,
            None => return,
        };

        // A numeric literal divisor is decidable syntactically: `x / 2` can never divide by
        // zero, `x / 0` always does (R yields Inf/NaN). Handing the lexeme to the solver as a
        // free variable would claim that `2` could be zero.
        if let Some(value) = r_numeric_literal_value(divisor_ident) {
            // `divisor_ident` is the complete numeric lexeme (`0.4`, `1e3`, `2L`), not its first
            // digits: `self$inner_radius / 0.4` is a division by 0.4, never by literal zero.
            if value != 0.0 {
                self.obligations_total += 1;
                self.obligations_proved_safe += 1;
            } else {
                self.emit(
                    line,
                    "r-div-by-zero",
                    "proved-defect",
                    format!("division by literal zero `{}`", divisor_ident),
                );
            }
            return;
        }

        // Check if divisor is in non_zero_vars
        if env.non_zero_vars.contains(divisor_ident) {
            self.obligations_total += 1;
            self.obligations_proved_safe += 1;
            return;
        }

        // Check interval: if divisor's interval excludes zero, it's safe
        if let Some(interval) = env.intervals.get(divisor_ident) {
            if !interval.contains(0) {
                self.obligations_total += 1;
                self.obligations_proved_safe += 1;
                return;
            }
        }

        // Try BV discharge: assume divisor != 0, check if violation (divisor == 0) is reachable
        let divisor_var = VirExpr::Var(divisor_ident.to_string());
        let zero_const = VirExpr::ConstInt(0, 32);
        let eq_zero = VirExpr::Binary(VirBinaryOp::Eq, Box::new(divisor_var.clone()), Box::new(zero_const));

        // Assumptions: none (we're checking if divisor can be zero)
        let assumptions: Vec<VirExpr> = vec![];
        let bv_vars = vec![divisor_ident.to_string()];
        let verdict = discharge_vir_obligation_bv(
            &assumptions,
            &eq_zero,
            &bv_vars,
            32,
            true,
            1000,
        );

        match verdict {
            SolverVerdict::Pass => {
                self.obligations_total += 1;
                self.obligations_proved_safe += 1;
            }
            _ => {
                self.emit(
                    line,
                    "r-div-by-zero",
                    "proved-defect",
                    format!("division by potentially zero value `{}`", divisor_ident),
                );
            }
        }
    }

    fn check_oob(&mut self, t: &str, env: &REnv, line: usize) {
        // Look for pattern: identifier[expression]
        let bracket_pos = match t.find('[') {
            Some(pos) => pos,
            None => return,
        };

        let vec_name = extract_trailing_ident(&t[..bracket_pos]);
        if vec_name.is_empty() || !vec_name.chars().all(|c| c.is_ascii_alphanumeric() || c == '_') {
            return;
        }

        // Extract the index expression between [ and ]
        let rest = &t[bracket_pos + 1..];
        let close_bracket = match rest.find(']') {
            Some(pos) => pos,
            None => return,
        };
        let idx_expr = rest[..close_bracket].trim();

        // Check if index is a simple identifier
        let idx_ident = extract_trailing_ident(idx_expr);
        if idx_ident.is_empty() || !idx_ident.chars().all(|c| c.is_ascii_alphanumeric() || c == '_') {
            return;
        }

        // Check against vec_lens
        if let Some(&len) = env.vec_lens.get(vec_name) {
            // R is 1-based: valid range is 1..=len
            let interval = self.eval_interval(idx_expr, env);
            if interval.min >= 1 && interval.max <= len {
                self.obligations_total += 1;
                self.obligations_proved_safe += 1;
                return;
            }
            if interval.min > len || interval.max < 1 {
                self.emit(
                    line,
                    "r-oob",
                    "proved-defect",
                    format!("1-based index `{idx_expr}` out of bounds for `{vec_name}` (length {len})"),
                );
                return;
            }

            // Try BV discharge: check if idx < 1 or idx > len is possible
            let idx_var = VirExpr::Var(idx_ident.to_string());
            let one_const = VirExpr::ConstInt(1, 32);
            let len_const = VirExpr::ConstInt(len as i128, 32);

            // violation: idx < 1 OR idx > len
            let lt_one = VirExpr::Binary(VirBinaryOp::Lt, Box::new(idx_var.clone()), Box::new(one_const));
            let gt_len = VirExpr::Binary(VirBinaryOp::Gt, Box::new(idx_var.clone()), Box::new(len_const));
            let violation = VirExpr::Binary(VirBinaryOp::Or, Box::new(lt_one), Box::new(gt_len));

            let assumptions: Vec<VirExpr> = vec![];
            let bv_vars = vec![idx_ident.to_string()];
            let verdict = discharge_vir_obligation_bv(
                &assumptions,
                &violation,
                &bv_vars,
                32,
                true,
                1000,
            );

            match verdict {
                SolverVerdict::Pass => {
                    self.obligations_total += 1;
                    self.obligations_proved_safe += 1;
                }
                _ => {
                    self.emit(
                        line,
                        "r-oob",
                        "proved-defect",
                        format!(
                            "index `{}` may be out of bounds for vector `{}` (length {}); R uses 1-based indexing",
                            idx_ident, vec_name, len
                        ),
                    );
                }
            }
        } else if let Some(bound_var) = env.loop_bounds.get(idx_ident) {
            // Loop bound from seq_along / 1:n guarantees idx >= 1
            let idx_var = VirExpr::Var(idx_ident.to_string());
            let one_const = VirExpr::ConstInt(1, 32);
            let lt_one = VirExpr::Binary(VirBinaryOp::Lt, Box::new(idx_var.clone()), Box::new(one_const.clone()));

            let assumptions: Vec<VirExpr> = vec![VirExpr::Binary(
                VirBinaryOp::Ge,
                Box::new(idx_var),
                Box::new(one_const),
            )];
            let bv_vars = vec![idx_ident.to_string()];
            let verdict = discharge_vir_obligation_bv(
                &assumptions,
                &lt_one,
                &bv_vars,
                32,
                true,
                1000,
            );

            match verdict {
                SolverVerdict::Pass => {
                    self.obligations_total += 1;
                    self.obligations_proved_safe += 1;
                }
                _ => {
                    self.emit(
                        line,
                        "r-oob",
                        "proved-defect",
                        format!(
                            "loop index `{}` may be less than 1 (R uses 1-based indexing); bound variable: `{}`",
                            idx_ident, bound_var
                        ),
                    );
                }
            }
        }
    }
}

fn strip_r_strings(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let bytes = s.as_bytes();
    let mut i = 0;
    let mut in_sq = false;
    let mut in_dq = false;
    let mut esc = false;
    while i < bytes.len() {
        let b = bytes[i];
        if esc {
            esc = false;
            out.push(' ');
            i += 1;
            continue;
        }
        if (in_sq || in_dq) && b == b'\\' {
            esc = true;
            out.push(' ');
            i += 1;
            continue;
        }
        if in_sq {
            if b == b'\'' { in_sq = false; }
            out.push(' ');
            i += 1;
            continue;
        }
        if in_dq {
            if b == b'"' { in_dq = false; }
            out.push(' ');
            i += 1;
            continue;
        }
        if b == b'\'' { in_sq = true; out.push(' '); }
        else if b == b'"' { in_dq = true; out.push(' '); }
        else { out.push(b as char); }
        i += 1;
    }
    out
}

fn extract_trailing_ident(s: &str) -> &str {
    let s = s.trim();
    let start = s.find(|c: char| c.is_ascii_alphanumeric() || c == '_').unwrap_or(0);
    let end = s.len();
    &s[start..end]
}

fn extract_leading_expr(s: &str) -> &str {
    let s = s.trim();
    let end = s.find(|c: char| !c.is_ascii_alphanumeric() && c != '_').unwrap_or(s.len());
    &s[..end]
}

enum RDivisor<'a> {
    Num(&'a str),
    Name(&'a str),
}

/// Splits the divisor lexeme into "complete numeric literal" and "plain variable name". Anything
/// else (call, field access, index, parenthesised expression) yields `None`.
fn classify_r_divisor(s: &str) -> Option<RDivisor<'_>> {
    let s = s.trim_start();
    let first = s.chars().next()?;
    let numeric_start = first.is_ascii_digit()
        || (first == '.'
            && s.chars()
                .nth(1)
                .is_some_and(|c| c.is_ascii_digit()));
    if numeric_start {
        // Longest prefix that is a well-formed R numeric literal (`0.4`, `1e-3`, `2L`, `0x1f`).
        // The whole lexeme comes first: for `0.4` the truncated prefix `0.` also parses (Rust
        // accepts a trailing dot), and taking it would report a division by literal zero.
        let mut ends: Vec<usize> = s.char_indices().map(|(i, _)| i).collect();
        ends.push(s.len());
        for &i in ends.iter().rev() {
            if i == 0 {
                continue;
            }
            let cand = &s[..i];
            if r_numeric_literal_value(cand).is_some() {
                return Some(RDivisor::Num(cand));
            }
        }
        return None;
    }
    let name = extract_leading_expr(s);
    if name.is_empty() || !name.chars().all(|c| c.is_ascii_alphanumeric() || c == '_') {
        return None;
    }
    let rest = &s[name.len()..];
    match rest.chars().next() {
        // `name(`, `name$f`, `name[[i]]`, `pkg::fn`, `obj.method`
        Some('(' | '$' | '@' | '[' | ':' | '.') => None,
        _ => Some(RDivisor::Name(name)),
    }
}

/// True when `var` is used as a direct arithmetic operand of `expr`: not as a call argument, not
/// as the object of a field selector (`var$f`, `var@f`) and not as a function name (`var(`).
fn r_is_arithmetic_operand(expr: &str, var: &str) -> bool {
    if var.is_empty() {
        return false;
    }
    let bytes = expr.as_bytes();
    let mut masked = bytes.to_vec();
    // Mask the argument lists of calls: `diff(x)` must not count as a read of `x`.
    let mut i = 0usize;
    while i < bytes.len() {
        if bytes[i] == b'(' && i > 0 && (bytes[i - 1].is_ascii_alphanumeric() || bytes[i - 1] == b'_')
        {
            let mut depth = 1i32;
            let mut j = i + 1;
            while j < bytes.len() && depth > 0 {
                match bytes[j] {
                    b'(' => depth += 1,
                    b')' => depth -= 1,
                    _ => {}
                }
                j += 1;
            }
            for slot in masked.iter_mut().take(j).skip(i) {
                *slot = b' ';
            }
            i = j;
            continue;
        }
        i += 1;
    }
    let masked = String::from_utf8_lossy(&masked).to_string();
    let var_len = var.len();
    let mut from = 0usize;
    while let Some(pos) = masked[from..].find(var) {
        let start = from + pos;
        let end = start + var_len;
        let before_ok = start == 0 || !is_word_byte(masked.as_bytes()[start - 1]);
        let after_ok = match masked.as_bytes().get(end).copied() {
            None => true,
            Some(b) => !is_word_byte(b) && b != b'$' && b != b'@' && b != b'(',
        };
        if before_ok && after_ok {
            return true;
        }
        from = end;
    }
    false
}

fn is_word_byte(b: u8) -> bool {
    b.is_ascii_alphanumeric() || b == b'_' || b == b'.'
}

fn is_valid_r_name(s: &str) -> bool {
    !s.is_empty() && s.chars().all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '.')
}

fn find_matching_paren(s: &str, open_idx: usize) -> Option<usize> {
    let mut depth = 0isize;
    for (i, b) in s[open_idx..].bytes().enumerate() {
        match b {
            b'(' => depth += 1,
            b')' => {
                depth -= 1;
                if depth == 0 {
                    return Some(open_idx + i);
                }
            }
            _ => {}
        }
    }
    None
}

fn find_matching_close(s: &str) -> Option<usize> {
    let mut depth = 1isize;
    for (i, b) in s.bytes().enumerate() {
        match b {
            b'{' => depth += 1,
            b'}' => {
                depth -= 1;
                if depth == 0 {
                    return Some(i);
                }
            }
            _ => {}
        }
    }
    None
}

fn extract_if_paren(t: &str) -> Option<String> {
    let lp = t.find('(')?;
    let rp = find_matching_paren(t, lp)?;
    Some(t[lp + 1..rp].to_string())
}

fn extract_for_paren(t: &str) -> Option<String> {
    extract_if_paren(t)
}

fn collect_brace_block(lines: &[(usize, String)], start_idx: usize) -> (Vec<(usize, String)>, usize) {
    let mut body = Vec::new();
    let mut depth = count_braces(&lines[start_idx].1);
    if start_idx > 0 && lines[start_idx].1.trim().starts_with('}') {
        // `} else {` starts with closing the previous block and opening this one
        depth = 1;
    }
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

fn apply_r_for_loop(header: &str, env: &mut REnv) {
    let Some((var_p, range_p)) = header.split_once(" in ") else {
        return;
    };
    let var = var_p.trim().to_string();
    let range = range_p.trim();
    if let Some(arr) = range.strip_prefix("seq_along(").and_then(|s| s.strip_suffix(')')) {
        let arr_name = arr.trim().to_string();
        env.loop_bounds.insert(var.clone(), arr_name.clone());
        let max = env.vec_lens.get(&arr_name).copied().unwrap_or(IV_MAX);
        env.intervals.insert(var, Interval { min: 1, max });
    } else if let Some((lo_s, hi_s)) = range.split_once(':') {
        let lo = lo_s.trim().parse::<i64>().unwrap_or(1);
        let hi_t = hi_s.trim();
        if let Some(arr) = hi_t.strip_prefix("length(").and_then(|s| s.strip_suffix(')')) {
            let arr_name = arr.trim().to_string();
            env.loop_bounds.insert(var.clone(), arr_name.clone());
            let max = env.vec_lens.get(&arr_name).copied().unwrap_or(IV_MAX);
            env.intervals.insert(var, Interval { min: lo, max });
        } else if let Ok(hi) = hi_t.parse::<i64>() {
            env.intervals.insert(var, Interval { min: lo, max: hi });
        }
    }
}

fn apply_r_cond(cond: &str, then_env: &mut REnv, else_env: &mut REnv) {
    for part in cond.split("&&") {
        let p = part.trim();
        if let Some(v) = p.strip_prefix("!is.na(").and_then(|s| s.strip_suffix(')')) {
            let var = v.trim().to_string();
            then_env.nas.insert(var.clone(), NaState::NonNa);
            else_env.nas.insert(var, NaState::DefinitelyNa);
        } else if let Some(v) = p.strip_prefix("is.na(").and_then(|s| s.strip_suffix(')')) {
            let var = v.trim().to_string();
            then_env.nas.insert(var.clone(), NaState::DefinitelyNa);
            else_env.nas.insert(var, NaState::NonNa);
        } else if let Some((lhs, rhs)) = p.split_once("!=") {
            if rhs.trim() == "0" {
                then_env.non_zero_vars.insert(lhs.trim().to_string());
                else_env.intervals.insert(lhs.trim().to_string(), Interval::exact(0));
            }
        } else if let Some((lhs, rhs)) = p.split_once("==") {
            if rhs.trim() == "0" {
                then_env.intervals.insert(lhs.trim().to_string(), Interval::exact(0));
                else_env.non_zero_vars.insert(lhs.trim().to_string());
            }
        }
    }
}

fn split_assignment(s: &str) -> Option<(String, String)> {
    if let Some((l, r)) = s.split_once("<-") {
        return Some((l.trim().to_string(), r.trim().to_string()));
    }
    if let Some((l, r)) = s.split_once('=') {
        if !l.ends_with('!') && !l.ends_with('=') && !l.ends_with('<') && !l.ends_with('>') && !r.starts_with('=') {
            return Some((l.trim().to_string(), r.trim().to_string()));
        }
    }
    None
}

fn extract_c_call(s: &str) -> Option<Vec<String>> {
    let inner = s.trim().strip_prefix("c(")?.strip_suffix(')')?;
    if inner.trim().is_empty() {
        return Some(Vec::new());
    }
    Some(inner.split(',').map(|x| x.trim().to_string()).collect())
}

fn parse_integer(s: &str) -> Option<i64> {
    s.trim().strip_suffix('L').unwrap_or(s.trim()).parse::<i64>().ok()
}

fn could_be_na(rhs: &str, env: &REnv) -> bool {
    if rhs.contains("NA") {
        return true;
    }
    for (k, st) in &env.nas {
        if rhs.contains(k.as_str()) && matches!(st, NaState::DefinitelyNa | NaState::MaybeNa) {
            return true;
        }
    }
    false
}

fn split_arithmetic(s: &str) -> Option<(&str, char, &str)> {
    for (pat, ch) in [(" + ", '+'), (" - ", '-'), (" * ", '*'), (" / ", '/')] {
        if let Some((l, r)) = s.split_once(pat) {
            return Some((l.trim(), ch, r.trim()));
        }
    }
    None
}

/// Value of an R numeric literal (`2`, `2.5`, `.5`, `1e3`, `2L`, `0x1f`), `None` otherwise.
fn r_numeric_literal_value(tok: &str) -> Option<f64> {
    if tok.is_empty() {
        return None;
    }
    let body = tok.strip_suffix('L').unwrap_or(tok);
    if let Some(hex) = body.strip_prefix("0x").or_else(|| body.strip_prefix("0X")) {
        return i64::from_str_radix(hex, 16).ok().map(|v| v as f64);
    }
    if !body
        .chars()
        .next()
        .is_some_and(|c| c.is_ascii_digit() || c == '.')
    {
        return None;
    }
    if !body
        .chars()
        .all(|c| c.is_ascii_digit() || matches!(c, '.' | 'e' | 'E' | '+' | '-'))
    {
        return None;
    }
    body.parse::<f64>().ok()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::{HashMap, HashSet};

    fn make_analyzer() -> RAnalyzer {
        RAnalyzer {
            file: "test.R".to_string(),
            obligations_total: 0,
            obligations_proved_safe: 0,
            findings: Vec::new(),
        }
    }

    #[test]
    fn test_na_only_propagates_from_arithmetic_operands() {
        let mut env = REnv::default();
        env.nas.insert("all_breaks".to_string(), NaState::MaybeNa);
        env.nas.insert("key".to_string(), NaState::MaybeNa);

        // `all_breaks` is only read as an argument of `diff()`: not an operand here ...
        let mut call_arg = make_analyzer();
        call_arg.check_na_propagation("bin_at <- diff(all_breaks) / 2", &env, 4);
        assert!(call_arg.findings.is_empty(), "findings: {:?}", call_arg.findings);

        // ... `key` only as the object of `key$y` inside `unit(...)` ...
        let mut field = make_analyzer();
        field.check_na_propagation("y = unit(key$y, \"npc\") + yoffset", &env, 5);
        assert!(field.findings.is_empty(), "findings: {:?}", field.findings);

        // ... while a direct operand is still reported (counter-probe).
        let mut operand = make_analyzer();
        operand.check_na_propagation("z <- all_breaks + 1", &env, 6);
        assert_eq!(operand.findings.len(), 1, "findings: {:?}", operand.findings);
        assert_eq!(operand.findings[0].class, "r-na-propagation");
    }

    #[test]
    fn test_comments_are_not_analysed_as_code() {
        let src = "f <- function(x, y) {\r\n  # divide x / half here\r\n  x / y # trailing x / whole\r\n}\r\n";
        let blanked = blank_r_comments(src);
        let funcs = extract_functions(&blanked);
        assert_eq!(funcs.len(), 1, "functions: {:?}", funcs.len());
        let body: Vec<&str> = funcs[0].body_lines.iter().map(|(_, l)| l.as_str()).collect();
        // Counter-probe: the code line survives ...
        assert!(body.iter().any(|l| l.contains("x / y")), "body: {:?}", body);
        // ... while neither the comment-only line nor the trailing comment reach the analysis.
        assert!(
            body.iter().all(|l| !l.contains("half") && !l.contains("whole")),
            "body: {:?}",
            body
        );
    }

    #[test]
    fn test_na_assignment_target_is_not_a_read() {
        let mut env = REnv::default();
        env.nas.insert("alpha".to_string(), NaState::DefinitelyNa);

        let mut target_only = make_analyzer();
        target_only
            .check_na_propagation("alpha[idx] <- r1[idx] * (t2[idx] - t1[idx])", &env, 3);
        assert!(
            target_only.findings.is_empty(),
            "findings: {:?}",
            target_only.findings
        );

        // Counter-probe: reading the same variable on the right-hand side stays a defect ...
        let mut read = make_analyzer();
        read.check_na_propagation("out <- alpha - 1", &env, 4);
        assert_eq!(read.findings.len(), 1, "findings: {:?}", read.findings);
        assert_eq!(read.findings[0].verdict, "proved-defect");

        // ... and so does a self-assignment (`d <- d + 1`).
        let mut self_assign = make_analyzer();
        self_assign.check_na_propagation("alpha <- alpha + 1", &env, 5);
        assert_eq!(
            self_assign.findings.len(),
            1,
            "findings: {:?}",
            self_assign.findings
        );
    }

    #[test]
    fn test_r_na_propagation() {
        // Test safe case: NonNa variable
        let mut env = REnv {
            nas: HashMap::from([("x".to_string(), NaState::NonNa)]),
            intervals: HashMap::new(),
            vec_lens: HashMap::new(),
            loop_bounds: HashMap::new(),
            non_zero_vars: HashSet::new(),
        };

        let mut analyzer = make_analyzer();
        analyzer.check_na_propagation("x + y", &env, 1);
        assert_eq!(analyzer.obligations_proved_safe, 1);
        assert!(analyzer.findings.is_empty());

        // Test vulnerable case: DefinitelyNa variable
        let mut env2 = REnv {
            nas: HashMap::from([("x".to_string(), NaState::DefinitelyNa)]),
            intervals: HashMap::new(),
            vec_lens: HashMap::new(),
            loop_bounds: HashMap::new(),
            non_zero_vars: HashSet::new(),
        };

        let mut analyzer2 = make_analyzer();
        analyzer2.check_na_propagation("x + y", &env2, 1);
        assert_eq!(analyzer2.findings.len(), 1);
        assert_eq!(analyzer2.findings[0].class, "r-na-propagation");
        assert_eq!(analyzer2.findings[0].verdict, "proved-defect");
    }

    #[test]
    fn test_r_literal_divisor_is_decided() {
        let env = REnv::default();
        let mut ok = make_analyzer();
        // Non-zero literals can never divide by zero, however they are spelled.
        for src in ["(x - y) / 2", "x / 180", "v / 2.5", "t / 1e3", "n / 0x10", "k / 2L"] {
            ok.check_div_by_zero(src, &env, 1);
        }
        assert!(ok.findings.is_empty(), "findings: {:?}", ok.findings);
        assert_eq!(ok.obligations_proved_safe, 6);

        // The whole numeric lexeme is read, not its first digits: `0.4` is not literal zero.
        let mut decimals = make_analyzer();
        for src in ["r / 0.4", "s / .5", "t / 1e-3"] {
            decimals.check_div_by_zero(src, &env, 2);
        }
        assert!(decimals.findings.is_empty(), "findings: {:?}", decimals.findings);
        assert_eq!(decimals.obligations_proved_safe, 3);

        // A call result, a field access or an index is not a variable with a known value: naming
        // its first word would invent both the name and the claim, so nothing is reported.
        let mut not_a_variable = make_analyzer();
        for src in [
            "x / diff(y)",
            "params$nrow %||% ceiling(n_breaks / params$ncol)",
            "v / sum(w)",
            "df$w / n[1]",
        ] {
            not_a_variable.check_div_by_zero(src, &env, 3);
        }
        assert!(
            not_a_variable.findings.is_empty(),
            "findings: {:?}",
            not_a_variable.findings
        );

        // Counter-probe: a literal zero divisor stays a proved defect ...
        let mut zero = make_analyzer();
        zero.check_div_by_zero("x / 0", &env, 7);
        assert_eq!(zero.findings.len(), 1, "findings: {:?}", zero.findings);
        assert_eq!(zero.findings[0].class, "r-div-by-zero");
        assert_eq!(zero.findings[0].verdict, "proved-defect");

        // ... and an unknown variable divisor is still not proven safe.
        let mut unknown = make_analyzer();
        unknown.check_div_by_zero("x / total", &env, 9);
        assert!(
            unknown.findings.iter().any(|f| f.message.contains("total")),
            "findings: {:?}",
            unknown.findings
        );
    }

    #[test]
    fn test_r_div_by_zero() {
        let mut env = REnv::default();
        env.non_zero_vars.insert("b".to_string());
        let mut a = make_analyzer();
        a.check_div_by_zero("x / b", &env, 1);
        assert!(a.findings.is_empty());

        let mut env2 = REnv::default();
        env2.intervals.insert("d".to_string(), Interval::exact(0));
        let mut a2 = make_analyzer();
        a2.check_div_by_zero("x / d", &env2, 1);
        assert!(!a2.findings.is_empty());
    }
}

