use std::collections::HashMap;
use std::path::Path;

use crate::langaudit::{collect_files, Finding, LangAudit};

#[derive(Clone, Debug, Default)]
pub struct Interval {
    pub lo: i128,
    pub hi: i128,
}

impl Interval {
    pub const fn const_val(v: i128) -> Self {
        Self { lo: v, hi: v }
    }

    pub const fn range(lo: i128, hi: i128) -> Self {
        Self { lo, hi }
    }

    pub const fn any() -> Self {
        Self {
            lo: i128::MIN,
            hi: i128::MAX,
        }
    }

    pub fn contains_zero(&self) -> bool {
        self.lo <= 0 && 0 <= self.hi
    }

    pub fn is_non_negative(&self) -> bool {
        self.lo >= 0
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NullState {
    Unknown,
    MaybeNil,
    NonNil,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LuaType {
    Unknown,
    Number,
    String,
    Nil,
    Table,
}

#[derive(Clone, Debug, Default)]
pub struct Env {
    pub ints: HashMap<String, Interval>,
    pub nullability: HashMap<String, NullState>,
    pub arrays: HashMap<String, usize>,
    pub types: HashMap<String, LuaType>,
}

pub struct LuaFunc {
    pub name: String,
    pub start_line: usize,
    pub body: Vec<(usize, String)>,
}

pub fn audit_path(path: &Path) -> LangAudit {
    let mut audit = LangAudit::new("lua", path);
    let files = collect_files(path, &["lua", "luau"]);
    for file in files {
        audit.files_scanned += 1;
        let rel_file = file.strip_prefix(path).unwrap_or(&file);
        match std::fs::read_to_string(&file) {
            Ok(src) => {
                let funcs = extract_functions(&src);
                for func in &funcs {
                    audit.functions_lowered += 1;
                    let mut analyzer = LuaAnalyzer::new(rel_file.to_string_lossy().to_string());
                    analyzer.analyze_function(func, &mut audit);
                }
            }
            Err(_) => {
                audit.files_unparsed += 1;
            }
        }
    }
    audit
}

pub fn extract_functions(src: &str) -> Vec<LuaFunc> {
    let mut funcs = Vec::new();
    let lines: Vec<&str> = src.lines().collect();
    let mut i = 0;
    while i < lines.len() {
        let line = lines[i].trim();
        if let Some(rest) = line.strip_prefix("function ") {
            let rest = rest.trim();
            let name_end = rest.find('(').unwrap_or(rest.len());
            let name = rest[..name_end].trim().to_string();
            let start_line = i + 1;
            let mut body = vec![(start_line, line.to_string())];
            let mut depth = 0;
            let mut j = i + 1;
            while j < lines.len() {
                let l = lines[j].trim();
                if l.starts_with("function ") || l.starts_with("local function ") {
                    depth += 1;
                }
                if l == "end" {
                    if depth == 0 {
                        break;
                    }
                    depth -= 1;
                }
                body.push((j + 1, lines[j].to_string()));
                j += 1;
            }
            funcs.push(LuaFunc {
                name,
                start_line,
                body,
            });
            i = j;
        } else if let Some(rest) = line.strip_prefix("local function ") {
            let rest = rest.trim();
            let name_end = rest.find('(').unwrap_or(rest.len());
            let name = rest[..name_end].trim().to_string();
            let start_line = i + 1;
            let mut body = vec![(start_line, line.to_string())];
            let mut depth = 0;
            let mut j = i + 1;
            while j < lines.len() {
                let l = lines[j].trim();
                if l.starts_with("function ") || l.starts_with("local function ") {
                    depth += 1;
                }
                if l == "end" {
                    if depth == 0 {
                        break;
                    }
                    depth -= 1;
                }
                body.push((j + 1, lines[j].to_string()));
                j += 1;
            }
            funcs.push(LuaFunc {
                name,
                start_line,
                body,
            });
            i = j;
        } else {
            i += 1;
        }
    }
    funcs
}


pub struct LuaAnalyzer {
    pub file: String,
    pub obligations_total: usize,
    pub obligations_proved_safe: usize,
}

impl LuaAnalyzer {
    pub fn new(file: String) -> Self {
        Self { file, obligations_total: 0, obligations_proved_safe: 0 }
    }

    fn emit(&mut self, audit: &mut LangAudit, line: usize, class: &str, verdict: &str, message: String) {
        self.obligations_total += 1;
        audit.findings.push(Finding {
            file: self.file.clone(),
            line,
            class: class.to_string(),
            verdict: if verdict == "FAIL" { "proved-defect".to_string() } else { verdict.to_string() },
            message,
        });
    }

    pub fn analyze_function(&mut self, func: &LuaFunc, audit: &mut LangAudit) {
        let mut env = Env::default();
        if let Some((_, sig)) = func.body.first() {
            let params_str = sig
                .find('(')
                .and_then(|lp| sig[lp + 1..].find(')').map(|rp| &sig[lp + 1..lp + 1 + rp]))
                .unwrap_or("");
            for param in params_str.split(',') {
                let param = param.trim();
                if param.is_empty() { continue; }
                let (name, rest) = match param.find(':') {
                    Some(idx) => (&param[..idx], &param[idx + 1..]),
                    None => (param, ""),
                };
                let name = name.trim().to_string();
                let rest = rest.trim();
                if rest.starts_with("string") {
                    env.types.insert(name.clone(), LuaType::String);
                    let is_optional = rest.contains('?')
                        || rest.contains("| nil")
                        || rest.contains("nil |")
                        || rest.contains("|nil")
                        || rest.contains("nil|");
                    env.nullability.insert(
                        name.clone(),
                        if is_optional { NullState::MaybeNil } else { NullState::NonNil },
                    );
                } else if rest.starts_with("number") {
                    env.types.insert(name.clone(), LuaType::Number);
                    env.nullability.insert(name.clone(), NullState::NonNil);
                    env.ints.insert(name, Interval::any());
                }
            }
        }
        let before = self.obligations_total;
        let before_safe = self.obligations_proved_safe;
        self.analyze_block(&func.body[1..], &mut env, audit);
        audit.obligations_total += self.obligations_total - before;
        audit.obligations_proved_safe += self.obligations_proved_safe - before_safe;
    }

    fn analyze_block(&mut self, lines: &[(usize, String)], env: &mut Env, audit: &mut LangAudit) {
        let mut i = 0;
        while i < lines.len() {
            let (line_no, stmt) = &lines[i];
            let trimmed = stmt.trim();
            if let Some(rest) = trimmed.strip_prefix("if ") {
                if Self::is_single_line_if(trimmed) {
                    if let Some((cond, after_then)) = rest.split_once("then") {
                        let body = after_then.trim_end().strip_suffix("end").unwrap_or(after_then);
                        let has_return = body
                            .split(|c: char| !c.is_ascii_alphanumeric() && c != '_')
                            .any(|w| w == "return");
                        if has_return {
                            self.narrow_negated_condition(cond.trim(), env);
                        }
                    }
                    i += 1;
                    continue;
                }
                let first_cond = rest.trim().trim_end_matches("then").trim().to_string();
                let (branches, end_idx) = Self::split_if_branches(lines, i, first_cond);
                let mut negated_env = env.clone();
                for (cond_opt, branch_lines) in branches {
                    let mut branch_env = negated_env.clone();
                    if let Some(cond) = &cond_opt {
                        self.narrow_condition(cond, &mut branch_env);
                        self.narrow_negated_condition(cond, &mut negated_env);
                    }
                    self.analyze_block(branch_lines, &mut branch_env, audit);
                }
                i = end_idx.unwrap_or(lines.len());
            } else if let Some(rest) = trimmed.strip_prefix("for ") {
                let rest = rest.trim().trim_end_matches("do").trim();
                let end_idx = Self::collect_end_block(lines, i);
                let body_lines = &lines[i + 1..end_idx.unwrap_or(lines.len())];
                let mut loop_env = env.clone();
                if let Some(eq_pos) = rest.find('=') {
                    let var_name = rest[..eq_pos].trim().to_string();
                    let rhs = &rest[eq_pos + 1..];
                    let parts: Vec<&str> = rhs.split(',').map(str::trim).collect();
                    let (lo, hi, has_step) = match parts.as_slice() {
                        [a, b] => (*a, *b, false),
                        [a, b, _] => (*a, *b, true),
                        _ => ("1", "10", false),
                    };
                    let lo_val: i128 = lo.parse().unwrap_or(1);
                    let hi_val: i128 = if hi.starts_with('#') {
                        let arr_name = hi[1..].trim();
                        loop_env.arrays.get(arr_name).map(|&n| n as i128).unwrap_or(10_000)
                    } else {
                        if !has_step && hi.chars().all(|c| c.is_ascii_alphanumeric() || c == '_') {
                            if let Ok(lv) = lo.parse::<i128>() {
                                loop_env.ints.insert(hi.to_string(), Interval::range(lv, i128::MAX));
                            }
                        }
                        hi.parse().unwrap_or(10_000)
                    };
                    loop_env.ints.insert(var_name, Interval::range(lo_val, hi_val));
                }
                self.analyze_block(body_lines, &mut loop_env, audit);
                i = end_idx.unwrap_or(lines.len());
            } else {
                // Lua pattern characters such as `%x` live inside strings: masking the string
                // contents keeps them from reading as a modulo/division operator, as a `#`
                // length operator or as an index bracket.
                let masked = Self::mask_lua_strings(stmt);
                let code_only = masked.split_once("--").map(|(c, _)| c).unwrap_or(&masked);
                self.check_type_error(*line_no, code_only, env, audit);
                self.check_nil_deref(*line_no, code_only, env, audit);
                self.check_div_by_zero(*line_no, code_only, env, audit);
                self.check_oob(*line_no, code_only, env, audit);
                self.update_state(stmt, env);
            }
            i += 1;
        }
    }

    fn narrow_condition(&mut self, cond: &str, env: &mut Env) {
        let cond = cond.trim();
        if let Some(idx) = cond.find("==") {
            let lhs = cond[..idx].trim();
            let rhs = cond[idx + 2..].trim();
            if rhs == "nil" {
                env.nullability.insert(lhs.to_string(), NullState::MaybeNil);
                env.types.insert(lhs.to_string(), LuaType::Nil);
            } else if let Some(arr) = lhs.strip_prefix('#').map(str::trim) {
                if let Ok(len) = rhs.parse::<usize>() {
                    env.arrays.insert(arr.to_string(), len);
                }
            }
        } else if let Some(idx) = cond.find("~=") {
            let lhs = cond[..idx].trim();
            let rhs = cond[idx + 2..].trim();
            if rhs == "nil" {
                env.nullability.insert(lhs.to_string(), NullState::NonNil);
            } else if rhs == "0" {
                if let Some(iv) = env.ints.get_mut(lhs) {
                    *iv = Interval::range(1, i128::MAX);
                }
            }
        } else if let Some(idx) = cond.find(">=") {
            let lhs = cond[..idx].trim();
            let rhs = cond[idx + 2..].trim();
            if let Ok(v) = rhs.parse::<i128>() {
                env.ints.insert(lhs.to_string(), Interval::range(v, i128::MAX));
            }
        } else if let Some(idx) = cond.find('>') {
            let lhs = cond[..idx].trim();
            let rhs = cond[idx + 1..].trim();
            if let Ok(v) = rhs.parse::<i128>() {
                env.ints.insert(lhs.to_string(), Interval::range(v + 1, i128::MAX));
            }
        } else if !cond.is_empty() && cond.chars().all(|c| c.is_ascii_alphanumeric() || c == '_') {
            env.nullability.insert(cond.to_string(), NullState::NonNil);
        }
    }

    fn narrow_negated_condition(&mut self, cond: &str, env: &mut Env) {
        let cond = cond.trim();
        if let Some(idx) = cond.find("==") {
            let lhs = cond[..idx].trim();
            let rhs = cond[idx + 2..].trim();
            if rhs == "nil" {
                env.nullability.insert(lhs.to_string(), NullState::NonNil);
                if env.types.get(lhs) == Some(&LuaType::Nil) {
                    env.types.remove(lhs);
                }
            }
        } else if let Some(idx) = cond.find("<=") {
            let lhs = cond[..idx].trim();
            let rhs = cond[idx + 2..].trim();
            if let Ok(v) = rhs.parse::<i128>() {
                env.ints.insert(lhs.to_string(), Interval::range(v.saturating_add(1), i128::MAX));
            }
        } else if let Some(idx) = cond.find('<') {
            let lhs = cond[..idx].trim();
            let rhs = cond[idx + 1..].trim();
            if let Ok(v) = rhs.parse::<i128>() {
                env.ints.insert(lhs.to_string(), Interval::range(v, i128::MAX));
            }
        } else if let Some(idx) = cond.find("~=") {
            let lhs = cond[..idx].trim();
            let rhs = cond[idx + 2..].trim();
            if rhs == "nil" {
                env.nullability.insert(lhs.to_string(), NullState::MaybeNil);
            } else if rhs == "0" {
                env.ints.insert(lhs.to_string(), Interval::const_val(0));
            }
        }
    }

    /// Returns the fixed positional element count of a Lua table constructor `{ ... }`,
    /// or `None` when the trailing expression can expand multiple return values (`f()`, `...`)
    /// or the constructor uses key-value fields.
    fn static_table_array_len(rhs: &str) -> Option<usize> {
        let trimmed = rhs.trim();
        if !trimmed.starts_with('{') || !trimmed.ends_with('}') {
            return None;
        }
        let inner = trimmed[1..trimmed.len() - 1].trim();
        if inner.is_empty() {
            return None;
        }
        let mut elems: Vec<&str> = Vec::new();
        let mut paren_depth = 0usize;
        let mut bracket_depth = 0usize;
        let mut brace_depth = 0usize;
        let mut in_quote: Option<u8> = None;
        let mut escaped = false;
        let mut start = 0usize;
        let bytes = inner.as_bytes();
        for (idx, &b) in bytes.iter().enumerate() {
            if let Some(q) = in_quote {
                if escaped {
                    escaped = false;
                } else if b == b'\\' {
                    escaped = true;
                } else if b == q {
                    in_quote = None;
                }
                continue;
            }
            match b {
                b'"' | b'\'' => in_quote = Some(b),
                b'(' => paren_depth += 1,
                b')' => paren_depth = paren_depth.saturating_sub(1),
                b'[' => bracket_depth += 1,
                b']' => bracket_depth = bracket_depth.saturating_sub(1),
                b'{' => brace_depth += 1,
                b'}' => brace_depth = brace_depth.saturating_sub(1),
                b',' if paren_depth == 0 && bracket_depth == 0 && brace_depth == 0 => {
                    elems.push(inner[start..idx].trim());
                    start = idx + 1;
                }
                _ => {}
            }
        }
        let tail = inner[start..].trim();
        if !tail.is_empty() {
            elems.push(tail);
        }
        if elems.is_empty() {
            return None;
        }
        if elems.iter().any(|e| e.is_empty() || e.starts_with('[') || e.contains('=')) {
            return None;
        }
        let last = elems.last().copied().unwrap_or("");
        if last == "..." || last.ends_with(')') {
            return None;
        }
        Some(elems.len())
    }

    fn eval_interval_with_env(&self, expr: &str, env: &Env) -> Interval {
        let expr = expr.trim();
        if let Ok(v) = expr.parse::<i128>() {
            return Interval::const_val(v);
        }
        if let Some(rest) = expr.strip_prefix('#') {
            if let Some((arr, delta)) = rest.split_once('+') {
                if let (Some(&len), Ok(k)) = (env.arrays.get(arr.trim()), delta.trim().parse::<i128>()) {
                    return Interval::const_val(len as i128 + k);
                }
            } else if let Some((arr, delta)) = rest.split_once('-') {
                if let (Some(&len), Ok(k)) = (env.arrays.get(arr.trim()), delta.trim().parse::<i128>()) {
                    return Interval::const_val(len as i128 - k);
                }
            } else if let Some(&len) = env.arrays.get(rest.trim()) {
                return Interval::const_val(len as i128);
            }
        }
        if let Some((lhs, rhs)) = expr.rsplit_once('*') {
            if let Ok(k) = rhs.trim().parse::<i128>() {
                let liv = self.eval_interval_with_env(lhs, env);
                if k > 0 && liv.lo > 0 {
                    return Interval::range(
                        liv.lo.saturating_mul(k),
                        liv.hi.saturating_mul(k),
                    );
                }
                if k < 0 && liv.hi < 0 {
                    return Interval::range(
                        liv.hi.saturating_mul(k),
                        liv.lo.saturating_mul(k),
                    );
                }
                if k == 0 {
                    return Interval::const_val(0);
                }
            }
        }
        if let Some(inner) = expr.strip_prefix("math.max(").and_then(|s| s.strip_suffix(')')) {
            if let Some((first, _)) = inner.split_once(',') {
                if let Ok(k) = first.trim().parse::<i128>() {
                    return Interval::range(k, i128::MAX);
                }
            }
        }
        if expr.starts_with("ffi.sizeof(") && expr.ends_with(')') {
            return Interval::range(1, 65536);
        }
        if expr.contains(" and ") && expr.contains(" or ") {
            let stripped = expr.replace(['(', ')'], " ");
            let mut vals = Vec::new();
            let mut rest = stripped.as_str();
            let mut ok = true;
            while let Some((_cond, after_and)) = rest.split_once(" and ") {
                if let Some((branch, after_or)) = after_and.split_once(" or ") {
                    if let Ok(v) = branch.trim().parse::<i128>() {
                        vals.push(v);
                        rest = after_or;
                    } else {
                        ok = false;
                        break;
                    }
                } else {
                    ok = false;
                    break;
                }
            }
            if ok && !vals.is_empty() {
                if let Ok(v) = rest.trim().parse::<i128>() {
                    vals.push(v);
                    let lo = *vals.iter().min().unwrap();
                    let hi = *vals.iter().max().unwrap();
                    return Interval::range(lo, hi);
                }
            }
        }
        Interval::any()
    }

    fn update_state(&self, stmt: &str, env: &mut Env) {
        let trimmed = stmt.trim();
        if let Some(rest) = trimmed.strip_prefix("local ") {
            let rest = rest.trim();
            if let Some(eq_pos) = rest.find('=') {
                let name = rest[..eq_pos].trim().to_string();
                let rhs = rest[eq_pos + 1..].trim();
                if rhs.starts_with('{') {
                    if let Some(count) = Self::static_table_array_len(rhs) {
                        env.arrays.insert(name, count);
                    } else {
                        env.arrays.remove(&name);
                    }
                } else if rhs == "nil" {
                    env.nullability.insert(name.clone(), NullState::MaybeNil);
                    env.types.insert(name, LuaType::Nil);
                } else if rhs.starts_with('"') || rhs.starts_with('\'') {
                    env.types.insert(name.clone(), LuaType::String);
                    env.nullability.insert(name, NullState::NonNil);
                } else {
                    let iv = self.eval_interval_with_env(rhs, env);
                    env.ints.insert(name.clone(), iv);
                    env.types.insert(name.clone(), LuaType::Number);
                    env.nullability.insert(name, NullState::NonNil);
                }
            }
        } else if let Some(eq_pos) = trimmed.find('=') {
            if !trimmed.contains("==") && !trimmed.contains("~=") && !trimmed.contains("<=") && !trimmed.contains(">=") {
                let name = trimmed[..eq_pos].trim();
                let rhs = trimmed[eq_pos + 1..].trim();
                if !name.is_empty() && name.chars().all(|c| c.is_ascii_alphanumeric() || c == '_') {
                    let plus_one = format!("{name} + 1");
                    let plus_one_tight = format!("{name}+1");
                    let minus_one = format!("{name} - 1");
                    let minus_one_tight = format!("{name}-1");
                    if rhs == plus_one || rhs == plus_one_tight {
                        if let Some(iv) = env.ints.get_mut(name) {
                            *iv = Interval::range(iv.lo.saturating_add(1), iv.hi.saturating_add(1));
                        }
                    } else if rhs == minus_one || rhs == minus_one_tight {
                        if let Some(iv) = env.ints.get_mut(name) {
                            *iv = Interval::range(iv.lo.saturating_sub(1), iv.hi.saturating_sub(1));
                        }
                    } else if rhs.starts_with('#') || rhs.parse::<i128>().is_ok() {
                        let iv = self.eval_interval_with_env(rhs, env);
                        env.ints.insert(name.to_string(), iv);
                    }
                }
            }
        }
    }

    fn is_single_line_if(trimmed: &str) -> bool {
        trimmed.ends_with(" end") || trimmed.ends_with(";end")
    }

    fn opens_nested_block(trimmed: &str) -> bool {
        if trimmed.starts_with("if ") {
            return !Self::is_single_line_if(trimmed);
        }
        if trimmed.starts_with("for ") || trimmed.starts_with("while ") {
            return !trimmed.ends_with(" end");
        }
        if trimmed.starts_with("function ")
            || trimmed.starts_with("function(")
            || trimmed.starts_with("local function ")
            || trimmed.contains("= function(")
            || trimmed.contains("= function (")
            || trimmed.starts_with("return function(")
            || trimmed.starts_with("return function (")
        {
            return !trimmed.ends_with(" end");
        }
        false
    }

    fn split_if_branches<'a>(
        lines: &'a [(usize, String)],
        start: usize,
        first_cond: String,
    ) -> (Vec<(Option<String>, &'a [(usize, String)])>, Option<usize>) {
        let mut branches: Vec<(Option<String>, &'a [(usize, String)])> = Vec::new();
        let mut cur_cond = Some(first_cond);
        let mut branch_start = start + 1;
        let mut depth = 0usize;
        for i in (start + 1)..lines.len() {
            let t = lines[i].1.trim();
            if depth == 0 {
                if let Some(rest) = t.strip_prefix("elseif ") {
                    branches.push((cur_cond.take(), &lines[branch_start..i]));
                    cur_cond = Some(rest.trim().trim_end_matches("then").trim().to_string());
                    branch_start = i + 1;
                    continue;
                }
                if t == "else" || t.starts_with("else ") || t.starts_with("else--") {
                    branches.push((cur_cond.take(), &lines[branch_start..i]));
                    cur_cond = None;
                    branch_start = i + 1;
                    continue;
                }
            }
            if t == "end" || t.starts_with("end ") || t.starts_with("end)") || t.starts_with("end,") {
                if depth == 0 {
                    branches.push((cur_cond.take(), &lines[branch_start..i]));
                    return (branches, Some(i));
                }
                depth -= 1;
            } else if Self::opens_nested_block(t) {
                depth += 1;
            }
        }
        branches.push((cur_cond, &lines[branch_start..]));
        (branches, None)
    }

    fn collect_end_block(lines: &[(usize, String)], start: usize) -> Option<usize> {
        let mut depth = 0;
        for i in (start + 1)..lines.len() {
            let t = lines[i].1.trim();
            if t == "end" || t.starts_with("end ") || t.starts_with("end)") || t.starts_with("end,") {
                if depth == 0 { return Some(i); }
                depth -= 1;
            } else if Self::opens_nested_block(t) {
                depth += 1;
            }
        }
        None
    }
}




impl LuaAnalyzer {
    fn extract_trailing_ident(s: &str) -> Option<&str> {
        let b = s.trim().as_bytes();
        if b.is_empty() { return None; }
        let mut end = b.len();
        while end > 0 && !b[end - 1].is_ascii_alphanumeric() && b[end - 1] != b'_' {
            end -= 1;
        }
        let mut start = end;
        while start > 0 && (b[start - 1].is_ascii_alphanumeric() || b[start - 1] == b'_') {
            start -= 1;
        }
        if start < end {
            std::str::from_utf8(&b[start..end]).ok()
        } else {
            None
        }
    }

    fn extract_leading_expr(s: &str) -> Option<&str> {
        let s = s.trim();
        if s.is_empty() { return None; }
        let end = s.find(|c: char| !c.is_ascii_alphanumeric() && c != '_').unwrap_or(s.len());
        let cand = &s[..end];
        if !cand.is_empty() { Some(cand) } else { None }
    }

    fn check_type_error(&mut self, line_no: usize, stmt: &str, env: &Env, audit: &mut LangAudit) {
        let trimmed = stmt.trim();
        if let Some(rest) = trimmed.strip_prefix("local ") {
            if let Some(colon) = rest.find(':') {
                let name = rest[..colon].trim().split_whitespace().next().unwrap_or("");
                let after_colon = rest[colon + 1..].trim();
                let ann = after_colon.split(['=', ' ']).next().unwrap_or("").trim();
                // Only a literal *as the assigned value* makes the annotation wrong; a string
                // argument nested in the call (`rawget(self, "_speed")`) does not.
                let value = after_colon.split_once('=').map(|(_, v)| v.trim()).unwrap_or("");
                if ann == "number" && (value.starts_with('"') || value.starts_with('\'')) {
                    self.emit(audit, line_no, "luau-type-error", "FAIL", format!("string literal assigned to : number ({name})"));
                    return;
                }
            }
        }
        for op in [" + ", " - ", " * ", " / "] {
            if let Some(pos) = trimmed.find(op) {
                let lhs = trimmed[..pos].trim_end();
                if let Some(ident) = Self::extract_trailing_ident(lhs) {
                    // The operand has to *be* that identifier: `#name - 5` is the length
                    // operator (a number), not arithmetic on the string `name`.
                    let operand_is_ident = lhs.ends_with(ident)
                        && !lhs[..lhs.len() - ident.len()].trim_end().ends_with('#');
                    if operand_is_ident && env.types.get(ident) == Some(&LuaType::String) {
                        self.emit(audit, line_no, "luau-type-error", "FAIL", format!("arithmetic on string variable '{ident}'"));
                        return;
                    }
                }
            }
        }
    }

/// Blanks the contents of Lua string literals (`'...'`, `"..."`, `[[...]]`), keeping the byte
/// length and therefore every column position intact.
fn mask_lua_strings(line: &str) -> String {
    let bytes = line.as_bytes();
    let mut out: Vec<u8> = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        let c = bytes[i];
        if c == b'"' || c == b'\'' {
            out.push(c);
            i += 1;
            while i < bytes.len() {
                let d = bytes[i];
                i += 1;
                if d == b'\\' {
                    out.push(b' ');
                    if i < bytes.len() {
                        out.push(b' ');
                        i += 1;
                    }
                    continue;
                }
                if d == c {
                    out.push(c);
                    break;
                }
                out.push(b' ');
            }
            continue;
        }
        if c == b'[' && i + 1 < bytes.len() && bytes[i + 1] == b'[' {
            out.push(b'[');
            out.push(b'[');
            i += 2;
            while i < bytes.len() {
                if bytes[i] == b']' && i + 1 < bytes.len() && bytes[i + 1] == b']' {
                    out.push(b']');
                    out.push(b']');
                    i += 2;
                    break;
                }
                out.push(b' ');
                i += 1;
            }
            continue;
        }
        out.push(c);
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

    fn check_nil_deref(&mut self, line_no: usize, stmt: &str, env: &Env, audit: &mut LangAudit) {
        let t = stmt.trim();
        if let Some(pos) = t.find('#') {
            if let Some(ident) = Self::extract_leading_expr(&t[pos + 1..]) {
                if env.types.get(ident) == Some(&LuaType::Nil) {
                    self.emit(audit, line_no, "luau-nil-deref", "FAIL", format!("# on nil '{ident}'"));
                } else if env.nullability.get(ident) == Some(&NullState::MaybeNil) {
                    self.emit(audit, line_no, "luau-nil-deref", "possible-defect", format!("# on possibly-nil '{ident}'"));
                } else if env.nullability.get(ident) == Some(&NullState::NonNil) {
                    self.obligations_total += 1;
                    self.obligations_proved_safe += 1;
                }
            }
        }
        // Field (`a.b`) and method (`a:b`) access. Lua's concatenation operator `..` and the
        // `::label::` syntax of goto labels are not dereferences, so every run of two or more
        // dots/colons is skipped instead of reading the left side as a receiver.
        let bytes = t.as_bytes();
        let mut i = 0usize;
        while i < bytes.len() {
            let c = bytes[i];
            if c != b'.' && c != b':' {
                i += 1;
                continue;
            }
            let prev_same = i > 0 && bytes[i - 1] == c;
            let next_same = i + 1 < bytes.len() && bytes[i + 1] == c;
            if prev_same || next_same {
                i += 1;
                continue;
            }
            let pos = i;
            i += 1;
            if c == b':' && t.starts_with("local ") && t.find('=').map(|eq| pos < eq).unwrap_or(false) {
                continue;
            }
            let lhs = t[..pos].trim_end();
            // The receiver has to *be* that identifier. In `f(x):y()` or `g(a, name):z()` the
            // dereferenced value is the call result, not the last argument.
            let ident = match Self::extract_trailing_ident(lhs) {
                Some(ident) if lhs.ends_with(ident) => ident,
                _ => continue,
            };
            {
                if env.types.get(ident) == Some(&LuaType::Nil) {
                    self.emit(audit, line_no, "luau-nil-deref", "FAIL", format!("deref of nil '{ident}'"));
                } else if env.nullability.get(ident) == Some(&NullState::MaybeNil) {
                    self.emit(audit, line_no, "luau-nil-deref", "possible-defect", format!("deref of possibly-nil '{ident}'"));
                } else if env.nullability.get(ident) == Some(&NullState::NonNil) {
                    self.obligations_total += 1;
                    self.obligations_proved_safe += 1;
                }
            }
        }
    }

    fn check_div_by_zero(&mut self, line_no: usize, stmt: &str, env: &Env, audit: &mut LangAudit) {
        // `/` is float division in Lua (and Luau): `1 / 0` is `inf`, `0 / 0` is `nan`, neither
        // raises. Only integer division `//` and the modulo operator raise on a zero divisor.
        let mut ops: Vec<usize> = Vec::new();
        if let Some(p) = stmt.find("//") {
            ops.push(p);
        }
        if let Some(p) = stmt.find('%') {
            ops.push(p);
        }
        for pos in ops {
            {
                let op_len = if stmt[pos..].starts_with("//") { 2 } else { 1 };
                if op_len == 1 {
                    let lhs_trim = stmt[..pos].trim_end();
                    if lhs_trim.ends_with('"') || lhs_trim.ends_with('\'') {
                        continue;
                    }
                }
                let rhs = stmt[pos + op_len..].trim();
                let iv = if let Ok(v) = rhs.parse::<i128>() {
                    Some(Interval::const_val(v))
                } else if let Some(ident) = Self::extract_leading_expr(rhs) {
                    env.ints.get(ident).cloned()
                } else {
                    None
                };
                if let Some(iv) = iv {
                    if iv.lo == 0 && iv.hi == 0 {
                        self.emit(audit, line_no, "luau-div-by-zero", "FAIL", "division by literal zero".to_string());
                    } else if iv.contains_zero() {
                        self.emit(audit, line_no, "luau-div-by-zero", "possible-defect", "division by possibly-zero divisor".to_string());
                    } else {
                        self.obligations_total += 1;
                        self.obligations_proved_safe += 1;
                    }
                }
            }
        }
    }

    fn check_oob(&mut self, line_no: usize, stmt: &str, env: &Env, audit: &mut LangAudit) {
        if let Some(lb) = stmt.find('[') {
            if let Some(rb) = stmt[lb + 1..].find(']') {
                let idx_str = stmt[lb + 1..lb + 1 + rb].trim();
                let arr = Self::extract_trailing_ident(&stmt[..lb]);
                let iv = if let Ok(v) = idx_str.parse::<i128>() {
                    Some(Interval::const_val(v))
                } else if let Some(ident) = Self::extract_leading_expr(idx_str) {
                    env.ints.get(ident).cloned()
                } else {
                    None
                };
                if let (Some(a), Some(iv)) = (arr, iv) {
                    if iv.lo <= i128::MIN + 1 || iv.hi >= i128::MAX - 1 {
                        // Unconstrained key (e.g. `table[key]`): a Lua table is a map, so an
                        // unknown key is a lookup, not a 1-based numeric index.
                        return;
                    }
                    // Only a container whose length the frontend knows can be indexed out of
                    // bounds. For every other receiver the key is legal: Lua tables are maps
                    // (any key yields nil instead of raising) and FFI/arrays coming from C are
                    // 0-based, so a blanket "1-based index out of bounds" claim is false there.
                    match env.arrays.get(a).copied() {
                        Some(len) => {
                            if iv.lo < 1 {
                                self.emit(audit, line_no, "luau-oob", "FAIL", format!("1-based index [{}, {}] out of bounds for '{a}'", iv.lo, iv.hi));
                            } else if iv.hi > len as i128 {
                                self.emit(audit, line_no, "luau-oob", "FAIL", format!("index [{}, {}] exceeds length {len} of '{a}'", iv.lo, iv.hi));
                            } else {
                                self.obligations_total += 1;
                                self.obligations_proved_safe += 1;
                            }
                        }
                        None => return,
                    }
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run_src(src: &str) -> LangAudit {
        let mut audit = LangAudit::new("lua", Path::new("test.lua"));
        let funcs = extract_functions(src);
        let mut analyzer = LuaAnalyzer::new("test.lua".to_string());
        for f in &funcs {
            audit.functions_lowered += 1;
            analyzer.analyze_function(f, &mut audit);
        }
        audit
    }

    #[test]
    fn test_lua_nil_deref() {
        let safe = run_src("local function f(s: string?)\n  if s ~= nil then\n    return #s\n  end\nend\n");
        assert!(safe.findings.is_empty(), "safe nil had findings: {:?}", safe.findings);
        assert!(safe.obligations_proved_safe >= 1);
        let vuln = run_src("local function f()\n  local s = nil\n  return #s\nend\n");
        assert!(vuln.findings.iter().any(|f| f.class == "luau-nil-deref"));
    }

    #[test]
    fn test_lua_string_contents_are_not_operators() {
        // `%x` is a Lua pattern class inside a string, not a modulo by the variable `x`.
        let safe = run_src(
            "local function f(str: string, j: number)\n  local hex = str:match(\"^[dD]%x%x\", j + 1)\n  return hex\nend\n",
        );
        assert!(
            !safe.findings.iter().any(|f| f.class == "luau-div-by-zero"),
            "findings: {:?}",
            safe.findings
        );
        // Counter-probe: a real modulo by a possibly-zero value is still reported ...
        let vuln = run_src("local function f(a: number)\n  local d = 0\n  return a % d\nend\n");
        assert!(
            vuln.findings.iter().any(|f| f.class == "luau-div-by-zero"),
            "findings: {:?}",
            vuln.findings
        );
        // ... and so is an out-of-bounds numeric index.
        let oob = run_src("local function f()\n  local arr = {10, 20, 30}\n  return arr[5]\nend\n");
        assert!(
            oob.findings.iter().any(|f| f.class == "luau-oob"),
            "findings: {:?}",
            oob.findings
        );
    }

    #[test]
    fn test_lua_div_by_zero() {
        // `/` is float division in Lua: `1 / 0` is `inf` (and `0 / 0` is `nan`), it never raises.
        let floats = run_src("local function f()\n  local min = 1 / 0\n  return min\nend\n");
        assert!(floats.findings.is_empty(), "findings: {:?}", floats.findings);
        // Counter-probe: `%` by a possibly-zero integer does raise "attempt to perform 'n%%0'".
        let vuln = run_src("local function f(a: number)\n  local d = 0\n  return a % d\nend\n");
        assert!(vuln.findings.iter().any(|f| f.class == "luau-div-by-zero"));
    }

    #[test]
    fn test_lua_concat_is_not_a_deref() {
        // `..` is concatenation, not a field access on the left operand.
        let concat = run_src(
            "local function f(scheme, host)\n  local destination = scheme .. \"://\" .. host\n  return destination\nend\n",
        );
        assert!(
            !concat.findings.iter().any(|f| f.class == "luau-nil-deref"),
            "findings: {:?}",
            concat.findings
        );
        // Counter-probe: a real field access on a nilable receiver stays a finding.
        let deref = run_src("local function f()\n  local opts = nil\n  return opts.host\nend\n");
        assert!(
            deref.findings.iter().any(|f| f.class == "luau-nil-deref"),
            "findings: {:?}",
            deref.findings
        );
    }

    #[test]
    fn test_lua_oob() {
        // A receiver whose length the frontend cannot size is a map: any key is legal.
        let safe = run_src("local function f(arr)\n  for i = 1, #arr do\n    sum = sum + arr[i]\n  end\nend\n");
        assert!(safe.findings.is_empty());
        let keyed = run_src("local function f(t, key)\n  return t[key]\nend\n");
        assert!(keyed.findings.is_empty(), "findings: {:?}", keyed.findings);
        // Only a known literal length makes an index out of bounds for real.
        let vuln = run_src("local function f()\n  local arr = {10, 20, 30}\n  local a = arr[5]\n  return arr[0]\nend\n");
        assert_eq!(vuln.findings.iter().filter(|f| f.class == "luau-oob").count(), 2);
        // Counter-probe: an in-range index on the same literal is proved, not reported.
        let ok = run_src("local function f()\n  local arr = {10, 20, 30}\n  return arr[2]\nend\n");
        assert!(ok.findings.is_empty(), "findings: {:?}", ok.findings);
        assert!(ok.obligations_proved_safe >= 1);
    }

    #[test]
    fn test_lua_type_error() {
        let safe = run_src("local function f(a: number)\n  local b: number = 10\n  return a + b\nend\n");
        assert!(safe.findings.is_empty());
        let vuln = run_src("local function f()\n  local x: number = \"hello\"\n  return x\nend\n");
        assert!(vuln.findings.iter().any(|f| f.class == "luau-type-error"));
    }

    #[test]
    fn test_lua_else_negates_nil_check() {
        let safe = run_src(
            "local function f(sort_by)\n  if sort_by == nil then\n    return 1\n  elseif type(sort_by) == \"function\" then\n    return 2\n  else\n    return sort_by.sub_orders\n  end\nend\n",
        );
        assert!(
            !safe.findings.iter().any(|f| f.class == "luau-nil-deref"),
            "else branch must not inherit nil state: {:?}",
            safe.findings
        );
        let vuln = run_src(
            "local function f(sort_by)\n  if sort_by == nil then\n    return sort_by.sub_orders\n  end\nend\n",
        );
        assert!(vuln.findings.iter().any(|f| f.class == "luau-nil-deref"));
    }

    #[test]
    fn test_lua_multireturn_table_constructor_and_len_arithmetic() {
        let multiret = run_src(
            "local function f(a_loader, module_name, str)\n  local results = { a_loader(module_name) }\n  if #results == 2 then\n    return results[2]\n  end\n  local bytes = { string.byte(str, 1, #str) }\n  for b = 1, #str do\n    local x = bytes[b]\n  end\nend\n",
        );
        assert!(
            !multiret.findings.iter().any(|f| f.class == "luau-oob"),
            "multi-return table constructors must not be treated as fixed-length: {:?}",
            multiret.findings
        );

        let desc = run_src(
            "local function iter()\n  local versions = { \"5.1\", \"5.2\", \"5.3\", \"5.4\", \"5.5\" }\n  local i = 0\n  i = #versions + 1\n  i = i - 1\n  return versions[i]\nend\n",
        );
        assert!(
            !desc.findings.iter().any(|f| f.class == "luau-oob"),
            "#versions + 1 - 1 must be in bounds: {:?}",
            desc.findings
        );
    }

    #[test]
    fn test_lua_guards_comments_math_max_and_ternary() {
        let src = r#"
local function f(body: string?, n: number, i: number, m)
  local x = pcall(string.format, body) -- comment with %s and %d
  if body then
    local len = #body
  end
  local pages = math.max(1, math.ceil(n / 8))
  local p = i % pages
  local gc = m.n <= 1 and 1 or (m.n <= 4 and 2 or 3)
  local gx = (m.k - 1) % gc
  for k = 1, n do
    local idx = (k - 1) % n
  end
  if n < 2 then return end
  local nexti = i % n
end
"#;
        let audit = run_src(src);
        assert!(
            audit.findings.is_empty(),
            "all guarded/commented cases should be clean: {:?}",
            audit.findings
        );
    }

    #[test]
    fn test_lua_non_optional_string_param_is_non_nil() {
        let non_opt = run_src("local function f(s: string)\n  return #s\nend\n");
        assert!(
            !non_opt.findings.iter().any(|f| f.class == "luau-nil-deref"),
            "non-optional `s: string` must not be flagged as possibly-nil: {:?}",
            non_opt.findings
        );
        let opt = run_src("local function f(s: string?)\n  return #s\nend\n");
        assert!(
            opt.findings.iter().any(|f| f.class == "luau-nil-deref"),
            "optional `s: string?` must still be flagged as possibly-nil: {:?}",
            opt.findings
        );
        let union_opt = run_src("local function f(s: string | nil)\n  return #s\nend\n");
        assert!(
            union_opt.findings.iter().any(|f| f.class == "luau-nil-deref"),
            "union `s: string | nil` must still be flagged as possibly-nil: {:?}",
            union_opt.findings
        );
    }

    #[test]
    fn test_lua_ffi_sizeof_and_string_format_mod_and_proved_verdict() {
        let ffi_safe = run_src(
            "local function f(bit_offset)\n  local long_bitsize = ffi.sizeof(\"long\") * 8\n  return bit_offset % long_bitsize\nend\n",
        );
        assert!(
            !ffi_safe.findings.iter().any(|f| f.class == "luau-div-by-zero"),
            "ffi.sizeof(\"long\") * 8 is strictly positive: {:?}",
            ffi_safe.findings
        );

        let str_mod = run_src(
            "local function f(k)\n  local private_key = sys.exec(\"cmd\")\n  return sys.exec('echo \"%s\"' % private_key)\nend\n",
        );
        assert!(
            !str_mod.findings.iter().any(|f| f.class == "luau-div-by-zero"),
            "string % interpolation must not be treated as numeric modulo: {:?}",
            str_mod.findings
        );

        let proved = run_src("local function f()\n  local arr = {1}\n  return arr[5]\nend\n");
        assert!(
            proved.findings.iter().any(|f| f.verdict == "proved-defect"),
            "FAIL findings must normalize to proved-defect: {:?}",
            proved.findings
        );
    }
}

