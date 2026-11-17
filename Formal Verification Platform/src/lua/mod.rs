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
            verdict: if verdict == "FAIL" { "proved".to_string() } else { verdict.to_string() },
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
                    env.nullability.insert(name.clone(), NullState::MaybeNil);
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
                let rest = rest.trim().trim_end_matches("then").trim();
                let end_idx = Self::collect_end_block(lines, i);
                let then_lines = &lines[i + 1..end_idx.unwrap_or(lines.len())];
                let mut then_env = env.clone();
                self.narrow_condition(rest, &mut then_env);
                self.analyze_block(then_lines, &mut then_env, audit);
                i = end_idx.unwrap_or(lines.len());
            } else if let Some(rest) = trimmed.strip_prefix("for ") {
                let rest = rest.trim().trim_end_matches("do").trim();
                let end_idx = Self::collect_end_block(lines, i);
                let body_lines = &lines[i + 1..end_idx.unwrap_or(lines.len())];
                let mut loop_env = env.clone();
                if let Some(eq_pos) = rest.find('=') {
                    let var_name = rest[..eq_pos].trim().to_string();
                    let rhs = &rest[eq_pos + 1..];
                    let (lo, hi) = match rhs.split_once(',') {
                        Some((a, b)) => (a.trim(), b.trim()),
                        None => ("1", "10"),
                    };
                    let lo_val: i128 = lo.parse().unwrap_or(1);
                    let hi_val: i128 = if hi.starts_with('#') {
                        let arr_name = hi[1..].trim();
                        loop_env.arrays.get(arr_name).map(|&n| n as i128).unwrap_or(10_000)
                    } else {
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
                self.check_type_error(*line_no, &masked, env, audit);
                self.check_nil_deref(*line_no, &masked, env, audit);
                self.check_div_by_zero(*line_no, &masked, env, audit);
                self.check_oob(*line_no, &masked, env, audit);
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
        }
    }

    fn update_state(&self, stmt: &str, env: &mut Env) {
        let trimmed = stmt.trim();
        if let Some(rest) = trimmed.strip_prefix("local ") {
            let rest = rest.trim();
            if let Some(eq_pos) = rest.find('=') {
                let name = rest[..eq_pos].trim().to_string();
                let rhs = rest[eq_pos + 1..].trim();
                if rhs.starts_with('{') {
                    let inner = rhs.trim_start_matches('{').trim_end_matches('}').trim();
                    if !inner.is_empty() {
                        let count = inner.split(',').count();
                        env.arrays.insert(name, count);
                    }
                } else if rhs == "nil" {
                    env.nullability.insert(name.clone(), NullState::MaybeNil);
                    env.types.insert(name, LuaType::Nil);
                } else if rhs.starts_with('"') || rhs.starts_with('\'') {
                    env.types.insert(name.clone(), LuaType::String);
                    env.nullability.insert(name, NullState::NonNil);
                } else {
                    let iv = self.eval_interval(rhs);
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
                    if rhs == plus_one || rhs == plus_one_tight {
                        if let Some(iv) = env.ints.get_mut(name) {
                            *iv = Interval::range(iv.lo.saturating_add(1), iv.hi.saturating_add(1));
                        }
                    }
                }
            }
        }
    }

    fn eval_interval(&self, expr: &str) -> Interval {
        let expr = expr.trim();
        if let Ok(v) = expr.parse::<i128>() {
            Interval::const_val(v)
        } else {
            Interval::any()
        }
    }

    fn collect_end_block(lines: &[(usize, String)], start: usize) -> Option<usize> {
        let mut depth = 0;
        for i in (start + 1)..lines.len() {
            let t = lines[i].1.trim();
            if t == "end" || t.starts_with("end ") {
                if depth == 0 { return Some(i); }
                depth -= 1;
            } else if t.starts_with("if ") || t.starts_with("for ") || t.starts_with("while ") {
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
                if env.nullability.get(ident) == Some(&NullState::MaybeNil) || env.types.get(ident) == Some(&LuaType::Nil) {
                    self.emit(audit, line_no, "luau-nil-deref", "FAIL", format!("# on possibly-nil '{ident}'"));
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
                if env.nullability.get(ident) == Some(&NullState::MaybeNil)
                    || env.types.get(ident) == Some(&LuaType::Nil)
                {
                    self.emit(audit, line_no, "luau-nil-deref", "FAIL", format!("deref of possibly-nil '{ident}'"));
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
                let rhs = stmt[pos + op_len..].trim();
                let iv = if let Ok(v) = rhs.parse::<i128>() {
                    Some(Interval::const_val(v))
                } else if let Some(ident) = Self::extract_leading_expr(rhs) {
                    env.ints.get(ident).cloned()
                } else {
                    None
                };
                if let Some(iv) = iv {
                    if iv.contains_zero() {
                        self.emit(audit, line_no, "luau-div-by-zero", "FAIL", "division by zero or possibly-zero divisor".to_string());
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
}

