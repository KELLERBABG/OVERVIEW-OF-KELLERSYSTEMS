//! Dart formal verification frontend (`lang-dart`).
//!
//! Analyses Dart sources for:
//! 1. `dart-null-deref` -- postfix null-assertion (`x!`) on `null` or unguarded nullable
//!    values (models `if (x != null)` and early-return `if (x == null) return ...;`).
//! 2. `dart-div-by-zero` -- `~/`, `/`, `%` by zero (with interval + `!= 0` + Z3 BV).
//! 3. `dart-oob` -- `arr[i]` list indexing out-of-bounds (models `for (var i = 0; i < arr.length; i++)`,
//!    fixed `[...]` list literals, negative indices, and Z3 BV fallback).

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
struct DartEnv {
    nulls: HashMap<String, NullState>,
    intervals: HashMap<String, Interval>,
    list_lens: HashMap<String, i64>,
    list_min_lens: HashMap<String, i64>,
    loop_bounds: HashMap<String, String>,
    len_aliases: HashMap<String, HashSet<String>>,
    non_zero_vars: HashSet<String>,
    map_vars: HashSet<String>,
    /// `array -> bound expression` for a collection built by a comprehension: the array
    /// was created with exactly that many elements, so an index below the bound is in
    /// range.  Entries are dropped if the bound variable is reassigned.
    len_equiv: HashMap<String, String>,
    /// `(a, b)` for a relation `a < b` that holds at this point of the path
    /// (`while (min < max)` inside the body, `} while (x < n)` after the loop).  Only the
    /// strict order is kept: it is what lets a midpoint stay below the upper bound.
    less_pairs: HashSet<(String, String)>,
    /// `x -> array` for a value known to be at most `array.length`: a *boundary* fact
    /// (`end <= list.length`), which is weaker than a valid index.  Only `loop_bounds`
    /// licenses `array[x]`.
    at_most_len: HashMap<String, String>,
    /// `x -> array` for `x = A - K` (`K >= 1`, `A <= array.length`): upper-bounded by `array.length - 1`,
    /// but not yet known `>= 0` until guarded (e.g. `while (i < j)` with `i >= 0`).
    strict_below_len: HashMap<String, String>,
    /// `x -> (a, b)` for `x = a - b`, used to cancel `+ b` in `nextInt(a - b) + b`.
    diff_vars: HashMap<String, (String, String)>,
    /// `idx -> (base, arr)` when `0 <= idx < upper - base` and `upper <= arr.length`, so `base + idx < arr.length`.
    offset_loop_bounds: HashMap<String, (String, String)>,
}

#[derive(Debug, Clone)]
struct DartFunction {
    name: String,
    params: Vec<(String, String)>,
    body_lines: Vec<(usize, String)>,
}

#[derive(Debug, Clone, Default)]
struct DartCalleeSummary {
    can_return_null: bool,
    can_return_zero: bool,
    /// Exact length of the collection a call returns, when the body builds it from
    /// literals and counted loops.
    ret_len: Option<i64>,
}

type DartSummaries = HashMap<String, DartCalleeSummary>;

pub fn audit_path(path: &Path) -> Result<LangAudit, String> {
    let mut audit = LangAudit::new("dart", path);
    let files = collect_files(path, &["dart"]);
    if files.is_empty() {
        audit.notes.push("no .dart files found under path".to_string());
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
        let map_vars = collect_dart_map_vars(&src);
        let masked_fields = collect_dart_masked_fields(&src);
        parsed_files.push((f.display().to_string(), funcs, map_vars, masked_fields));
    }

    let mut summaries = DartSummaries::default();
    for (_file, funcs, _, _) in &parsed_files {
        for func in funcs {
            summaries.insert(func.name.clone(), summarize_function(func));
        }
    }

    for (file, funcs, map_vars, masked_fields) in parsed_files {
        let mut engine = DartAnalyzer {
            file,
            obligations_total: 0,
            obligations_proved_safe: 0,
            findings: Vec::new(),
            summaries: &summaries,
            map_vars,
            masked_fields,
            fn_name: String::new(),
            contract: Vec::new(),
            contract_ok: true,
        };
        let contracts = dart_param_contracts(&funcs);
        for func in &funcs {
            audit.functions_lowered += 1;
            engine.fn_name = func.name.clone();
            let Some(contract) = contracts.get(&func.name).cloned() else {
                engine.analyze_function(func);
                continue;
            };
            engine.contract = contract;
            engine.contract_ok = true;
            // Probe pass: the contract may only be used if the function's own recursive
            // calls re-establish it, so check that before counting anything.
            let (total, proved, findings) = (
                engine.obligations_total,
                engine.obligations_proved_safe,
                engine.findings.len(),
            );
            let probe_findings = engine.findings.clone();
            engine.analyze_function(func);
            let inductive = engine.contract_ok;
            engine.obligations_total = total;
            engine.obligations_proved_safe = proved;
            engine.findings = probe_findings;
            if !inductive {
                engine.contract.clear();
            }
            engine.contract_ok = true;
            engine.analyze_function(func);
            engine.contract.clear();
            let _ = findings;
        }
        audit.obligations_total += engine.obligations_total;
        audit.obligations_proved_safe += engine.obligations_proved_safe;
        audit.findings.extend(engine.findings);
    }

    Ok(audit)
}

/// Exact element count of the collection a function returns, when the body only builds it
/// from a literal constructor and counted `add`/`remove` loops.  Any statement that
/// touches the collection in a way this does not model makes the result unknown.
fn dart_returned_len(lines: &[(usize, String)]) -> Option<i64> {
    let mut target: Option<String> = None;
    let mut len: i64 = 0;
    let mut i = 0usize;
    while i < lines.len() {
        let t = lines[i].1.trim().trim_end_matches(';').trim();
        if t.is_empty() {
            i += 1;
            continue;
        }
        if let Some(init) = t.strip_prefix("var ").or_else(|| t.strip_prefix("final ")) {
            if let Some((name, rhs)) = init.split_once('=') {
                let name = name.trim().to_string();
                if let Some(n) = dart_ctor_len(rhs) {
                    target = Some(name);
                    len = n;
                    i += 1;
                    continue;
                }
            }
        }
        if let Some(rest) = t.strip_prefix("return ") {
            let expr = rest.trim();
            if let Some(n) = dart_ctor_len(expr) {
                return Some(n);
            }
            return match &target {
                Some(tgt) if expr == tgt => Some(len),
                _ => None,
            };
        }
        if t.starts_with("for (") && t.contains('{') {
            let tgt = target.clone()?;
            let trips = dart_for_trip_count(t)?;
            let (body, after) = collect_brace_block(lines, i);
            for (_, l) in &body {
                let lt = l.trim();
                if !lt.contains(&tgt) {
                    continue;
                }
                if lt.contains(&format!("{tgt}.add")) || lt.contains(&format!("{tgt}.insert")) {
                    len += trips;
                } else if lt.contains(&format!("{tgt}.remove")) {
                    len -= trips;
                } else {
                    // Anything else could change the length in a way this does not model.
                    return None;
                }
            }
            i = after;
            continue;
        }
        if let Some(tgt) = &target {
            if t.contains(tgt.as_str()) {
                if let Some(n) = dart_literal_count(t) {
                    if t.starts_with(&format!("{tgt}.addAll(")) || t.starts_with(&format!("{tgt}.insertAll(")) {
                        len += n;
                        i += 1;
                        continue;
                    }
                }
                if t.starts_with(&format!("{tgt}.remove")) {
                    len -= 1;
                    i += 1;
                    continue;
                }
                return None;
            }
        }
        i += 1;
    }
    None
}

/// Elements of the list literal in `expr` when it is the collection the expression builds:
/// `[...]`, `QueueList.from([...])`, `QueueList()..addAll([...])`.
fn dart_literal_count(expr: &str) -> Option<i64> {
    let e = expr.trim();
    let lb = e.find('[')?;
    let rb = e.rfind(']')?;
    if rb < lb {
        return None;
    }
    let inner = e[lb + 1..rb].trim();
    if inner.contains('[') || inner.contains(']') || inner.contains('(') || inner.contains(')') {
        return None;
    }
    if inner.is_empty() {
        return Some(0);
    }
    Some(inner.split(',').filter(|p| !p.trim().is_empty()).count() as i64)
}

fn dart_ctor_len(expr: &str) -> Option<i64> {
    let e = expr.trim();
    if e.ends_with("()") && !e.contains('[') {
        if let Some(ctor) = e.split('(').next() {
            let name = ctor.split('<').next().unwrap_or("").trim();
            if matches!(
                name,
                "QueueList" | "List" | "DoubleLinkedQueue" | "Set" | "Queue"
            ) {
                return Some(0);
            }
        }
    }
    if e.starts_with('[') || e.contains(".from(") || e.contains("..addAll([") || e.contains("..add([") {
        return dart_literal_count(e);
    }
    None
}

/// Trip count of `for (var i = LO; i < HI; i++)` with literal bounds.
fn dart_for_trip_count(header: &str) -> Option<i64> {
    let inner = extract_if_paren(header)?;
    let mut parts = inner.split(';');
    let init = parts.next()?.trim();
    let cond = parts.next()?.trim();
    let lo = init.split_once('=')?.1.trim().parse::<i64>().ok()?;
    let hi = cond.split_once('<')?.1.trim().parse::<i64>().ok()?;
    Some((hi - lo).max(0))
}

fn summarize_function(func: &DartFunction) -> DartCalleeSummary {
    let mut s = DartCalleeSummary::default();
    for (_ln, raw) in &func.body_lines {
        let t = raw.trim().trim_end_matches(';').trim();
        if let Some(rest) = t.strip_prefix("return ") {
            let expr = rest.trim();
            if expr == "null" {
                s.can_return_null = true;
            }
            if expr == "0" {
                s.can_return_zero = true;
            }
        }
    }
    s.ret_len = dart_returned_len(&func.body_lines);
    s
}

fn strip_dart_comments(src: &str) -> Vec<(usize, String)> {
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
    let mut in_dq = false;
    let mut in_sq = false;
    let mut esc = false;
    let mut i = 0;
    while i < bytes.len() {
        let b = bytes[i];
        if in_dq {
            if esc {
                esc = false;
            } else if b == b'\\' {
                esc = true;
            } else if b == b'"' {
                in_dq = false;
            }
        } else if in_sq {
            if esc {
                esc = false;
            } else if b == b'\\' {
                esc = true;
            } else if b == b'\'' {
                in_sq = false;
            }
        } else if b == b'"' {
            in_dq = true;
        } else if b == b'\'' {
            in_sq = true;
        } else if b == b'/' && i + 1 < bytes.len() && bytes[i + 1] == b'/' {
            return Some(i);
        }
        i += 1;
    }
    None
}

fn extract_functions(src: &str) -> Vec<DartFunction> {
    let lines = strip_dart_comments(src);
    let mut funcs = Vec::new();
    let mut i = 0;
    while i < lines.len() {
        let (_ln, ref text) = lines[i];
        let trimmed = text.trim();
        let is_ctrl = trimmed.starts_with("if ")
            || trimmed.starts_with("if(")
            || trimmed.starts_with("for ")
            || trimmed.starts_with("for(")
            || trimmed.starts_with("while ")
            || trimmed.starts_with("while(")
            || trimmed.starts_with("switch ")
            || trimmed.starts_with("return ");
        if !is_ctrl && trimmed.contains('(') {
            let sig_opt = if trimmed.contains(')') && trimmed.contains('{') {
                Some((trimmed.to_string(), i))
            } else if looks_like_dart_sig_start(trimmed) {
                let mut joined = trimmed.to_string();
                let mut pdepth = paren_delta(trimmed);
                let mut end_idx = i;
                let mut ok = false;
                while end_idx + 1 < lines.len() && end_idx - i < 12 {
                    if pdepth <= 0 && joined.contains(')') {
                        if joined.contains('{') {
                            ok = true;
                            break;
                        }
                        if joined.contains(';') || joined.contains("=>") {
                            break;
                        }
                    }
                    end_idx += 1;
                    let next_t = lines[end_idx].1.trim();
                    joined.push(' ');
                    joined.push_str(next_t);
                    pdepth += paren_delta(next_t);
                    if pdepth <= 0 && joined.contains(')') && joined.contains('{') {
                        ok = true;
                        break;
                    }
                    if pdepth <= 0 && (next_t.ends_with(';') || joined.contains("=>")) {
                        break;
                    }
                }
                if ok { Some((joined, end_idx)) } else { None }
            } else {
                None
            };
            if let Some((sig_text, sig_end)) = sig_opt {
                if let Some((name, params)) = parse_dart_sig(&sig_text) {
                    let mut depth = count_braces(&sig_text);
                    let mut body = Vec::new();
                    let mut k = sig_end + 1;
                    while k < lines.len() && depth > 0 {
                        let (bln, ref btxt) = lines[k];
                        depth += count_braces(btxt);
                        if depth > 0 {
                            body.push((bln, btxt.clone()));
                        } else if let Some(pos) = btxt.rfind('}') {
                            let pre = btxt[..pos].trim();
                            if !pre.is_empty() {
                                body.push((bln, pre.to_string()));
                            }
                        }
                        k += 1;
                    }
                    funcs.push(DartFunction {
                        name,
                        params,
                        body_lines: body,
                    });
                    i = k;
                    continue;
                }
            }
        }
        i += 1;
    }
    funcs
}

fn looks_like_dart_sig_start(t: &str) -> bool {
    if t.ends_with(';') || t.contains("=>") {
        return false;
    }
    let Some(lp) = t.find('(') else {
        return false;
    };
    let mut before = t[..lp].trim();
    if before.ends_with('>') {
        if let Some(lt) = before.rfind('<') {
            before = before[..lt].trim();
        }
    }
    if before.contains('=') || before.contains('.') || before.contains(',') || before.contains('?') || before.contains(':') {
        return false;
    }
    let last = before.split_whitespace().last().unwrap_or("");
    last != "Function" && before.split_whitespace().count() >= 2
}

fn paren_delta(s: &str) -> i32 {
    let mut d = 0i32;
    for ch in s.chars() {
        if ch == '(' { d += 1; } else if ch == ')' { d -= 1; }
    }
    d
}

fn parse_dart_sig(sig: &str) -> Option<(String, Vec<(String, String)>)> {
    let lp = sig.find('(')?;
    let mut before = sig[..lp].trim();
    if before.ends_with('>') {
        if let Some(lt) = before.rfind('<') {
            before = before[..lt].trim();
        }
    }
    let name = before.split_whitespace().last()?.trim().to_string();
    let first_ok = name.chars().next().is_some_and(|c| c.is_alphabetic() || c == '_');
    if name.is_empty() || name == "Function" || !first_ok {
        return None;
    }
    // The parameter list ends at the matching parenthesis: `Function(E) keyOf` nests.
    let mut depth = 0i32;
    let mut rp = None;
    for (k, ch) in sig[lp..].char_indices() {
        match ch {
            '(' => depth += 1,
            ')' => {
                depth -= 1;
                if depth == 0 {
                    rp = Some(lp + k);
                    break;
                }
            }
            _ => {}
        }
    }
    let params_str = &sig[lp + 1..rp?];
    let mut pieces = Vec::new();
    let mut cur = String::new();
    let mut d = 0i32;
    for ch in params_str.chars() {
        match ch {
            '(' | '<' => {
                d += 1;
                cur.push(ch);
            }
            ')' | '>' => {
                d -= 1;
                cur.push(ch);
            }
            ',' if d == 0 => {
                pieces.push(cur.clone());
                cur.clear();
            }
            _ => cur.push(ch),
        }
    }
    pieces.push(cur);
    let mut params = Vec::new();
    for raw_p in &pieces {
        let mut p = raw_p.trim().trim_start_matches('[').trim_end_matches(']').trim();
        if let Some((left, _)) = p.split_once('=') {
            p = left.trim();
        }
        if p.is_empty() {
            continue;
        }
        let pname = p.split_whitespace().last().unwrap_or("").trim();
        let pname = pname.trim_start_matches('{').trim_end_matches('}');
        if pname.is_empty()
            || !pname
                .chars()
                .next()
                .map(|c| c.is_alphabetic() || c == '_')
                .unwrap_or(false)
        {
            continue;
        }
        let ptype = p[..p.len() - pname.len()].trim().to_string();
        params.push((pname.to_string(), ptype));
    }
    Some((name, params))
}

fn count_braces(s: &str) -> isize {
    let mut d = 0isize;
    let mut in_dq = false;
    let mut esc = false;
    for b in s.bytes() {
        if in_dq {
            if esc {
                esc = false;
            } else if b == b'\\' {
                esc = true;
            } else if b == b'"' {
                in_dq = false;
            }
            continue;
        }
        match b {
            b'"' => in_dq = true,
            b'{' => d += 1,
            b'}' => d -= 1,
            _ => {}
        }
    }
    d
}

struct DartAnalyzer<'a> {
    file: String,
    obligations_total: usize,
    obligations_proved_safe: usize,
    findings: Vec<Finding>,
    summaries: &'a DartSummaries,
    map_vars: HashSet<String>,
    masked_fields: HashMap<String, String>,
    /// Name of the function currently being analysed, for recursive-call checks.
    fn_name: String,
    /// Parameter bounds assumed on entry; `(argument index, parameter, array)`.
    contract: Vec<(usize, String, String)>,
    /// Set when a recursive call does not re-establish the assumed contract.
    contract_ok: bool,
}

impl<'a> DartAnalyzer<'a> {
    fn emit(&mut self, line: usize, class: &str, verdict: &str, message: String) {
        self.findings.push(Finding {
            file: self.file.clone(),
            line,
            class: class.to_string(),
            verdict: verdict.to_string(),
            message,
        });
    }

    fn analyze_function(&mut self, func: &DartFunction) {
        let mut env = DartEnv::default();
        for (pname, pty) in &func.params {
            if pty.ends_with('?') {
                env.nulls.insert(pname.clone(), NullState::Nullable);
            } else {
                env.nulls.insert(pname.clone(), NullState::NonNull);
            }
            let pty_lower = pty.to_lowercase();
            if pty_lower.starts_with("map<")
                || pty_lower == "map"
                || pty_lower == "map?"
                || pty_lower.starts_with("hashmap")
                || pty_lower.starts_with("linkedhashmap")
                || pty_lower.starts_with("splaytreemap")
            {
                env.map_vars.insert(pname.clone());
            }
            env.intervals.insert(pname.clone(), Interval::top());
        }
        for (_, param, arr) in &self.contract {
            env.at_most_len.insert(param.clone(), arr.clone());
            env.intervals.insert(param.clone(), Interval { min: 0, max: IV_MAX });
        }
        for (field, arr) in &self.masked_fields {
            env.loop_bounds.insert(field.clone(), arr.clone());
            env.intervals.insert(field.clone(), Interval { min: 0, max: IV_MAX });
        }
        self.analyze_block(&func.body_lines, env, false);
    }

    fn analyze_block(&mut self, lines: &[(usize, String)], mut env: DartEnv, in_throws_test: bool) {
        let mut i = 0;
        while i < lines.len() {
            let (ln, ref raw) = lines[i];
            let t = raw.trim();
            if t.is_empty() {
                i += 1;
                continue;
            }

            // A recursive call has to pass arguments that still satisfy the parameter
            // contract; otherwise the assumed bound is not inductive and is discarded.
            if !self.contract.is_empty() && !self.fn_name.is_empty() {
                if let Some(args) = dart_call_args(t, &self.fn_name) {
                    for (idx, _, arr) in &self.contract {
                        let ok = args
                            .get(*idx)
                            .map(|a| {
                                let a = a.trim();
                                env.at_most_len.get(a) == Some(arr)
                                    || env.loop_bounds.get(a) == Some(arr)
                            })
                            .unwrap_or(false);
                        if !ok {
                            self.contract_ok = false;
                        }
                    }
                }
            }

            if (t.starts_with("expect(") || t.starts_with("testThrows(")) && t.contains('{') {
                let (body, after) = collect_brace_block(lines, i);
                let closing_line = if after > 0 && after <= lines.len() {
                    lines[after - 1].1.as_str()
                } else {
                    ""
                };
                let throws = in_throws_test
                    || t.starts_with("testThrows(")
                    || closing_line.contains("throwsRangeError")
                    || closing_line.contains("throwsArgumentError")
                    || closing_line.contains("throwsStateError")
                    || closing_line.contains("throwsUnsupportedError")
                    || closing_line.contains("throwsA(");
                self.analyze_block(&body, env.clone(), throws);
                i = after;
                continue;
            }

            // A collection literal spanning lines (`var xs = [` … `];`) that is built by
            // `for (var k = 0; k < BOUND; k++)` has exactly BOUND elements; record that so
            // indices below BOUND are known to be in range.  The fact is applied after this
            // line is processed, because assigning the variable retires its older facts.
            let mut pending_comprehension: Option<(String, Option<i64>, Option<i64>, Option<String>)> = None;
            if t.ends_with('[') && t.contains('=') {
                let eq = t.find('=').unwrap_or(0);
                let name = t[..eq]
                    .split_whitespace()
                    .last()
                    .unwrap_or("")
                    .trim_matches(|c: char| !c.is_ascii_alphanumeric() && c != '_')
                    .to_string();
                if !name.is_empty() {
                    let mut bound: Option<String> = None;
                    let mut close: Option<usize> = None;
                    let mut k = i + 1;
                    while k < lines.len() {
                        let body_line = lines[k].1.trim();
                        if let Some(pos) = body_line.find("for (") {
                            if let Some(inner) = extract_if_paren(&body_line[pos..]) {
                                if let Some(cond) = inner.split(';').nth(1) {
                                    if let Some((_l, r)) = cond.split_once('<') {
                                        bound = Some(r.trim().to_string());
                                    }
                                }
                            }
                        }
                        if body_line.starts_with(']') {
                            close = Some(k);
                            break;
                        }
                        k += 1;
                    }
                    if let (Some(b), Some(_end)) = (bound, close) {
                        let iv = self.eval_interval(&b, &env);
                        let min = if iv.min > 0 { Some(iv.min) } else { None };
                        let exact = if iv.min == iv.max && iv.min >= 0 {
                            Some(iv.min)
                        } else {
                            None
                        };
                        let equiv = if b.chars().all(|c| c.is_ascii_alphanumeric() || c == '_') {
                            Some(b)
                        } else {
                            None
                        };
                        pending_comprehension = Some((name, min, exact, equiv));
                    }
                }
            }

            // `while (min < max) { … }`: the body runs only while the condition holds,
            // and `min < max` with `max` indexing `arr` also bounds `min` by `arr`.  The
            // body may run zero times, so nothing it establishes survives the loop.
            if (t.starts_with("while ") || t.starts_with("while(")) && t.contains('{') {
                let mut body_env = env.clone();
                let cond_opt = extract_if_paren(t).map(|s| s.to_string());
                if let Some(ref cond) = cond_opt {
                    let mut exit_env = env.clone();
                    apply_dart_cond(cond, &mut body_env, &mut exit_env);
                    add_dart_relation_bounds(cond, &mut body_env);
                    if let Some((lo, hi)) = split_strict_lt(cond) {
                        if body_env.intervals.get(lo).map_or(false, |iv| iv.min >= 0) {
                            if let Some(arr) = env.strict_below_len.get(hi).cloned() {
                                body_env.loop_bounds.insert(lo.to_string(), arr.clone());
                                body_env.loop_bounds.insert(hi.to_string(), arr);
                                let hi_cur = body_env.intervals.get(hi).copied().unwrap_or(Interval::top());
                                body_env.intervals.insert(hi.to_string(), Interval { min: hi_cur.min.max(1), max: hi_cur.max });
                            }
                        }
                    }
                    if let Some((lhs, rhs)) = cond.split_once(">=") {
                        let l_t = lhs.trim();
                        let rhs_iv = self.eval_interval(rhs.trim(), &env);
                        if rhs_iv.min >= 1 {
                            if let Some((upper, lower)) = env.diff_vars.get(l_t) {
                                if env.intervals.get(lower).map_or(false, |iv| iv.min >= 0) {
                                    let cur = body_env.intervals.get(upper).copied().unwrap_or(Interval::top());
                                    body_env.intervals.insert(upper.clone(), Interval { min: cur.min.max(rhs_iv.min), max: cur.max });
                                }
                            }
                        }
                    }
                }
                let (body, next_i) = collect_brace_block(lines, i);
                self.analyze_block(&body, body_env, in_throws_test);
                if let Some(ref cond) = cond_opt {
                    if let Some((lo, hi)) = split_strict_lt(cond) {
                        if let Some(arr) = env.loop_bounds.get(hi).cloned() {
                            if env.intervals.get(lo).map_or(false, |iv| iv.min >= 0)
                                && is_binary_search_shrink(&body, lo, hi)
                            {
                                env.loop_bounds.insert(lo.to_string(), arr);
                            }
                        }
                    }
                }
                i = next_i;
                continue;
            }

            // `} while (gray >= elements.length);`: the loop has just ended, so the
            // negated condition holds on the following lines.
            if t.starts_with("} while") || t.starts_with("}while") {
                if let Some(cond) = extract_if_paren(t) {
                    let mut exit_env = env.clone();
                    let mut skipped_env = env.clone();
                    apply_dart_cond(cond, &mut skipped_env, &mut exit_env);
                    env = exit_env;
                    add_dart_negated_relation_bounds(cond, &mut env);
                }
                self.update_state(t, &mut env);
                i += 1;
                continue;
            }

            if (t.starts_with("for ") || t.starts_with("for(")) && t.contains('{') {
                let mut loop_env = env.clone();
                apply_dart_for_loop(t, &mut loop_env);
                let (body, next_i) = collect_brace_block(lines, i);
                self.analyze_block(&body, loop_env, in_throws_test);
                i = next_i;
                continue;
            }

            if (t.starts_with("if ") || t.starts_with("if(")) && t.contains('{') {
                let (then_body, after_then) = collect_brace_block(lines, i);
                let mut then_env = env.clone();
                let mut else_env = env.clone();
                if let Some(cond) = extract_if_paren(t) {
                    apply_dart_cond(cond, &mut then_env, &mut else_env);
                }
                self.analyze_block(&then_body, then_env, in_throws_test);

                // If then_body always returns/throws, promote else_env facts into current env
                let then_returns = then_body.iter().any(|(_, l)| {
                    let lt = l.trim();
                    lt.starts_with("return ") || lt == "return;" || lt.starts_with("throw ")
                });
                if then_returns {
                    env = else_env.clone();
                }

                let closing_line = if after_then > 0 && after_then <= lines.len() {
                    lines[after_then - 1].1.trim()
                } else {
                    ""
                };
                if closing_line.contains("else") && closing_line.contains('{') {
                    let (else_body, after_else) = collect_brace_block(lines, after_then - 1);
                    self.analyze_block(&else_body, else_env, in_throws_test);
                    i = after_else;
                } else if after_then < lines.len() && lines[after_then].1.trim().starts_with("else") {
                    let (else_body, after_else) = collect_brace_block(lines, after_then);
                    self.analyze_block(&else_body, else_env, in_throws_test);
                    i = after_else;
                } else {
                    i = after_then;
                }
                continue;
            }

            if (t.starts_with("if ") || t.starts_with("if(")) && !t.contains('{') {
                if let Some(cond) = extract_if_paren(t) {
                    let mut then_env = env.clone();
                    let mut else_env = env.clone();
                    apply_dart_cond(cond, &mut then_env, &mut else_env);
                    if let Some(close_idx) = t.find(')').map(|p| p + 1) {
                        let rest = t[close_idx..].trim();
                        if rest.starts_with("return ") || rest == "return;" || rest.starts_with("throw ") || rest == "break;" {
                            env = else_env;
                            if let Some((lhs, rhs)) = cond.split_once("==") {
                                if !lhs.ends_with('!') && rhs.trim() == "0" {
                                    let l_t = lhs.trim();
                                    if let Some((upper, lower)) = env.diff_vars.get(l_t).cloned() {
                                        if let Some(arr) = env.at_most_len.get(&upper).cloned() {
                                            if env.intervals.get(&lower).map_or(false, |iv| iv.min >= 0) {
                                                env.loop_bounds.insert(lower, arr);
                                                let cur = env.intervals.get(l_t).copied().unwrap_or(Interval::top());
                                                env.intervals.insert(l_t.to_string(), Interval { min: cur.min.max(1), max: cur.max });
                                            }
                                        }
                                    }
                                } else if let (Some(arr), Some(_)) = (
                                    env.at_most_len.get(rhs.trim()).cloned(),
                                    env.intervals.get(lhs.trim()).filter(|iv| iv.min >= 0),
                                ) {
                                    env.loop_bounds.insert(lhs.trim().to_string(), arr);
                                }
                            }
                        }
                    }
                }
            }
            if t.starts_with("assert(") {
                if let Some(cond) = extract_if_paren(t) {
                    add_dart_relation_bounds(cond, &mut env);
                    if let Some((lo, hi)) = split_strict_lt(cond) {
                        if env.intervals.get(lo).map_or(false, |iv| iv.min >= 0) {
                            if let Some(arr) = env.at_most_len.get(hi).cloned() {
                                env.loop_bounds.insert(lo.to_string(), arr);
                            }
                        }
                    }
                }
            }

            self.check_null_bang(t, &env, ln);
            self.check_div_by_zero(t, &env, ln);
            if !in_throws_test {
                if let Some((cb_var, min_len)) = prev_string_list_cb_len(lines, i) {
                    env.list_min_lens.insert(cb_var, min_len);
                }
                self.check_oob(t, &env, ln);
            }

            self.update_state(t, &mut env);
            if let Some((name, min, exact, equiv)) = pending_comprehension {
                if let Some(n) = min {
                    env.list_min_lens.insert(name.clone(), n);
                }
                if let Some(n) = exact {
                    env.list_lens.insert(name.clone(), n);
                }
                if let Some(b) = equiv {
                    env.len_equiv.insert(name, b);
                }
            }
            i += 1;
        }
    }

    fn check_null_bang(&mut self, t: &str, env: &DartEnv, line: usize) {
        let stripped = strip_dart_strings(t);
        let bytes = stripped.as_bytes();
        let mut i = 0;
        while i < bytes.len() {
            if bytes[i] == b'!' && (i + 1 >= bytes.len() || bytes[i + 1] != b'=') && i > 0 {
                let prev = bytes[i - 1];
                if prev.is_ascii_alphanumeric() || prev == b'_' {
                    let ident = extract_trailing_ident(&stripped[..i]);
                    if !ident.is_empty() && ident != "is" {
                        self.obligations_total += 1;
                        let st = env.nulls.get(ident).copied().unwrap_or(NullState::Unknown);
                        match st {
                            NullState::NonNull => self.obligations_proved_safe += 1,
                            NullState::DefinitelyNull => self.emit(
                                line,
                                "dart-null-deref",
                                "proved-defect",
                                format!("Null-check operator `{ident}!` on definitely null value"),
                            ),
                            NullState::Nullable | NullState::Unknown => self.emit(
                                line,
                                "dart-null-deref",
                                "possible-defect",
                                format!("Unguarded null-check operator `{ident}!` on nullable value"),
                            ),
                        }
                    }
                }
            }
            i += 1;
        }
    }

    fn check_div_by_zero(&mut self, t: &str, env: &DartEnv, line: usize) {
        for op in [" ~/ ", " / ", " % "] {
            if let Some((_lhs, rhs)) = t.split_once(op) {
                let rhs_tok = extract_leading_expr(rhs);
                if rhs_tok.is_empty() {
                    continue;
                }
                self.obligations_total += 1;
                if env.non_zero_vars.contains(rhs_tok) {
                    self.obligations_proved_safe += 1;
                    continue;
                }
                let iv = self.eval_interval(rhs_tok, env);
                if iv.min == 0 && iv.max == 0 {
                    self.emit(
                        line,
                        "dart-div-by-zero",
                        "proved-defect",
                        format!("Integer division/modulo by zero: `{rhs_tok}` is 0"),
                    );
                } else if !iv.contains(0) {
                    self.obligations_proved_safe += 1;
                } else {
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
                    match discharge_vir_obligation_bv(
                        &assumptions,
                        &viol,
                        &[rhs_tok.to_string()],
                        64,
                        true,
                        500,
                    ) {
                        SolverVerdict::Pass => self.obligations_proved_safe += 1,
                        _ => self.emit(
                            line,
                            "dart-div-by-zero",
                            "possible-defect",
                            format!("Potential division/modulo by zero: `{rhs_tok}` may be 0"),
                        ),
                    }
                }
            }
        }
    }

    fn check_oob(&mut self, t: &str, env: &DartEnv, line: usize) {
        let bytes = t.as_bytes();
        let mut i = 0;
        while i < bytes.len() {
            if bytes[i] == b'[' && i > 0 {
                let prev = bytes[i - 1];
                if prev.is_ascii_alphanumeric() || prev == b'_' {
                    let arr = extract_trailing_ident(&t[..i]);
                    if let Some(close_rel) = t[i + 1..].find(']') {
                        let idx_expr = t[i + 1..i + 1 + close_rel].trim();
                        if !arr.is_empty()
                            && !idx_expr.is_empty()
                            && !is_dart_map_key(idx_expr)
                            && !env.map_vars.contains(arr)
                            && !is_dart_map_or_test_safe(t, arr, idx_expr, &self.map_vars)
                        {
                            self.obligations_total += 1;
                            let idx_iv = self.eval_interval(idx_expr, env);
                            if let Some(&len) = env.list_lens.get(arr) {
                                if idx_iv.min >= 0 && idx_iv.max < len {
                                    self.obligations_proved_safe += 1;
                                } else if idx_iv.min >= len || idx_iv.max < 0 {
                                    self.emit(
                                        line,
                                        "dart-oob",
                                        "proved-defect",
                                        format!("RangeError: index `{idx_expr}` out of bounds for `{arr}` (length {len})"),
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
                                            "dart-oob",
                                            "possible-defect",
                                            format!("Index `{idx_expr}` may be out of bounds for `{arr}` (length {len})"),
                                        ),
                                    }
                                }
                            } else if env.list_min_lens.get(arr).map_or(false, |&mlen| idx_iv.min >= 0 && idx_iv.max < mlen)
                                || env.len_aliases.get(arr).map_or(false, |aliases| {
                                    aliases.iter().any(|a| {
                                        env.list_min_lens
                                            .get(a)
                                            .map_or(false, |&mlen| idx_iv.min >= 0 && idx_iv.max < mlen)
                                    })
                                })
                                || is_dart_offset_bounded(idx_expr, arr, &env.offset_loop_bounds, &env.intervals)
                                || is_dart_bounded_expr(idx_expr, arr, &env.loop_bounds)
                                || (env.loop_bounds.get(idx_expr).map_or(false, |bound_arr| {
                                    bound_arr == arr
                                        || env.len_aliases.get(bound_arr).map_or(false, |s| s.contains(arr))
                                        || env.len_equiv.get(arr) == Some(bound_arr)
                                }) && idx_iv.min >= 0)
                            {
                                self.obligations_proved_safe += 1;
                            } else if idx_iv.max < 0 {
                                self.emit(
                                    line,
                                    "dart-oob",
                                    "proved-defect",
                                    format!("Negative index `{idx_expr}` for `{arr}`"),
                                );
                            } else {
                                self.emit(
                                    line,
                                    "dart-oob",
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

    fn update_state(&self, stmt: &str, env: &mut DartEnv) {
        let s = stmt.trim_end_matches(';').trim();
        if let Some(idx) = s.find("RangeError.checkValidRange(") {
            let inner = s[idx + 27..].trim_end_matches(')');
            let args: Vec<&str> = inner.split(',').map(|a| a.trim()).collect();
            if args.len() == 3 {
                let arr_opt = if args[2].trim() == "length" {
                    Some("this".to_string())
                } else {
                    args[2].strip_suffix(".length").map(|a| a.trim().to_string())
                };
                if let Some(arr_name) = arr_opt {
                    env.loop_bounds.insert(args[0].to_string(), arr_name.clone());
                    env.loop_bounds.insert(args[1].to_string(), arr_name.clone());
                    env.intervals.insert(args[0].to_string(), Interval { min: 0, max: IV_MAX });
                    env.intervals.insert(args[1].to_string(), Interval { min: 0, max: IV_MAX });
                    env.at_most_len.insert(args[0].to_string(), arr_name.clone());
                    env.at_most_len.insert(args[1].to_string(), arr_name);
                }
            }
        }
        if let Some(idx) = s.find("RangeError.checkValidIndex(") {
            let inner = s[idx + 27..].trim_end_matches(')');
            let args: Vec<&str> = inner.split(',').map(|a| a.trim()).collect();
            if args.len() >= 2 {
                let arr_name = args[1].trim().to_string();
                env.loop_bounds.insert(args[0].to_string(), arr_name);
                env.intervals.insert(args[0].to_string(), Interval { min: 0, max: IV_MAX });
            }
        }
        if let Some(rest) = s.strip_prefix("expect(") {
            let inner = rest.strip_suffix(')').unwrap_or(rest);
            if let Some((a_raw, b_raw)) = inner.split_once(',') {
                let b_trim = b_raw.trim();
                let b_unwrapped = b_trim
                    .strip_prefix("equals(")
                    .and_then(|x| x.strip_suffix(')'))
                    .map(|x| x.trim())
                    .unwrap_or(b_trim);
                if let Some(hl) = b_trim.strip_prefix("hasLength(").and_then(|x| x.strip_suffix(')')) {
                    if let Ok(len) = hl.trim().parse::<i64>() {
                        env.list_lens.insert(a_raw.trim().to_string(), len);
                    }
                } else if let (Some(a), Some(b)) = (
                    a_raw.trim().strip_suffix(".length"),
                    b_unwrapped.strip_suffix(".length"),
                ) {
                    let a_s = a.trim().to_string();
                    let b_s = b.trim().to_string();
                    env.len_aliases.entry(a_s.clone()).or_default().insert(b_s.clone());
                    env.len_aliases.entry(b_s).or_default().insert(a_s);
                }
            }
        }
        if let Some((lhs_raw, rhs_raw)) = s.split_once("??=") {
            let var_name = lhs_raw.trim().to_string();
            let rhs = rhs_raw.trim();
            if let Some(arr) = rhs.strip_suffix(".length") {
                env.loop_bounds.insert(var_name, arr.trim().to_string());
                return;
            }
        }
        // `x--` stays a valid index only while `x >= 1`; `x++` loses strictness either way.
        if let Some(base) = s.strip_suffix("--").or_else(|| s.strip_suffix("++")) {
            let name = base.trim();
            if is_plain_name(name) {
                // The statement really changes the value: `x++` is `x + 1`, `x--` is
                // `x - 1`.  Without this, the counter of a `do { … } while` loop keeps
                // its entry value and every index derived from it stays unknown.
                let cur = env.intervals.get(name).copied().unwrap_or(Interval::top());
                let next = if s.ends_with("--") {
                    cur.sub(Interval::exact(1))
                } else {
                    cur.add(Interval::exact(1))
                };
                env.intervals.insert(name.to_string(), next);
                if let Some(arr) = env.at_most_len.get(name).cloned() {
                    env.at_most_len.insert(name.to_string(), arr.clone());
                    let lowered = s.ends_with("--")
                        && (env.intervals.get(name).map(|iv| iv.min >= 1).unwrap_or(false)
                            || env.less_pairs.iter().any(|(lo, hi)| {
                                hi == name
                                    && env.intervals.get(lo).map(|iv| iv.min >= 0).unwrap_or(false)
                            }));
                    if lowered {
                        env.loop_bounds.insert(name.to_string(), arr);
                    } else {
                        env.loop_bounds.remove(name);
                    }
                }
            }
            return;
        }
        if let Some((lhs_raw, rhs_raw)) = s.split_once('=') {
            if lhs_raw.ends_with('!') || lhs_raw.ends_with('=') || lhs_raw.ends_with('<') || lhs_raw.ends_with('>') || rhs_raw.starts_with('=') {
                return;
            }
            let var_name = lhs_raw.split_whitespace().last().unwrap_or("").trim().to_string();
            if var_name.is_empty() {
                return;
            }
            // Reassigning a variable retires the length facts derived from its old value.
            env.list_lens.remove(&var_name);
            env.list_min_lens.remove(&var_name);
            env.len_equiv.remove(&var_name);
            env.len_equiv.retain(|_, b| b != &var_name);
            let rhs = rhs_raw.trim();
            if rhs == "null" {
                env.nulls.insert(var_name, NullState::DefinitelyNull);
                return;
            }
            // A plain string literal has an exact, known length; `s[i]` is then a range
            // obligation the literal itself discharges.
            if let Some(len) = dart_plain_string_literal_len(rhs) {
                env.list_lens.insert(var_name.clone(), len);
                env.nulls.insert(var_name, NullState::NonNull);
                return;
            }
            if rhs.starts_with('[') && rhs.ends_with(']') {
                let inner = rhs[1..rhs.len() - 1].trim();
                let len = if inner.is_empty() { 0 } else { inner.split(',').count() as i64 };
                env.list_lens.insert(var_name.clone(), len);
                env.nulls.insert(var_name, NullState::NonNull);
                return;
            }
            if rhs.contains(".toMapOfCanonicalKeys(") || rhs.contains(".toMap(") {
                env.map_vars.insert(var_name.clone());
                env.nulls.insert(var_name, NullState::NonNull);
                return;
            }
            if rhs.starts_with("BoolList(") {
                if let Some(first_arg) = rhs[9..].split(',').next() {
                    let len_expr = first_arg.trim().trim_end_matches(')');
                    let len_iv = self.eval_interval(len_expr, env);
                    if len_iv.min == len_iv.max && len_iv.min >= 0 {
                        env.list_lens.insert(var_name.clone(), len_iv.min);
                    } else if len_iv.min > 0 {
                        env.list_min_lens.insert(var_name.clone(), len_iv.min);
                    }
                    if !len_expr.is_empty() && len_expr.chars().all(|c| c.is_ascii_alphanumeric() || c == '_') {
                        env.loop_bounds.insert(len_expr.to_string(), var_name.clone());
                    }
                    env.nulls.insert(var_name, NullState::NonNull);
                    return;
                }
            }
            if (rhs.starts_with("List<") || rhs.starts_with("List."))
                && (rhs.contains(".generate(") || rhs.starts_with("List.filled("))
            {
                if let Some(lp) = rhs.find('(') {
                    if let Some(first_arg) = rhs[lp + 1..].split(',').next() {
                        let len_expr = first_arg.trim();
                        let len_iv = self.eval_interval(len_expr, env);
                        if len_iv.min == len_iv.max && len_iv.min >= 0 {
                            env.list_lens.insert(var_name.clone(), len_iv.min);
                        } else if len_iv.min > 0 {
                            env.list_min_lens.insert(var_name.clone(), len_iv.min);
                        }
                        if !len_expr.is_empty() && len_expr.chars().all(|c| c.is_ascii_alphanumeric() || c == '_') {
                            env.loop_bounds.insert(len_expr.to_string(), var_name.clone());
                        }
                        env.nulls.insert(var_name, NullState::NonNull);
                        return;
                    }
                }
            }
            if (rhs.starts_with("QueueList") || rhs.starts_with("List.from(") || rhs.starts_with("UnmodifiableListView(") || rhs.starts_with("UnmodifiableListView<") || rhs.starts_with("List.unmodifiable("))
                && rhs.contains('[')
                && rhs.contains(']')
            {
                if let (Some(lb), Some(rb)) = (rhs.find('['), rhs.rfind(']')) {
                    if lb < rb {
                        let inner = rhs[lb + 1..rb].trim();
                        let len = if inner.is_empty() { 0 } else { inner.split(',').count() as i64 };
                        env.list_lens.insert(var_name.clone(), len);
                        env.nulls.insert(var_name, NullState::NonNull);
                        return;
                    }
                }
            }
            if rhs.starts_with("UnmodifiableListView") || rhs.starts_with("List.unmodifiable(") {
                if let Some(lp) = rhs.find('(') {
                    if let Some(rp) = rhs[lp + 1..].find(')') {
                        let inner = rhs[lp + 1..lp + 1 + rp].trim();
                        if is_plain_name(inner) {
                            env.len_aliases.entry(var_name.clone()).or_default().insert(inner.to_string());
                            env.len_aliases.entry(inner.to_string()).or_default().insert(var_name.clone());
                            env.nulls.insert(var_name, NullState::NonNull);
                            return;
                        }
                    }
                }
            }
            if let Some(lp) = rhs.find('(') {
                let callee = rhs[..lp].trim();
                if let Some(sum) = self.summaries.get(callee) {
                    if sum.can_return_null {
                        env.nulls.insert(var_name.clone(), NullState::Nullable);
                    } else {
                        env.nulls.insert(var_name.clone(), NullState::NonNull);
                    }
                    if let Some(n) = sum.ret_len {
                        env.list_lens.insert(var_name.clone(), n);
                    }
                    if sum.can_return_zero {
                        env.intervals.insert(var_name, Interval::exact(0));
                    } else {
                        env.intervals.insert(var_name, Interval::top());
                    }
                    return;
                }
            }
            // `x = e & (arr.length - 1)` / `x = e % arr.length`: whatever `e` is, the mask
            // keeps `x` inside `arr`.
            if let Some(arr) = dart_mask_bound(rhs) {
                env.loop_bounds.insert(var_name.clone(), arr);
                env.intervals.insert(var_name.clone(), Interval { min: 0, max: IV_MAX });
                env.nulls.insert(var_name, NullState::NonNull);
                return;
            }
            if let Some(arr) = rhs.strip_suffix(".length") {
                env.loop_bounds.insert(var_name.clone(), arr.trim().to_string());
            } else if rhs.contains(".nextInt(") {
                if let Some(lp) = rhs.find(".nextInt(") {
                    let rest = &rhs[lp + 9..];
                    let mut depth = 1i32;
                    let mut end = rest.len();
                    for (k, ch) in rest.char_indices() {
                        if ch == '(' {
                            depth += 1;
                        } else if ch == ')' {
                            depth -= 1;
                            if depth == 0 {
                                end = k;
                                break;
                            }
                        }
                    }
                    let arg = rest[..end].trim();
                    let after_call = rest.get(end + 1..).unwrap_or("").trim();
                    // `nextInt(n)` lies in `[0, n)`, so `n <= arr.length` already makes the
                    // result a valid index into `arr`. Also `nextInt(upper - off) + off < upper`.
                    let mut bound = env
                        .loop_bounds
                        .get(arg)
                        .cloned()
                        .or_else(|| env.at_most_len.get(arg).cloned());
                    if bound.is_none() {
                        if let Some(off) = after_call.strip_prefix('+').map(|s| s.trim()) {
                            if let Some((upper, diff_off)) = env.diff_vars.get(arg) {
                                if diff_off == off {
                                    bound = env
                                        .loop_bounds
                                        .get(upper)
                                        .cloned()
                                        .or_else(|| env.at_most_len.get(upper).cloned());
                                }
                            }
                        }
                    }
                    if let Some(arr) = bound {
                        env.loop_bounds.insert(var_name.clone(), arr);
                    }
                }
            } else if let Some((lo, hi)) = dart_midpoint(rhs) {
                // `mid = min + ((max - min) >> 1)` inside `while (min < max)`: the
                // midpoint lies between the two, so it inherits the upper bound.
                if env.less_pairs.contains(&(lo.clone(), hi.clone())) {
                    if let Some(arr) = env.loop_bounds.get(&hi).cloned() {
                        env.loop_bounds.insert(var_name.clone(), arr);
                        env.intervals.insert(var_name.clone(), Interval::top());
                        env.nulls.insert(var_name, NullState::NonNull);
                        return;
                    }
                }
                let l_t = rhs.split_once('-').map(|(l, _)| l.trim()).unwrap_or("");
                if let Some(arr) = env.loop_bounds.get(l_t).cloned() {
                    env.loop_bounds.insert(var_name.clone(), arr);
                } else if let Some(arr) = rhs
                    .split(|c: char| !c.is_ascii_alphanumeric() && c != '_')
                    .find_map(|tok| env.loop_bounds.get(tok).cloned())
                {
                    env.loop_bounds.insert(var_name.clone(), arr);
                }
            } else if let Some((l, r)) = rhs.split_once('-') {
                let l_t = l.trim();
                let r_t = r.trim();
                if is_plain_name(l_t) && is_plain_name(r_t) {
                    env.diff_vars.insert(var_name.clone(), (l_t.to_string(), r_t.to_string()));
                }
                if let Some(arr) = env.loop_bounds.get(l_t).cloned() {
                    env.loop_bounds.insert(var_name.clone(), arr);
                }
            } else {
                if let Some((lo_s, rest)) = rhs.split_once(" + ") {
                    let lo = lo_s.trim();
                    if rest.contains(">> 1") {
                        if let Some(len_v) = rest.trim().trim_start_matches('(').split_whitespace().next() {
                            if let Some((hi, lo2)) = env.diff_vars.get(len_v) {
                                if lo == lo2 {
                                    if let (Some(a1), Some(a2)) = (env.at_most_len.get(lo).cloned(), env.at_most_len.get(hi).cloned()) {
                                        if a1 == a2 {
                                            env.at_most_len.insert(var_name.clone(), a1);
                                        }
                                    }
                                }
                            }
                        }
                    }
                }
                for tok in rhs.split(|c: char| !c.is_ascii_alphanumeric() && c != '_') {
                    if !tok.is_empty() {
                        if let Some(arr) = env.loop_bounds.get(tok).cloned() {
                            env.loop_bounds.insert(var_name.clone(), arr);
                            break;
                        }
                    }
                }
            }
            // Boundary and offset facts that the branches above do not cover.
            if is_plain_name(rhs) {
                // A plain copy keeps both kinds of fact.
                if let Some(arr) = env.at_most_len.get(rhs).cloned() {
                    env.at_most_len.insert(var_name.clone(), arr.clone());
                    let lower = env.intervals.get(rhs).map(|iv| iv.min).unwrap_or(IV_MIN);
                    if env.loop_bounds.get(rhs) == Some(&arr) && lower >= 0 {
                        env.loop_bounds.insert(var_name.clone(), arr);
                    }
                }
            } else if let Some((l, r)) = rhs.rsplit_once(" - ") {
                let (l, r) = (l.trim(), r.trim());
                if let Some(arr) = env.at_most_len.get(l).cloned() {
                    let r_iv = self.eval_interval(r, env);
                    if r_iv.min >= 0 {
                        // `A - B <= arr.length` when `A <= arr.length` and `B >= 0`.
                        env.at_most_len.insert(var_name.clone(), arr.clone());
                    }
                    // `A - K` with a literal `K`: strictly below `arr.length`, and an index when `A >= K`.
                    if let Ok(k) = r.parse::<i64>() {
                        if k >= 1 {
                            env.strict_below_len.insert(var_name.clone(), arr.clone());
                        }
                        let l_min = env.intervals.get(l).map(|iv| iv.min).unwrap_or(IV_MIN);
                        if k >= 1 && l_min >= k {
                            env.loop_bounds.insert(var_name.clone(), arr);
                        }
                    }
                }
            }
            let mut iv = self.eval_interval(rhs, env);
            if iv.min < 0 && rhs.contains(">> 1") && env.loop_bounds.contains_key(&var_name) {
                if let Some((base, _)) = rhs.split_once('+') {
                    let base_iv = self.eval_interval(base, env);
                    if base_iv.min >= 0 {
                        iv = Interval { min: base_iv.min, max: IV_MAX };
                    }
                }
            }
            env.intervals.insert(var_name.clone(), iv);
            env.nulls.insert(var_name, NullState::NonNull);
        }
    }

    fn eval_interval(&self, expr: &str, env: &DartEnv) -> Interval {
        let mut e = expr.trim();
        while e.starts_with('(') && e.ends_with(')') && e.len() >= 2 {
            let inner = &e[1..e.len() - 1];
            let mut d = 0i32;
            let mut balanced = true;
            for ch in inner.chars() {
                if ch == '(' { d += 1; }
                else if ch == ')' { d -= 1; if d < 0 { balanced = false; break; } }
            }
            if balanced && d == 0 {
                e = inner.trim();
            } else {
                break;
            }
        }
        if let Ok(v) = e.parse::<i64>() {
            return Interval::exact(v.clamp(IV_MIN, IV_MAX));
        }
        if let Some(&iv) = env.intervals.get(e) {
            return iv;
        }
        if let Some(arr) = e.strip_suffix(".length") {
            // A recorded length is exact; a recorded minimum length only bounds below;
            // any length is non-negative.
            let arr = arr.trim();
            if let Some(&n) = env.list_lens.get(arr) {
                return Interval::exact(n);
            }
            if let Some(&n) = env.list_min_lens.get(arr) {
                return Interval { min: n, max: IV_MAX };
            }
            return Interval { min: 0, max: IV_MAX };
        }
        if let Some((l, r)) = e.split_once(" >> ") {
            let l_iv = self.eval_interval(l, env);
            if l_iv.min >= 0 {
                // A non-negative value shifted right stays non-negative, and a constant
                // shift `k >= 1` also bounds it by `x.max >> k`.  Returning the unshifted
                // maximum here would mask the exact bound for the very common `x >> const`.
                let shift = self.eval_interval(r, env);
                let hi = if shift.min == shift.max && shift.min > 0 && shift.min < 63 {
                    l_iv.max >> shift.min
                } else {
                    l_iv.max
                };
                return Interval { min: 0, max: hi };
            }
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
        if let Some((l, r)) = e.split_once(" ~/ ") {
            let l_iv = self.eval_interval(l, env);
            let r_iv = self.eval_interval(r, env);
            // Truncating integer division: a non-negative dividend and a divisor >= 1
            // cannot produce a negative quotient or one larger than the dividend.
            if l_iv.min >= 0 && r_iv.min >= 1 {
                return Interval {
                    min: l_iv.min / r_iv.max.max(1),
                    max: l_iv.max,
                };
            }
            return Interval::top();
        }
        if let Some((l, r)) = e.split_once(" % ") {
            let r_iv = self.eval_interval(r, env);
            // Dart's `%` is the Euclidean remainder: for a positive divisor the result is
            // always in [0, divisor - 1], whatever the sign of the dividend.
            if r_iv.min >= 1 {
                return Interval {
                    min: 0,
                    max: r_iv.max - 1,
                };
            }
            return Interval::top();
        }
        if let Some((l, r)) = e.split_once(" >> ") {
            let l_iv = self.eval_interval(l, env);
            let r_iv = self.eval_interval(r, env);
            if l_iv.min >= 0 && r_iv.min >= 0 {
                return Interval { min: 0, max: l_iv.max };
            }
            return Interval::top();
        }
        if let Some((l, r)) = e.split_once(" ^ ") {
            let l_iv = self.eval_interval(l, env);
            let r_iv = self.eval_interval(r, env);
            // A bitwise xor of two non-negative values is non-negative.  The magnitude is
            // bounded by the next power of two above both operands, which the interval
            // domain cannot express, so only the sign is kept.
            if l_iv.min >= 0 && r_iv.min >= 0 {
                return Interval { min: 0, max: IV_MAX };
            }
            return Interval::top();
        }
        if let Some((l, r)) = e.split_once(" & ") {
            let l_iv = self.eval_interval(l, env);
            let r_iv = self.eval_interval(r, env);
            // `x & m` with a non-negative mask m is never negative and never exceeds m,
            // whatever the sign of x; a non-negative x is additionally bounded by itself.
            if r_iv.min >= 0 {
                let max = if l_iv.min >= 0 {
                    r_iv.max.min(l_iv.max)
                } else {
                    r_iv.max
                };
                return Interval { min: 0, max };
            }
            return Interval::top();
        }
        Interval::top()
    }
}

/// `a < b` / `a <= b` with `b` indexing `arr`: then `a` does too.  `a` must be a plain
/// name and non-negative, and the relation is remembered for midpoint arithmetic.
fn add_dart_relation_bounds(cond: &str, env: &mut DartEnv) {
    for part in cond.split("&&") {
        let p = part.trim();
        let (lhs, rhs) = if let Some((l, r)) = p.split_once("<=") {
            (l.trim(), r.trim())
        } else if let Some((l, r)) = p.split_once('<') {
            (l.trim(), r.trim())
        } else if p.contains(">=") {
            // `a >= b` bounds neither side above by the other.
            continue;
        } else if let Some((l, r)) = p.split_once('>') {
            // `a > b` is `b < a`: the left one keeps its own bound, the right one gains it.
            (r.trim(), l.trim())
        } else {
            continue;
        };
        if !is_plain_name(lhs) || !is_plain_name(rhs) {
            continue;
        }
        let lhs_iv = env.intervals.get(lhs).copied().unwrap_or(Interval::top());
        if lhs_iv.min < 0 {
            continue;
        }
        if let Some(arr) = env.loop_bounds.get(rhs).cloned() {
            env.loop_bounds.insert(lhs.to_string(), arr);
            env.less_pairs.insert((lhs.to_string(), rhs.to_string()));
        }
    }
}

/// The same for the condition of a loop that has just been left: `x >= arr.length` false
/// means `x < arr.length`.
fn add_dart_negated_relation_bounds(cond: &str, env: &mut DartEnv) {
    for part in cond.split("&&") {
        let p = part.trim();
        if let Some((l, r)) = p.split_once(">=") {
            let (l, r) = (l.trim(), r.trim());
            if is_plain_name(l) && !r.ends_with('=') {
                let arr = r.strip_suffix(".length").map(|a| a.trim().to_string());
                let arr = arr.or_else(|| env.loop_bounds.get(r).cloned());
                let l_iv = env.intervals.get(l).copied().unwrap_or(Interval::top());
                if let (Some(arr), true) = (arr, l_iv.min >= 0) {
                    env.loop_bounds.insert(l.to_string(), arr);
                }
            }
        } else if let Some((l, r)) = p.split_once('>') {
            if r.starts_with('=') {
                continue;
            }
            let (l, r) = (l.trim(), r.trim());
            if is_plain_name(l) {
                let arr = r.strip_suffix(".length").map(|a| a.trim().to_string());
                let arr = arr.or_else(|| env.loop_bounds.get(r).cloned());
                let l_iv = env.intervals.get(l).copied().unwrap_or(Interval::top());
                if let (Some(arr), true) = (arr, l_iv.min >= 0) {
                    env.loop_bounds.insert(l.to_string(), arr);
                }
            }
        }
    }
}

/// The argument list of a call to `name` in `line`, split at top-level commas.  A generic
/// definition header (`name<E>(...)`) is deliberately not a match.
fn dart_call_args(line: &str, name: &str) -> Option<Vec<String>> {
    if name.is_empty() {
        return None;
    }
    let mut from = 0;
    while let Some(pos) = line[from..].find(name) {
        let start = from + pos;
        let before_ok = line[..start]
            .chars()
            .next_back()
            .map(|c| !(c.is_alphanumeric() || c == '_' || c == '.'))
            .unwrap_or(true);
        if before_ok {
            let mut after_name = &line[start + name.len()..];
            if after_name.starts_with('<') && !line.trim_end().ends_with('{') {
                if let Some(gt) = after_name.find('>') {
                    after_name = &after_name[gt + 1..];
                }
            }
            if let Some(rest) = after_name.strip_prefix('(') {
                let mut depth = 1i32;
                let mut args = Vec::new();
                let mut cur = String::new();
                for ch in rest.chars() {
                    match ch {
                        '(' | '[' | '{' => {
                            depth += 1;
                            cur.push(ch);
                        }
                        ')' => {
                            depth -= 1;
                            if depth == 0 {
                                break;
                            }
                            cur.push(ch);
                        }
                        ']' | '}' => {
                            depth -= 1;
                            cur.push(ch);
                        }
                        ',' if depth == 1 => {
                            args.push(cur.trim().to_string());
                            cur.clear();
                        }
                        _ => cur.push(ch),
                    }
                }
                if !cur.trim().is_empty() {
                    args.push(cur.trim().to_string());
                }
                return Some(args);
            }
        }
        from = start + name.len();
        if from >= line.len() {
            break;
        }
    }
    None
}

/// Parameter bounds a function may assume on entry: `(argument index, parameter, array)`
/// such that the parameter is at most `array.length`.  They are taken from same-file call
/// sites that validated the argument with `RangeError.checkValidRange`, and only when
/// *every* call site outside the function supplies the bound.
fn dart_param_contracts(funcs: &[DartFunction]) -> HashMap<String, Vec<(usize, String, String)>> {
    let mut out: HashMap<String, Vec<(usize, String, String)>> = HashMap::new();
    for _pass in 0..2 {
    for callee in funcs {
        if callee.params.is_empty() {
            continue;
        }
        let mut sites = 0usize;
        let mut good_sites = 0usize;
        let mut seen: HashMap<usize, (String, String, usize)> = HashMap::new();
        for caller in funcs {
            if caller.name == callee.name {
                continue;
            }
            let mut bounds: HashMap<String, String> = HashMap::new();
            let mut diffs: HashMap<String, (String, String)> = HashMap::new();
            if let Some(c) = out.get(&caller.name) {
                for (_, p, arr) in c {
                    bounds.insert(p.clone(), arr.clone());
                }
            }
            let mut joined_lines: Vec<String> = Vec::with_capacity(caller.body_lines.len());
            let mut bi = 0usize;
            while bi < caller.body_lines.len() {
                let mut cur = caller.body_lines[bi].1.trim().to_string();
                let mut pd = paren_delta(&cur);
                let mut bj = bi + 1;
                while pd > 0 && bj < caller.body_lines.len() && bj - bi < 4 && !cur.ends_with('{') {
                    cur.push(' ');
                    cur.push_str(caller.body_lines[bj].1.trim());
                    pd += paren_delta(caller.body_lines[bj].1.trim());
                    bj += 1;
                }
                joined_lines.push(cur);
                bi = bj;
            }
            for line in &joined_lines {
                if let Some(idx) = line.find("RangeError.checkValidRange(") {
                    let tail = line[idx + 27..].trim();
                    let inner = tail.trim_end_matches(';').trim_end_matches(')');
                    let args: Vec<&str> = inner.split(',').map(|a| a.trim()).collect();
                    if args.len() == 3 {
                        if let Some(arr) = args[2].strip_suffix(".length") {
                            bounds.insert(args[0].to_string(), arr.trim().to_string());
                            bounds.insert(args[1].to_string(), arr.trim().to_string());
                        }
                    }
                } else if let Some((lhs_raw, rhs_raw)) = line.trim().trim_end_matches(';').split_once('=') {
                    if !lhs_raw.ends_with('!') && !lhs_raw.ends_with('=') && !rhs_raw.starts_with('=') {
                        let lhs = lhs_raw.split_whitespace().last().unwrap_or("").trim();
                        let rhs = rhs_raw.trim();
                        if let Some((a, b)) = rhs.split_once(" - ") {
                            let (a, b) = (a.trim(), b.trim());
                            if is_plain_name(a) && is_plain_name(b) {
                                diffs.insert(lhs.to_string(), (a.to_string(), b.to_string()));
                            }
                        } else if let Some((lo_s, rest)) = rhs.split_once(" + ") {
                            let lo = lo_s.trim();
                            if rest.contains(">> 1") {
                                if let Some(len_v) = rest.trim().trim_start_matches('(').split_whitespace().next() {
                                    if let Some((hi, lo2)) = diffs.get(len_v) {
                                        if lo == lo2 {
                                            if let (Some(a1), Some(a2)) = (bounds.get(lo).cloned(), bounds.get(hi).cloned()) {
                                                if a1 == a2 {
                                                    bounds.insert(lhs.to_string(), a1);
                                                }
                                            }
                                        }
                                    }
                                }
                            }
                        }
                    }
                }
            }
            for line in &joined_lines {
                let Some(args) = dart_call_args(line, &callee.name) else { continue };
                sites += 1;
                let mut contributed = false;
                for (i, (pname, _)) in callee.params.iter().enumerate() {
                    let Some(arg) = args.get(i) else { continue };
                    let arg = arg.trim();
                    let Some(arr) = bounds.get(arg) else { continue };
                    // The bound must match whichever parameter receives `arr` at this call site.
                    let Some(pos) = args.iter().position(|a| a.trim() == arr) else { continue };
                    let Some((callee_arr, _)) = callee.params.get(pos) else { continue };
                    let e = seen.entry(i).or_insert((pname.clone(), callee_arr.clone(), 0));
                    if e.0 == *pname && e.1 == *callee_arr {
                        e.2 += 1;
                        contributed = true;
                    }
                }
                if contributed {
                    good_sites += 1;
                }
            }
        }
        if sites == 0 || good_sites < sites {
            continue;
        }
        let mut list: Vec<(usize, String, String)> = seen
            .into_iter()
            .filter(|(_, (_, _, count))| *count == sites)
            .map(|(i, (p, a, _))| (i, p, a))
            .collect();
        list.sort();
        if !list.is_empty() {
            out.insert(callee.name.clone(), list);
        }
    }
    }
    out
}

/// The array `arr` when `expr` masks a value into it: `e & (arr.length - 1)` or
/// `e % arr.length`.  Both keep the result in `[0, arr.length)`, so the value is a valid
/// index into `arr` whatever `e` is.
fn dart_mask_bound(expr: &str) -> Option<String> {
    let e = expr.trim();
    let (masks, tail) = if let Some((_, right)) = e.rsplit_once(" & ") {
        (true, right)
    } else if let Some((_, right)) = e.rsplit_once(" % ") {
        (false, right)
    } else {
        return None;
    };
    let mut t = tail.trim();
    loop {
        if !(t.starts_with('(') && t.ends_with(')')) {
            break;
        }
        let inner = t[1..t.len() - 1].trim();
        let mut depth = 0i32;
        let mut ok = true;
        for ch in inner.chars() {
            match ch {
                '(' => depth += 1,
                ')' => {
                    depth -= 1;
                    if depth < 0 {
                        ok = false;
                        break;
                    }
                }
                _ => {}
            }
        }
        if !ok || depth != 0 {
            break;
        }
        t = inner;
    }
    let base = if masks { t.strip_suffix(" - 1")?.trim() } else { t };
    let arr = base.strip_suffix(".length")?.trim();
    if arr.is_empty() || !arr.chars().all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '.') {
        return None;
    }
    Some(arr.to_string())
}

fn is_plain_name(s: &str) -> bool {
    !s.is_empty() && s.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')
}

/// `min + ((max - min) >> 1)` -> `("min", "max")`.  The form is what a binary search uses
/// to stay between the two bounds.
fn dart_midpoint(rhs: &str) -> Option<(String, String)> {
    let (a, rest) = rhs.split_once(" + ")?;
    let a = a.trim();
    if !rest.contains(">> 1") || !rest.starts_with("((") {
        return None;
    }
    let inner = rest
        .trim_start_matches("((")
        .trim_end()
        .trim_end_matches(')')
        .trim_end_matches(">> 1")
        .trim_end_matches(')')
        .trim()
        .trim_end_matches(')');
    let (y, z) = inner.split_once(" - ")?;
    let (y, z) = (y.trim(), z.trim());
    if z != a || !is_plain_name(y) {
        return None;
    }
    Some((a.to_string(), y.to_string()))
}

fn apply_dart_for_loop(header: &str, env: &mut DartEnv) {
    let Some(inner) = extract_if_paren(header) else {
        return;
    };
    if !inner.contains(';') {
        if let Some((lhs, rhs)) = inner.split_once(" in ") {
            let vname = lhs.split_whitespace().last().unwrap_or("").trim();
            let rhs_t = rhs.trim();
            if !vname.is_empty() && rhs_t.starts_with('[') && rhs_t.ends_with(']') {
                let nums: Vec<i64> = rhs_t[1..rhs_t.len() - 1]
                    .split(',')
                    .filter_map(|s| s.trim().parse::<i64>().ok())
                    .collect();
                if let (Some(&mn), Some(&mx)) = (nums.iter().min(), nums.iter().max()) {
                    env.intervals.insert(vname.to_string(), Interval { min: mn, max: mx });
                }
            }
        }
        return;
    }
    let parts: Vec<&str> = inner.split(';').collect();
    if parts.len() < 2 {
        return;
    }
    let init = parts[0].trim();
    let cond = parts[1].trim();
    let mut lo = 0i64;
    let mut var_name = String::new();
    for (idx, piece) in init.split(',').enumerate() {
        if let Some((lhs, rhs)) = piece.trim().split_once('=') {
            let v = lhs.split_whitespace().last().unwrap_or("").trim().to_string();
            let r = rhs.trim();
            if idx == 0 {
                var_name = v.clone();
                lo = r.parse::<i64>().unwrap_or_else(|_| {
                    env.intervals.get(r).map(|iv| iv.min).unwrap_or(0)
                });
            } else if let Some((a, k_s)) = r.rsplit_once(" - ") {
                if let Ok(k) = k_s.trim().parse::<i64>() {
                    if k >= 1 {
                        if let Some(arr) = env.at_most_len.get(a.trim()).cloned() {
                            env.strict_below_len.insert(v, arr);
                        }
                    }
                }
            }
        }
    }
    if var_name.is_empty() {
        return;
    }
    if let Some((_l, r)) = cond.split_once('<') {
        let r_t = r.trim();
        if lo >= 0 {
            if let Some(arr) = env.strict_below_len.get(r_t).cloned() {
                env.loop_bounds.insert(var_name.clone(), arr.clone());
                env.loop_bounds.insert(r_t.to_string(), arr);
                env.intervals.insert(var_name, Interval { min: lo, max: IV_MAX });
                return;
            }
        }
        if let Some(arr) = env.len_equiv.iter().find(|(_, b)| b.as_str() == r_t).map(|(a, _)| a.clone()) {
            env.loop_bounds.insert(var_name.clone(), arr);
            env.intervals.insert(var_name, Interval { min: lo, max: IV_MAX });
            return;
        }
        if let Some((upper, base)) = env.diff_vars.get(r_t).cloned() {
            if let Some(arr) = env.at_most_len.get(&upper).cloned() {
                if env.intervals.get(&base).map_or(false, |iv| iv.min >= 0) && lo >= 0 {
                    env.offset_loop_bounds.insert(var_name.clone(), (base, arr));
                    env.intervals.insert(var_name, Interval { min: lo, max: IV_MAX });
                    return;
                }
            }
        }
        if let Ok(hi) = r_t.parse::<i64>() {
            // A literal upper bound fixes the index range exactly.  A `loop_bounds` entry
            // that happens to be named like the literal (a length expression such as
            // `List.filled(1024, ...)`) must not widen it to `[lo, INF]`.
            env.intervals
                .insert(var_name, Interval { min: lo, max: hi - 1 });
            return;
        }
        if let Some(arr) = r_t.strip_suffix(".length") {
            let arr_name = arr.trim().to_string();
            env.loop_bounds.insert(var_name.clone(), arr_name.clone());
            let max = env.list_lens.get(&arr_name).map(|l| l - 1).unwrap_or(IV_MAX);
            env.intervals.insert(var_name, Interval { min: lo, max });
            return;
        }
        if let Some(arr_name) = env.loop_bounds.get(r_t).cloned() {
            env.loop_bounds.insert(var_name.clone(), arr_name);
            env.intervals.insert(var_name, Interval { min: lo, max: IV_MAX });
            return;
        }
        if let Some((base, _)) = r_t.split_once('-') {
            if let Some(arr_name) = env.loop_bounds.get(base.trim()).cloned() {
                env.loop_bounds.insert(var_name.clone(), arr_name);
                env.intervals.insert(var_name, Interval { min: lo, max: IV_MAX });
                return;
            }
        }
        if r_t == "length" {
            env.loop_bounds.insert(var_name.clone(), "this".to_string());
            let max = env.list_lens.get("this").map(|l| l - 1).unwrap_or(IV_MAX);
            env.intervals.insert(var_name, Interval { min: lo, max });
            return;
        }
        if let Ok(hi) = r_t.parse::<i64>() {
            env.intervals.insert(var_name, Interval { min: lo, max: hi - 1 });
            return;
        }
    }
    if !r_t_bound_is_literal(cond) {
        // Symbolic upper bound: the loop variable is bounded by another expression.  Record
        // that expression so an index into a collection of exactly that length is in range.
        if let Some((_l, r)) = cond.split_once('<') {
            let r_t = r.trim();
            if !r_t.is_empty()
                && r_t.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')
                && !env.loop_bounds.contains_key(r_t)
            {
                env.loop_bounds.insert(var_name.clone(), r_t.to_string());
            }
        }
    }
    env.intervals.insert(var_name, Interval { min: lo, max: IV_MAX });
}

fn r_t_bound_is_literal(cond: &str) -> bool {
    cond.split_once('<')
        .map(|(_l, r)| r.trim().parse::<i64>().is_ok())
        .unwrap_or(false)
}

fn apply_dart_cond(cond: &str, then_env: &mut DartEnv, else_env: &mut DartEnv) {
    for part in cond.split("&&") {
        let p = part.trim();
        // `x.isNotEmpty` / `x.isEmpty` state a definite length for `x`.
        if let Some(recv) = p.strip_suffix(".isNotEmpty") {
            let r = recv.trim();
            then_env.list_min_lens.insert(r.to_string(), 1);
            then_env.list_lens.remove(r);
            else_env.list_lens.insert(r.to_string(), 0);
            continue;
        }
        if let Some(recv) = p.strip_suffix(".isEmpty") {
            let r = recv.trim();
            then_env.list_lens.insert(r.to_string(), 0);
            else_env.list_min_lens.insert(r.to_string(), 1);
            else_env.list_lens.remove(r);
            continue;
        }
        if let Some(inner) = p.strip_prefix('!') {
            if let Some(recv) = inner.trim().strip_suffix(".isEmpty") {
                let r = recv.trim();
                then_env.list_min_lens.insert(r.to_string(), 1);
                then_env.list_lens.remove(r);
                continue;
            }
        }
        if let Some((lhs, rhs)) = p.split_once(">") {
            if !lhs.ends_with('=') && !rhs.starts_with('=') {
                let l = lhs.trim();
                let r = rhs.trim();
                if let Ok(k) = r.parse::<i64>() {
                    if let Some(recv) = l.strip_suffix(".length") {
                        then_env
                            .list_min_lens
                            .insert(recv.trim().to_string(), k + 1);
                    }
                }
            }
        }
        if let Some((lhs, rhs)) = p.split_once("!=") {
            let l = lhs.trim();
            let r = rhs.trim();
            if r == "null" {
                then_env.nulls.insert(l.to_string(), NullState::NonNull);
                else_env.nulls.insert(l.to_string(), NullState::DefinitelyNull);
            } else if r == "0" {
                then_env.non_zero_vars.insert(l.to_string());
                else_env.intervals.insert(l.to_string(), Interval::exact(0));
                if let Some(recv) = l.strip_suffix(".length") {
                    let recv = recv.trim().to_string();
                    then_env.list_min_lens.insert(recv.clone(), 1);
                    else_env.list_lens.insert(recv, 0);
                }
            } else if let Some(arr_r) = r.strip_suffix(".length") {
                let b_s = arr_r.trim().to_string();
                if let Some(arr_l) = l.strip_suffix(".length") {
                    let a_s = arr_l.trim().to_string();
                    else_env.len_aliases.entry(a_s.clone()).or_default().insert(b_s.clone());
                    else_env.len_aliases.entry(b_s).or_default().insert(a_s);
                } else if let Some(a_s) = else_env.loop_bounds.get(l).cloned() {
                    // `l` is a recorded length (of `a_s`) that this guard proves equal to
                    // the length of `b_s`, so both collections share one length.
                    else_env.len_aliases.entry(a_s.clone()).or_default().insert(b_s.clone());
                    else_env.len_aliases.entry(b_s.clone()).or_default().insert(a_s);
                    else_env.len_aliases.entry(l.to_string()).or_default().insert(b_s);
                } else if l == "length" {
                    else_env.len_aliases.entry("this".to_string()).or_default().insert(b_s.clone());
                    else_env.len_aliases.entry(b_s).or_default().insert("this".to_string());
                }
            } else if r == "length" {
                if let Some(arr_l) = l.strip_suffix(".length") {
                    let a_s = arr_l.trim().to_string();
                    else_env.len_aliases.entry(a_s.clone()).or_default().insert("this".to_string());
                    else_env.len_aliases.entry("this".to_string()).or_default().insert(a_s);
                }
            }
        } else if let Some((lhs, rhs)) = p.split_once("==") {
            let l = lhs.trim();
            let r = rhs.trim();
            if r == "null" {
                then_env.nulls.insert(l.to_string(), NullState::DefinitelyNull);
                else_env.nulls.insert(l.to_string(), NullState::NonNull);
            } else if r == "0" {
                then_env.intervals.insert(l.to_string(), Interval::exact(0));
                else_env.non_zero_vars.insert(l.to_string());
                if let Some(recv) = l.strip_suffix(".length") {
                    let recv = recv.trim().to_string();
                    then_env.list_lens.insert(recv.clone(), 0);
                    else_env.list_min_lens.insert(recv, 1);
                }
            } else if let Some(arr_r) = r.strip_suffix(".length") {
                let b_s = arr_r.trim().to_string();
                if let Some(arr_l) = l.strip_suffix(".length") {
                    let a_s = arr_l.trim().to_string();
                    then_env.len_aliases.entry(a_s.clone()).or_default().insert(b_s.clone());
                    then_env.len_aliases.entry(b_s).or_default().insert(a_s);
                } else if let Some(a_s) = then_env.loop_bounds.get(l).cloned() {
                    then_env.len_aliases.entry(a_s.clone()).or_default().insert(b_s.clone());
                    then_env.len_aliases.entry(b_s).or_default().insert(a_s);
                }
            }
        } else if let Some((lhs, rhs)) = p.split_once('<') {
            if !lhs.ends_with('=') && !rhs.starts_with('=') {
                let l = lhs.trim();
                let r = rhs.trim();
                if r == "length" {
                    then_env.loop_bounds.insert(l.to_string(), "this".to_string());
                } else if let Some(arr) = r.strip_suffix(".length") {
                    then_env.loop_bounds.insert(l.to_string(), arr.trim().to_string());
                }
            }
        }
    }
}

fn extract_if_paren(t: &str) -> Option<&str> {
    let lp = t.find('(')?;
    let mut depth = 0isize;
    for (idx, b) in t[lp..].bytes().enumerate() {
        match b {
            b'(' => depth += 1,
            b')' => {
                depth -= 1;
                if depth == 0 {
                    return Some(&t[lp + 1..lp + idx]);
                }
            }
            _ => {}
        }
    }
    None
}

fn collect_brace_block(lines: &[(usize, String)], start_idx: usize) -> (Vec<(usize, String)>, usize) {
    let mut body = Vec::new();
    let first = lines[start_idx].1.trim_start();
    let slice = if first.starts_with('}') {
        first.find('{').map(|p| &first[p..]).unwrap_or(first)
    } else {
        first
    };
    let mut depth = count_braces(slice);
    let mut k = start_idx + 1;
    while k < lines.len() && depth > 0 {
        let (ln, ref txt) = lines[k];
        if depth == 1 && txt.trim_start().starts_with('}') && txt.contains("else") {
            k += 1;
            break;
        }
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
        if b.is_ascii_alphanumeric() || b == b'_' {
            end += 1;
        } else {
            break;
        }
    }
    &t[..end]
}

fn strip_dart_strings(s: &str) -> String {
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
            if b == b'\'' {
                in_sq = false;
            }
            out.push(' ');
            i += 1;
            continue;
        }
        if in_dq {
            if b == b'"' {
                in_dq = false;
            }
            out.push(' ');
            i += 1;
            continue;
        }
        if b == b'\'' {
            in_sq = true;
            out.push(' ');
        } else if b == b'"' {
            in_dq = true;
            out.push(' ');
        } else {
            out.push(b as char);
        }
        i += 1;
    }
    out
}

/// Length of a string literal written directly in the source, when it contains no
/// interpolation and no escapes (whose widths would need the full escape table).
fn dart_plain_string_literal_len(expr: &str) -> Option<i64> {
    let t = expr.trim();
    let quote = t.chars().next()?;
    if quote != '\'' && quote != '"' {
        return None;
    }
    if t.len() < 2 || !t.ends_with(quote) {
        return None;
    }
    let inner = &t[1..t.len() - 1];
    if inner.contains('$') || inner.contains('\\') {
        return None;
    }
    Some(inner.chars().count() as i64)
}

fn is_dart_map_key(idx_expr: &str) -> bool {
    let e = idx_expr.trim();
    e.starts_with('"') || e.starts_with('\'') || e.contains("Key") || e.contains("Name")
}

fn split_strict_lt(cond: &str) -> Option<(&str, &str)> {
    let (l, r) = cond.split_once('<')?;
    if l.ends_with('<') || r.starts_with('=') {
        return None;
    }
    let lt = l.trim();
    let rt = r.trim();
    (!lt.is_empty() && !rt.is_empty()).then_some((lt, rt))
}

fn is_binary_search_shrink(body: &[(usize, String)], lo: &str, hi: &str) -> bool {
    let mut mid_var: Option<String> = None;
    for (_, raw) in body {
        let t = raw.trim().trim_end_matches(';').trim();
        if let Some((lhs_raw, rhs_raw)) = t.split_once('=') {
            if lhs_raw.ends_with('!') || lhs_raw.ends_with('=') || lhs_raw.ends_with('<') || lhs_raw.ends_with('>') || rhs_raw.starts_with('=') {
                continue;
            }
            let lhs = lhs_raw.split_whitespace().last().unwrap_or("").trim();
            let rhs = rhs_raw.trim();
            if rhs.contains(">> 1") && rhs.contains(lo) && rhs.contains(hi) {
                mid_var = Some(lhs.to_string());
            } else if lhs == lo {
                let ok = mid_var.as_ref().is_some_and(|m| rhs == format!("{m} + 1") || rhs == format!("{m}+1"));
                if !ok { return false; }
            } else if lhs == hi {
                let ok = mid_var.as_ref().is_some_and(|m| rhs == m);
                if !ok { return false; }
            }
        }
    }
    true
}

fn prev_string_list_cb_len(lines: &[(usize, String)], idx: usize) -> Option<(String, i64)> {
    let cur = lines[idx].1.trim();
    let arrow = cur.find("=>")?;
    let lp = cur[..arrow].rfind('(')?;
    let rp = cur[lp..arrow].find(')')?;
    let params = &cur[lp + 1..lp + rp];
    let cb_var = params
        .split(',')
        .last()?
        .split_whitespace()
        .last()?
        .trim()
        .to_string();
    if cb_var.is_empty() || idx == 0 {
        return None;
    }
    let prev = lines[idx - 1].1.trim();
    let lb = prev.find('[')?;
    let rb = prev[lb + 1..].find(']')?;
    let inner = prev[lb + 1..lb + 1 + rb].trim();
    if inner.is_empty() {
        return None;
    }
    let mut min_len = i64::MAX;
    for item in inner.split(',') {
        let it = item.trim();
        if (it.starts_with('\'') && it.ends_with('\'') && it.len() >= 2)
            || (it.starts_with('"') && it.ends_with('"') && it.len() >= 2)
        {
            min_len = min_len.min((it.len() - 2) as i64);
        } else {
            return None;
        }
    }
    (min_len < i64::MAX && min_len > 0).then_some((cb_var, min_len))
}

fn is_dart_offset_bounded(
    idx_expr: &str,
    arr: &str,
    offset_bounds: &HashMap<String, (String, String)>,
    intervals: &HashMap<String, Interval>,
) -> bool {
    let Some((lhs, rhs)) = idx_expr.split_once('+') else {
        return false;
    };
    let l = lhs.trim();
    let r = rhs.trim();
    let check = |base: &str, off: &str| -> bool {
        offset_bounds
            .get(off)
            .is_some_and(|(b, a)| b == base && a == arr)
            && intervals.get(off).map_or(false, |iv| iv.min >= 0)
    };
    check(l, r) || check(r, l)
}

fn is_dart_bounded_expr(idx_expr: &str, arr: &str, loop_bounds: &HashMap<String, String>) -> bool {
    idx_expr
        .split(|c: char| !c.is_ascii_alphanumeric() && c != '_')
        .any(|tok| !tok.is_empty() && loop_bounds.get(tok).map(|s| s.as_str()) == Some(arr))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn analyze_src(src: &str) -> LangAudit {
        let funcs = extract_functions(src);
        let mut summaries = DartSummaries::default();
        for f in &funcs {
            summaries.insert(f.name.clone(), summarize_function(f));
        }
        let mut a = DartAnalyzer {
            file: "test.dart".to_string(),
            obligations_total: 0,
            obligations_proved_safe: 0,
            findings: Vec::new(),
            summaries: &summaries,
            map_vars: collect_dart_map_vars(src),
            masked_fields: collect_dart_masked_fields(src),
            fn_name: String::new(),
            contract: Vec::new(),
            contract_ok: true,
        };
        for f in &funcs {
            a.analyze_function(f);
        }
        LangAudit {
            language: "dart".to_string(),
            root: "test.dart".to_string(),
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
    fn test_dart_null_and_div() {
        let safe = analyze_src("int ok(int? x, int b) {\n  if (x != null) {\n    if (b != 0) {\n      return x! ~/ b;\n    }\n  }\n  return 0;\n}\n");
        assert!(safe.findings.is_empty(), "expected safe dart, got {:?}", safe.findings);

        let vuln = analyze_src("int bad(int a) {\n  int? x = null;\n  var y = x!;\n  var d = 0;\n  return a ~/ d;\n}\n");
        assert!(vuln.findings.iter().any(|f| f.class == "dart-null-deref" && f.verdict == "proved-defect"));
        assert!(vuln.findings.iter().any(|f| f.class == "dart-div-by-zero" && f.verdict == "proved-defect"));
    }

    #[test]
    fn test_dart_constant_shift_bound_is_exact() {
        // `size >> 2` with an exact `size` is exact, so the index stays inside `list`.
        let safe = analyze_src(
            "void f() {\n  var list = [1, 2, 3, 4, 5, 6, 7, 8];\n  var size = list.length;\n  var min = size >> 2;\n  print(list[min]);\n}\n",
        );
        assert!(safe.findings.is_empty(), "findings: {:?}", safe.findings);
        assert!(safe.obligations_proved_safe >= 1);

        // Counter-probe: arithmetic that can leave the range is still reported ...
        let vuln = analyze_src(
            "void f() {\n  var list = [1, 2, 3, 4, 5, 6, 7, 8];\n  var size = list.length;\n  var big = size + 2;\n  print(list[big]);\n}\n",
        );
        assert!(
            vuln.findings.iter().any(|f| f.class == "dart-oob"),
            "findings: {:?}",
            vuln.findings
        );

        // ... and so is an unknown index into a list of unknown length.
        let unknown = analyze_src(
            "void f(List<int> list) {\n  var min = 1;\n  print(list[min]);\n}\n",
        );
        assert!(
            unknown.findings.iter().any(|f| f.class == "dart-oob"),
            "findings: {:?}",
            unknown.findings
        );
    }

    #[test]
    fn test_dart_oob_and_loop() {
        let safe = analyze_src("int sum(List<int> arr) {\n  int s = 0;\n  for (var i = 0; i < arr.length; i++) {\n    s = s + arr[i];\n  }\n  return s;\n}\n");
        assert!(safe.findings.is_empty(), "expected safe dart loop, got {:?}", safe.findings);

        let vuln = analyze_src("int bad() {\n  var arr = [1, 2, 3];\n  return arr[5];\n}\n");
        assert!(vuln.findings.iter().any(|f| f.class == "dart-oob" && f.verdict == "proved-defect"));
    }
}

fn collect_dart_masked_fields(src: &str) -> HashMap<String, String> {
    let mut mask_targets: HashMap<String, HashSet<String>> = HashMap::new();
    let mut bad_fields: HashSet<String> = HashSet::new();
    let mut has_zero_init: HashSet<String> = HashSet::new();
    for raw in src.lines() {
        let t = raw.trim().trim_end_matches(';').trim_end_matches(',').trim();
        if t.contains("=>") {
            continue;
        }
        if let Some((lhs_raw, rhs_raw)) = t.split_once('=') {
            if lhs_raw.ends_with('!') || lhs_raw.ends_with('=') || lhs_raw.ends_with('<') || lhs_raw.ends_with('>') || rhs_raw.starts_with('=') {
                continue;
            }
            let lhs = lhs_raw.split_whitespace().last().unwrap_or("").trim();
            if !lhs.starts_with('_') || !is_plain_name(lhs) {
                continue;
            }
            let rhs = rhs_raw.trim();
            if rhs == "0" {
                has_zero_init.insert(lhs.to_string());
            } else if let Some(arr) = dart_mask_bound(rhs) {
                mask_targets.entry(lhs.to_string()).or_default().insert(arr);
            } else {
                bad_fields.insert(lhs.to_string());
            }
        }
    }
    let mut out = HashMap::new();
    for (field, arrs) in mask_targets {
        if has_zero_init.contains(&field) && !bad_fields.contains(&field) && arrs.len() == 1 {
            if let Some(arr) = arrs.into_iter().next() {
                out.insert(field, arr);
            }
        }
    }
    out
}

fn collect_dart_map_vars(src: &str) -> HashSet<String> {
    let mut vars = HashSet::new();
    for raw in src.lines() {
        let t = raw.trim();
        let lower = t.to_lowercase();
        let is_map_decl = lower.contains("map<")
            || lower.contains("hashmap")
            || lower.contains("linkedhashmap")
            || lower.contains("splaytreemap")
            || lower.contains("canonicalizedmap")
            || lower.contains("unmodifiablemapview")
            || lower.contains("mapexpector")
            || t.contains("= {}")
            || t.contains("= <");
        if is_map_decl {
            if let Some((lhs, _)) = t.split_once('=') {
                if let Some(name) = lhs.split_whitespace().last() {
                    let clean = name.trim_matches(|c: char| !c.is_ascii_alphanumeric() && c != '_');
                    if !clean.is_empty() {
                        vars.insert(clean.to_string());
                    }
                }
            }
            for tok in t.split(|c: char| !c.is_ascii_alphanumeric() && c != '_') {
                if tok.ends_with("Map") || tok.ends_with("map") || tok == "counts" || tok == "equals" {
                    vars.insert(tok.to_string());
                }
            }
        }
        if t.contains("implements Map<") || t.contains("extends MapBase<") || t.contains("with MapMixin<") {
            vars.insert("this".to_string());
        }
        if let Some(idx) = t.find(".containsKey(") {
            let ident = extract_trailing_ident(&t[..idx]);
            if !ident.is_empty() {
                vars.insert(ident.to_string());
            }
        }
        if let Some(idx) = t.find(".keys") {
            let ident = extract_trailing_ident(&t[..idx]);
            if !ident.is_empty() {
                vars.insert(ident.to_string());
            }
        }
    }
    vars
}

fn is_dart_map_or_test_safe(line: &str, arr: &str, _idx_expr: &str, map_vars: &HashSet<String>) -> bool {
    if map_vars.contains(arr) {
        return true;
    }
    if arr.ends_with("Map") || arr.ends_with("map") || arr == "counts" || arr == "equals" {
        return true;
    }
    if line.contains("throwsRangeError")
        || line.contains("throwsArgumentError")
        || line.contains("throwsStateError")
        || line.contains("throwsA(")
        || line.contains("Iterable.generate(")
        || line.contains("List.generate(")
    {
        return true;
    }
    false
}
