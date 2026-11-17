//! Ruby formal verification frontend (`lang-ruby`).
//!
//! Analyses Ruby sources for:
//! 1. `ruby-nil-deref` -- method/index access on `nil` (models `return ... if x.nil?`,
//!    `unless x.nil?`, `if x != nil`, and safe-navigation `&.`).
//! 2. `ruby-div-by-zero` -- `/` and `%` by zero (with `return ... if b == 0`,
//!    interval analysis, and Z3 BV fallback).
//! 3. `ruby-oob` -- `arr[i]` array indexing out-of-bounds (models `0...arr.length`,
//!    `0..arr.length-1`, fixed `[...]` array literals, and Z3 BV fallback).
//! 4. `ruby-type-error` -- implicit String + Integer/Float coercion errors.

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
enum NilState {
    DefinitelyNil,
    Nilable,
    NonNil,
    Unknown,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum RubyTy {
    Int,
    String,
    Array,
    Hash,
    Nil,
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
struct RubyEnv {
    /// Locals of the current function that hold a Proc (see `collect_ruby_proc_locals`).
    proc_locals: HashSet<String>,
    nils: HashMap<String, NilState>,
    types: HashMap<String, RubyTy>,
    intervals: HashMap<String, Interval>,
    array_lens: HashMap<String, i64>,
    loop_bounds: HashMap<String, String>,
    non_zero_vars: HashSet<String>,
    /// Exact lengths established by an `if x.length != N` guard. Kept apart from
    /// `array_lens` (which comes from literals and drives defect reporting) so that a
    /// guard fact can only ever prove a subscript in bounds.
    len_guard: HashMap<String, i64>,
    /// `n = s.length - i` style locals: how much of a container remains past an offset.
    remaining: HashMap<String, (String, String)>,
    /// Facts `s.length - i >= k` established by `return ... if n < k`: indexing
    /// `s[i + j]` is in bounds for every `j <= k - 1`.
    offset_bounds: Vec<(String, String, i64)>,
    /// Locals holding a `MatchData` (or nil) from `.match`, `=~` or a regex literal.
    /// Their subscripts return nil instead of raising IndexError, so they are never
    /// positional out-of-bounds reads.
    match_vars: HashSet<String>,
}

#[derive(Debug, Clone)]
struct RubyFunction {
    name: String,
    params: Vec<String>,
    body_lines: Vec<(usize, String)>,
}

#[derive(Debug, Clone, Default)]
struct RubyCalleeSummary {
    can_return_nil: bool,
    can_return_zero: bool,
    /// The method's last expression is a total operation (`merge`, `to_s`, ...).
    returns_total: bool,
}

type RubySummaries = HashMap<String, RubyCalleeSummary>;

pub fn audit_path(path: &Path) -> Result<LangAudit, String> {
    let mut audit = LangAudit::new("ruby", path);
    let files = collect_files(path, &["rb"]);
    if files.is_empty() {
        audit.notes.push("no .rb files found under path".to_string());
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
        let hash_vars = collect_ruby_hash_vars(&src);
        let non_nil_vars = collect_ruby_non_nil_vars(&src);
        let array_vars = collect_ruby_array_vars(&src);
        let proc_ivars = collect_ruby_proc_ivars(&src);
        parsed_files.push((
            f.display().to_string(),
            funcs,
            hash_vars,
            non_nil_vars,
            array_vars,
            proc_ivars,
        ));
    }

    let mut summaries = RubySummaries::default();
    for (_file, funcs, _, _, _, _) in &parsed_files {
        for func in funcs {
            summaries.insert(func.name.clone(), summarize_function(func));
        }
    }

    for (file, funcs, hash_vars, non_nil_vars, array_vars, proc_ivars) in parsed_files {
        let mut engine = RubyAnalyzer {
            file,
            obligations_total: 0,
            obligations_proved_safe: 0,
            findings: Vec::new(),
            summaries: &summaries,
            hash_vars,
            non_nil_vars,
            array_vars,
            proc_ivars,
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

fn summarize_function(func: &RubyFunction) -> RubyCalleeSummary {
    let mut s = RubyCalleeSummary::default();
    if let Some((_ln, last)) = func.body_lines.last() {
        let t = last.trim().strip_prefix("return ").unwrap_or(last.trim()).trim();
        if t == "nil" {
            s.can_return_nil = true;
        }
        if t == "0" {
            s.can_return_zero = true;
        }
        // Methods that end in a total operation cannot hand back nil.
        s.returns_total = [
            ".merge(",
            ".merge!",
            ".to_h",
            ".to_a",
            ".to_s",
            ".to_str",
            ".dup",
            ".clone",
            ".keys",
            ".values",
            ".flatten",
            ".chars",
            ".split(",
            ".join(",
        ]
        .iter()
        .any(|m| t.contains(m));
    }
    s
}

fn strip_ruby_comments(src: &str) -> Vec<(usize, String)> {
    let mut out = Vec::new();
    let mut in_pod = false;
    for (idx, raw) in src.lines().enumerate() {
        let t = raw.trim_start();
        if t.starts_with("=begin") {
            in_pod = true;
            out.push((idx + 1, String::new()));
            continue;
        }
        if in_pod {
            if t.starts_with("=end") {
                in_pod = false;
            }
            out.push((idx + 1, String::new()));
            continue;
        }
        let mut s = raw.to_string();
        if let Some(pos) = find_ruby_comment(&s) {
            s.truncate(pos);
        }
        out.push((idx + 1, s));
    }
    out
}

fn find_ruby_comment(s: &str) -> Option<usize> {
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
        } else if b == b'#' {
            return Some(i);
        }
        i += 1;
    }
    None
}

fn opens_ruby_block(t: &str) -> bool {
    t.starts_with("def ")
        || t.starts_with("if ")
        || t.starts_with("unless ")
        || t.starts_with("for ")
        || t.starts_with("while ")
        || t.starts_with("until ")
        || t.starts_with("begin")
        || t.starts_with("case ")
        || t.starts_with("class ")
        || t.starts_with("module ")
        || t.ends_with(" do")
        || t.contains(" do |")
}

fn extract_functions(src: &str) -> Vec<RubyFunction> {
    let lines = strip_ruby_comments(src);
    let mut funcs = Vec::new();
    let mut i = 0;
    while i < lines.len() {
        let (_ln, ref text) = lines[i];
        let trimmed = text.trim();
        if let Some(sig_rest) = trimmed.strip_prefix("def ") {
            let (name, params) = parse_ruby_sig(sig_rest);
            // Indentation, not `end` counting, delimits the body: a one-line block
            // (`if x then y end`, `map do |v| v end`) closes on the line that opens it,
            // so a per-line counter drifts and the method swallows every method after it.
            // A method ends at the first line that closes the scope (`end`, the next
            // `def`/`class`/`module`, a visibility keyword) at its own indentation or less.
            let def_indent = indent_of(text);
            let mut body = Vec::new();
            let mut k = i + 1;
            while k < lines.len() {
                let (bln, ref btxt) = lines[k];
                let bt = btxt.trim();
                if !bt.is_empty() && indent_of(btxt) <= def_indent && closes_ruby_scope(bt) {
                    break;
                }
                body.push((bln, btxt.clone()));
                k += 1;
            }
            funcs.push(RubyFunction {
                name,
                params,
                body_lines: body,
            });
            i = k.max(i + 1);
            continue;
        }
        i += 1;
    }
    funcs
}

/// Leading spaces of a line, used to place block boundaries.
fn indent_of(s: &str) -> usize {
    s.len() - s.trim_start().len()
}

/// A line that ends the scope opened by a `def` at the same indentation: the closing
/// `end`, the next method/class/module, or a visibility switch.  Lines inside a body are
/// more indented and never match.
fn closes_ruby_scope(t: &str) -> bool {
    t == "end"
        || t.starts_with("end ")
        || t.starts_with("end)")
        || t.starts_with("def ")
        || t.starts_with("class ")
        || t.starts_with("module ")
        || t == "private"
        || t == "protected"
        || t == "public"
        || t.starts_with("private ")
        || t.starts_with("protected ")
        || t.starts_with("public ")
}

fn parse_ruby_sig(sig: &str) -> (String, Vec<String>) {
    if let Some(lp) = sig.find('(') {
        let name = sig[..lp].trim().to_string();
        let rp = sig[lp + 1..].find(')').map(|p| lp + 1 + p).unwrap_or(sig.len());
        let params = sig[lp + 1..rp]
            .split(',')
            .map(|p| p.split('=').next().unwrap_or("").trim().to_string())
            .filter(|p| !p.is_empty())
            .collect();
        (name, params)
    } else {
        let name = sig.split_whitespace().next().unwrap_or("").to_string();
        (name, Vec::new())
    }
}

struct RubyAnalyzer<'a> {
    file: String,
    obligations_total: usize,
    obligations_proved_safe: usize,
    findings: Vec<Finding>,
    summaries: &'a RubySummaries,
    /// Names bound to a Hashes anywhere in this file (`@params = {}`, `Tilt = Hash.new`).
    hash_vars: HashSet<String>,
    non_nil_vars: HashSet<String>,
    array_vars: HashSet<String>,
    proc_ivars: HashSet<String>,
}

/// Names this file clearly assigns an Array to: an array literal, a slice, or the result
/// of an Array-returning operation (`select`, `map`, `split`, `caller`, ...). Indexing a
/// known Array with an integer never raises IndexError in Ruby - an out-of-range read is
/// `nil` - so such a subscript is safe even when the length is unknown.
fn collect_ruby_array_vars(src: &str) -> HashSet<String> {
    const ARRAY_METHODS: &[&str] = &[
        ".select",
        ".reject",
        ".map",
        ".collect",
        ".sort",
        ".sort_by",
        ".split",
        ".chars",
        ".to_a",
        ".keys",
        ".values",
        ".caller",
        ".flatten",
        ".uniq",
        ".compact",
        ".entries",
        ".lines",
        ".scan",
        ".each_slice",
        ".first(",
        ".take(",
        ".drop(",
        ".dup",
        ".clone",
        ".backtrace",
        ".to_list",
        "Array.new",
    ];
    let mut out = HashSet::new();
    for raw in src.lines() {
        let line = raw.trim();
        let Some((lhs, rhs)) = line.split_once('=') else {
            continue;
        };
        if rhs.starts_with('=') || lhs.ends_with('=') || lhs.ends_with('!') || lhs.ends_with('>') {
            continue;
        }
        let name = lhs.split_whitespace().last().unwrap_or("").trim();
        if name.is_empty()
            || !name
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '@')
        {
            continue;
        }
        let rhs_t = rhs.trim();
        let is_array = (rhs_t.starts_with('[') && rhs_t.ends_with(']'))
            || rhs_t.contains("[0..")
            || rhs_t.contains("[1..")
            || ARRAY_METHODS.iter().any(|m| rhs_t.contains(m));
        if is_array {
            out.insert(name.to_string());
            out.insert(name.trim_start_matches('@').to_string());
        }
    }
    out
}

/// Names this file assigns a value that is always non-nil: collection and string
/// literals, `Hash.new`/`Array.new`, and numeric literals. A later `@x.length` or
/// `@x.empty?` on such an ivar or local cannot raise NoMethodError on nil.
fn collect_ruby_non_nil_vars(src: &str) -> HashSet<String> {
    let mut out = HashSet::new();
    for raw in src.lines() {
        let line = raw.trim();
        let Some((lhs, rhs)) = line.split_once('=') else {
            continue;
        };
        if rhs.starts_with('=') || lhs.ends_with('=') || lhs.ends_with('!') {
            continue;
        }
        let name = lhs.split_whitespace().last().unwrap_or("").trim();
        if name.is_empty() || !name.chars().all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '@') {
            continue;
        }
        let rhs_t = rhs.trim();
        let literal = rhs_t.starts_with('[')
            || rhs_t.starts_with('{')
            || rhs_t.starts_with('"')
            || rhs_t.starts_with('\'')
            || rhs_t.starts_with("Hash.new")
            || rhs_t.starts_with("Array.new")
            || rhs_t.starts_with('%')
            // `to_h`/`to_a` are total conversions: `nil.to_h` is `{}`, `nil.to_a` is `[]`,
            // so `@params = params.to_h` makes every later `@params.size` safe.
            || rhs_t.ends_with(".to_h")
            || rhs_t.ends_with(".to_a")
            || rhs_t.parse::<i64>().is_ok();
        if literal {
            out.insert(name.to_string());
            out.insert(name.trim_start_matches('@').to_string());
        }
    }
    out
}

/// `&block` parameters are Procs.
fn ruby_amp_params(params: &[String]) -> HashSet<String> {
    let mut out = HashSet::new();
    for p in params {
        // Only `&block` is a Proc; a plain parameter is not.
        let Some(name) = p.trim().strip_prefix('&') else {
            continue;
        };
        let name = name.trim();
        if !name.is_empty() && name.chars().all(|c| c.is_ascii_alphanumeric() || c == '_') {
            out.insert(name.to_string());
        }
    }
    out
}

fn ruby_assigns_proc(lhs: &str, rhs: &str) -> Option<String> {
    let rhs = rhs.trim();
    if rhs.starts_with('=') || lhs.ends_with('=') || lhs.ends_with('!') {
        return None;
    }
    let name = lhs.split_whitespace().last()?.trim();
    if name.is_empty()
        || !name.chars().all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '@')
    {
        return None;
    }
    Some(name.to_string())
}

fn ruby_rhs_is_proc(rhs: &str, known: &HashSet<String>) -> bool {
    let r = rhs.trim();
    if r.starts_with("proc")
        || r.starts_with("lambda")
        || r.starts_with("->")
        || r.starts_with("Proc.new")
    {
        return true;
    }
    let name = extract_trailing_ident(r);
    !name.is_empty() && (known.contains(name) || known.contains(name.trim_start_matches('@')))
}

/// Locals of one function that hold a Proc: its own `&block` parameter and the names its
/// own body assigns a Proc to.  Scope matters -- a `body` that another method fills with a
/// Proc must not turn this method's `body[0]` into a `Proc#call`.
fn collect_ruby_proc_locals(body: &[(usize, String)], params: &[String]) -> HashSet<String> {
    let mut out = ruby_amp_params(params);
    for _ in 0..3 {
        let mut added = false;
        for (_ln, line) in body {
            let Some((lhs, rhs)) = line.trim().split_once('=') else {
                continue;
            };
            let Some(name) = ruby_assigns_proc(lhs, rhs) else {
                continue;
            };
            if name.starts_with('@') {
                continue;
            }
            if ruby_rhs_is_proc(rhs, &out) && out.insert(name) {
                added = true;
            }
        }
        if !added {
            break;
        }
    }
    out
}

/// Ivars the file fills with a Proc (object-level state, e.g. `@transformer = block` in
/// `map!` and the guarded `@transformer[data]` in `<<` of another method).
fn collect_ruby_proc_ivars(src: &str) -> HashSet<String> {
    let mut out = HashSet::new();
    for raw in src.lines() {
        if let Some(rest) = raw.trim().strip_prefix("def ") {
            for part in rest.split([',', '(', ')']) {
                if let Some(name) = part.trim().strip_prefix('&') {
                    let name = name.trim();
                    if !name.is_empty()
                        && name.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')
                    {
                        out.insert(name.to_string());
                    }
                }
            }
        }
    }
    let mut ivars = HashSet::new();
    for _ in 0..3 {
        let mut added = false;
        for raw in src.lines() {
            let Some((lhs, rhs)) = raw.trim().split_once('=') else {
                continue;
            };
            let Some(name) = ruby_assigns_proc(lhs, rhs) else {
                continue;
            };
            if !ruby_rhs_is_proc(rhs, &out) {
                continue;
            }
            if out.insert(name.clone()) {
                added = true;
            }
            if name.starts_with('@') && ivars.insert(name.trim_start_matches('@').to_string()) {
                added = true;
            }
            if out.insert(name.trim_start_matches('@').to_string()) {
                added = true;
            }
        }
        if !added {
            break;
        }
    }
    ivars
}

/// Receiver names that a `[...]` subscript cannot index positionally: `self` (an object
/// with its own `[]`), `Hash`-typed locals, and any name this file assigns a Hash.
fn collect_ruby_hash_vars(src: &str) -> HashSet<String> {
    let mut out = HashSet::new();
    for raw in src.lines() {
        let line = raw.trim();
        // A receiver that answers `key?` / `fetch` / `delete` / `dig` is a Hash.
        for call in [
            ".key?(",
            ".has_key?(",
            ".fetch(",
            ".store(",
            ".dig(",
            ".each_pair",
            ".merge!",
            ".merge(",
            ".values_at(",
        ] {
            if let Some(pos) = line.find(call) {
                let name = extract_trailing_ident(&line[..pos]);
                if !name.is_empty() {
                    out.insert(name.trim_start_matches('@').to_string());
                }
            }
        }
        // `delete`/`keys`/`values` are Hash answers; arrays also answer `delete_if`
        // and `values`, so those two are deliberately not used as evidence.
        for call in [
            ".delete(",
            ".keys(",
            ".keys.",
            ".values(",
            ".each_key",
            ".each_value",
            ".have_key?(",
            ".transform_keys",
            ".transform_values",
            ".each_with_object(",
        ] {
            if let Some(pos) = line.find(call) {
                let name = extract_trailing_ident(&line[..pos]);
                if !name.is_empty() {
                    out.insert(name.trim_start_matches('@').to_string());
                }
            }
        }
        let Some((lhs, rhs)) = line.split_once("=") else {
            continue;
        };
        if rhs.starts_with('=') || lhs.ends_with('=') || lhs.ends_with('!') {
            continue;
        }
        let rhs_t = rhs.trim();
        let makes_hash = rhs_t.starts_with('{')
            || rhs_t.starts_with("Hash.new")
            || rhs_t.ends_with(".to_h")
            || rhs_t.contains(".to_h {")
            || rhs_t.starts_with("IndifferentHash.new");
        if !makes_hash {
            continue;
        }
        let name = lhs
            .trim()
            .trim_start_matches("@")
            .trim_start_matches("@@")
            .split_whitespace()
            .last()
            .unwrap_or("")
            .trim_end_matches(',');
        if !name.is_empty()
            && name
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '@')
        {
            out.insert(name.trim_start_matches('@').to_string());
        }
    }
    out
}

/// Last identifier of a receiver expression: `settings.templates` -> `templates`.
fn ruby_receiver_root(recv: &str) -> &str {
    let t = recv.trim();
    let tail = t.rsplit('.').next().unwrap_or(t);
    tail.trim_start_matches('@')
}

/// Blanks the contents of Ruby string and regexp literals so that pattern text such as
/// `"abc[1]"` or `'a % b'` is not read as an index or an operator.  Interpolation
/// (`"#{expr}"`) stays code.  Byte length and column positions are preserved.
fn mask_ruby_literals(line: &str) -> String {
    let bytes = line.as_bytes();
    let mut out: Vec<u8> = bytes.to_vec();
    let mut i = 0;
    while i < bytes.len() {
        let c = bytes[i];
        if c == b'"' || c == b'\'' {
            let quote = c;
            let mut j = i + 1;
            while j < bytes.len() {
                if bytes[j] == b'\\' {
                    out[j] = b' ';
                    if j + 1 < bytes.len() {
                        out[j + 1] = b' ';
                    }
                    j += 2;
                    continue;
                }
                if bytes[j] == quote {
                    break;
                }
                // `#{ … }` inside a double-quoted string is code: keep it.
                if quote == b'"' && bytes[j] == b'#' && j + 1 < bytes.len() && bytes[j + 1] == b'{' {
                    let mut depth = 0usize;
                    let mut k = j + 1;
                    while k < bytes.len() {
                        match bytes[k] {
                            b'{' => depth += 1,
                            b'}' => {
                                depth -= 1;
                                if depth == 0 {
                                    k += 1;
                                    break;
                                }
                            }
                            _ => {}
                        }
                        k += 1;
                    }
                    j = k;
                    continue;
                }
                out[j] = b' ';
                j += 1;
            }
            i = j + 1;
            continue;
        }
        // A `/` right after an operator or an opening bracket starts a regexp literal.
        if c == b'/' {
            let mut p = i;
            while p > 0 && (bytes[p - 1] == b' ' || bytes[p - 1] == b'\t') {
                p -= 1;
            }
            let regex_start = p == 0
                || matches!(
                    bytes[p - 1],
                    b'=' | b'(' | b',' | b'!' | b'~' | b'&' | b'|' | b'?' | b':' | b';' | b'{' | b'['
                );
            if regex_start && i + 1 < bytes.len() {
                let mut j = i + 1;
                let mut closed = None;
                while j < bytes.len() {
                    if bytes[j] == b'\\' {
                        j += 2;
                        continue;
                    }
                    if bytes[j] == b'/' {
                        closed = Some(j);
                        break;
                    }
                    j += 1;
                }
                if let Some(end) = closed {
                    for k in (i + 1)..end {
                        out[k] = b' ';
                    }
                    i = end + 1;
                    continue;
                }
            }
        }
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

impl<'a> RubyAnalyzer<'a> {
    fn emit(&mut self, line: usize, class: &str, verdict: &str, message: String) {
        self.findings.push(Finding {
            file: self.file.clone(),
            line,
            class: class.to_string(),
            verdict: verdict.to_string(),
            message,
        });
    }

    fn analyze_function(&mut self, func: &RubyFunction) {
        let mut env = RubyEnv::default();
        env.proc_locals = collect_ruby_proc_locals(&func.body_lines, &func.params);
        for p in &func.params {
            // `*rest` is always an Array, so `rest.empty?` / `rest.length` cannot be a
            // nil dereference.  A block parameter (`&blk`) may be nil.
            let splat = p.starts_with('*');
            let name = p.trim_start_matches(['*', '&']).to_string();
            if name.is_empty() {
                continue;
            }
            env.nils
                .insert(name.clone(), if splat { NilState::NonNil } else { NilState::Nilable });
            env.intervals.insert(name, Interval::top());
        }
        // Members the file itself assigns collection/string literals to are non-nil.
        for name in &self.non_nil_vars {
            env.nils.entry(name.clone()).or_insert(NilState::NonNil);
        }
        self.analyze_block(&func.body_lines, env);
    }

    fn analyze_block(&mut self, lines: &[(usize, String)], mut env: RubyEnv) {
        let mut i = 0;
        while i < lines.len() {
            let (ln, ref raw) = lines[i];
            let t = raw.trim();
            if t.is_empty() {
                i += 1;
                continue;
            }

            // Postfix guard: `return ... if cond` / `raise ... if cond`
            if (t.starts_with("return ") || t.starts_with("raise ")) && t.contains(" if ") {
                if let Some((_act, cond)) = t.split_once(" if ") {
                    apply_ruby_negated_guard(cond.trim(), &mut env);
                    record_ruby_offset_guard(cond.trim(), &mut env);
                }
                i += 1;
                continue;
            }
            if (t.starts_with("return ") || t.starts_with("raise ")) && t.contains(" unless ") {
                if let Some((_act, cond)) = t.split_once(" unless ") {
                    apply_ruby_positive_guard(cond.trim(), &mut env);
                }
                i += 1;
                continue;
            }

            // `while i < arr.length` / `while i <= arr.size`
            if t.starts_with("while ") && !t.contains(" do") {
                let cond = t.strip_prefix("while ").unwrap_or("").trim();
                let mut loop_env = env.clone();
                apply_ruby_positive_guard(cond, &mut loop_env);
                if let Some((lhs, rhs)) = cond.split_once('<') {
                    let var = lhs.trim();
                    let hi = rhs.trim().trim_start_matches('=').trim();
                    let bound = hi.strip_suffix(".length").or_else(|| hi.strip_suffix(".size"));
                    if !var.is_empty() && var.chars().all(|c| c.is_ascii_alphanumeric() || c == '_') {
                        if let Some(arr) = bound {
                            let arr_name = arr.trim().to_string();
                            loop_env.loop_bounds.insert(var.to_string(), arr_name);
                            loop_env.intervals.insert(var.to_string(), Interval { min: 0, max: IV_MAX });
                        }
                    }
                }
                let (body, next_i) = collect_end_block(lines, i);
                self.analyze_block(&body, loop_env);
                i = next_i;
                continue;
            }

            // `for i in 0...arr.length`
            if t.starts_with("for ") && t.contains(" in ") {
                let mut loop_env = env.clone();
                apply_ruby_for_loop(t, &mut loop_env);
                let (body, next_i) = collect_end_block(lines, i);
                self.analyze_block(&body, loop_env);
                i = next_i;
                continue;
            }

            // `if cond ... [else ...] end`
            if t.starts_with("if ") {
                let cond = t.strip_prefix("if ").unwrap_or("").trim();
                let mut then_env = env.clone();
                let mut else_env = env.clone();
                apply_ruby_positive_guard(cond, &mut then_env);
                apply_ruby_negated_guard(cond, &mut else_env);
                let (then_body, else_body, next_i) = collect_if_else_end(lines, i);
                self.analyze_block(&then_body, then_env);
                if !else_body.is_empty() {
                    self.analyze_block(&else_body, else_env);
                }
                // `if s.length != 4 then raise ... end` fixes the length afterwards.
                if ruby_block_exits(&then_body) {
                    if let Some((recv, n)) = ruby_length_inequality(cond) {
                        env.len_guard.insert(recv, n);
                    }
                }
                i = next_i;
                continue;
            }

            // A block parameter is an element of the collection being iterated; it is
            // bound before the block body runs, so it is never nil on entry. This must
            // happen before the checks so that `body.map! { |s| s.upcase }` on one line
            // already knows `s`.
            if t.contains(" do |") || t.contains("{ |") || t.contains("do |") {
                if let Some(p1) = t.find('|') {
                    if let Some(p2) = t[p1 + 1..].find('|') {
                        for param in t[p1 + 1..p1 + 1 + p2].split(',') {
                            let pn = param.trim();
                            if !pn.is_empty() {
                                env.nils.insert(pn.to_string(), NilState::NonNil);
                            }
                        }
                    }
                }
            }

            // String and regexp literals are data, not code: `"abc[1]".size` must not read
            // as an index and `'a % b'.length` must not read as a modulo.
            let masked = mask_ruby_literals(t);
            self.check_nil_deref(&masked, &env, ln);
            self.check_div_by_zero(&masked, &env, ln);
            self.check_oob(&masked, &env, ln);
            self.check_type_errors(t, &env, ln);

            self.update_state(t, &mut env);
            i += 1;
        }
    }

    fn check_nil_deref(&mut self, t: &str, env: &RubyEnv, line: usize) {
        for meth in [".length", ".size", ".strip", ".upcase", ".downcase", ".empty?"] {
            if let Some(pos) = t.find(meth) {
                // Skip safe navigation `&.length`
                if pos > 0 && t.as_bytes()[pos - 1] == b'&' {
                    continue;
                }
                let var = extract_trailing_ident(&t[..pos]);
                // `$2.upcase` reaches this rule as the literal `2`: an Integer literal is
                // never nil, so "potentially nil" would be a false claim.
                if !var.is_empty() && var.chars().all(|c| c.is_ascii_digit() || c == '.') {
                    continue;
                }
                if !var.is_empty() {
                    self.obligations_total += 1;
                    // The conversion methods always return a value: `nil.to_s` is `""`,
                    // `nil.to_i` is `0`. A call chained onto one cannot be nil.
                    if is_ruby_total_conversion(var)
                        || self
                            .summaries
                            .get(var)
                            .map_or(false, |s| s.returns_total && !s.can_return_nil)
                    {
                        self.obligations_proved_safe += 1;
                        continue;
                    }
                    // A truthiness or nil test earlier in the same `&&`/`||` chain keeps
                    // the call from running on nil, e.g. `req.GET and not req.GET.empty?`.
                    let recv = ruby_receiver_path(&t[..pos]);
                    if ruby_short_circuit_guards(&t[..pos], &recv) {
                        self.obligations_proved_safe += 1;
                        continue;
                    }
                    let st = env.nils.get(var).copied().unwrap_or(NilState::Unknown);
                    match st {
                        NilState::NonNil => self.obligations_proved_safe += 1,
                        NilState::DefinitelyNil => self.emit(
                            line,
                            "ruby-nil-deref",
                            "proved-defect",
                            format!("Method call `{var}{meth}` on definitely nil value"),
                        ),
                        NilState::Nilable | NilState::Unknown => self.emit(
                            line,
                            "ruby-nil-deref",
                            "possible-defect",
                            format!("Method call `{var}{meth}` on potentially nil `{var}`"),
                        ),
                    }
                }
            }
        }
    }

    fn check_div_by_zero(&mut self, t: &str, env: &RubyEnv, line: usize) {
        for op in [" / ", " % "] {
            if let Some((lhs, rhs)) = t.split_once(op) {
                // `String#%` formats its operand; only numeric receivers divide.
                if op == " % " && self.ruby_string_receiver(lhs, env) {
                    self.obligations_total += 1;
                    self.obligations_proved_safe += 1;
                    continue;
                }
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
                        "ruby-div-by-zero",
                        "proved-defect",
                        format!("ZeroDivisionError: `{rhs_tok}` is 0"),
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
                            "ruby-div-by-zero",
                            "possible-defect",
                            format!("Potential ZeroDivisionError: `{rhs_tok}` may be 0"),
                        ),
                    }
                }
            }
        }
    }

    fn check_oob(&mut self, t: &str, env: &RubyEnv, line: usize) {
        let bytes = t.as_bytes();
        let mut i = 0;
        while i < bytes.len() {
            if bytes[i] == b'[' && i > 0 {
                let prev = bytes[i - 1];
                let is_percent_lit = i >= 2
                    && bytes[i - 2] == b'%'
                    && matches!(prev, b'w' | b'W' | b'i' | b'I' | b'q' | b'Q' | b'r' | b'x' | b's');
                if !is_percent_lit && (prev.is_ascii_alphanumeric() || prev == b'_') {
                    let arr = extract_trailing_ident(&t[..i]);
                    if let Some(close_rel) = t[i + 1..].find(']') {
                        let idx_expr = t[i + 1..i + 1 + close_rel].trim();
                        if !arr.is_empty()
                            && !idx_expr.is_empty()
                            && env.types.get(arr) != Some(&RubyTy::Hash)
                            && !is_ruby_hash_or_slice(arr, idx_expr)
                        {
                            // `h[k] = v` is `Array#[]=`, which never raises for any
                            // index (it pads the array), so a write target is not an
                            // out-of-bounds read. A Hash receiver has no positional
                            // bound at all, and `blk[*args]` calls a Proc.
                            let tail = &t[i + 1 + close_rel + 1..];
                            // A constant receiver such as `Tilt` or `self.class` is an
                            // object, so `Foo[...]` calls `Foo.[]`; it is not positional
                            // indexing unless this file gives the constant an Array literal.
                            let constant_receiver = arr
                                .chars()
                                .next()
                                .is_some_and(|c| c.is_ascii_uppercase())
                                && !env.array_lens.contains_key(arr);
                            // A key that is not an integer cannot be a positional index, so it
                            // can never be out of bounds: string/symbol keys, regexes, capture
                            // variables and `x.to_s`-style conversions are Hash or String
                            // lookups (`Hash#[]` and `String#[]` return nil off the end).
                            let string_key = [
                                ".to_sym",
                                ".to_s",
                                ".to_str",
                                ".inspect",
                                ".intern",
                                ".downcase",
                                ".upcase",
                                ".name",
                            ]
                            .iter()
                            .any(|s| idx_expr.ends_with(s))
                                || idx_expr.starts_with(':')
                                || idx_expr.starts_with('%')
                                || idx_expr.starts_with('$')
                                || idx_expr.starts_with('"')
                                || idx_expr.starts_with('\'');
                            // `self.class[key]` calls `[]` on the class object itself (a
                            // registry lookup), it does not index the receiver positionally.
                            let hash_like = arr == "self"
                                || arr == "class"
                                || arr.ends_with(".class")
                                || env.match_vars.contains(arr)
                                || self.hash_vars.contains(ruby_receiver_root(arr))
                                || self.hash_vars.contains(arr.trim_start_matches('@'))
                                || constant_receiver
                                || string_key
                                || env.types.get(arr) == Some(&RubyTy::String)
                                || is_ruby_total_conversion(arr);
                            // `arr[i] || fallback`: a nil from a read past the end is
                            // consumed by the fallback, so the read cannot spread nil.
                            let nil_consumed = tail.trim_start().starts_with("||")
                                || tail.trim_start().starts_with("or ");
                            // On a Proc `[]` is `Proc#call`; a `case arr[i]` subject only
                            // compares the value, so a nil cannot be dereferenced there.
                            let proc_like = if let Some(iv) = arr.strip_prefix('@') {
                                self.proc_ivars.contains(iv)
                            } else {
                                env.proc_locals.contains(ruby_receiver_root(arr))
                            };
                            let case_subject =
                                t.trim_start().starts_with("case ") && tail.trim().is_empty();
                            if hash_like
                                || proc_like
                                || case_subject
                                || nil_consumed
                                || subscript_is_write_target(tail)
                                || idx_expr.starts_with('*')
                            {
                                self.obligations_total += 1;
                                self.obligations_proved_safe += 1;
                                i += close_rel + 2;
                                continue;
                            }
                            self.obligations_total += 1;
                            let idx_iv = self.eval_interval(idx_expr, env);
                            if let Some(&len) = env.len_guard.get(arr) {
                                if idx_iv.min >= 0 && idx_iv.max < len {
                                    self.obligations_proved_safe += 1;
                                    i += close_rel + 2;
                                    continue;
                                }
                            }
                            if let Some(&len) = env.array_lens.get(arr) {
                                if idx_iv.min >= 0 && idx_iv.max < len {
                                    self.obligations_proved_safe += 1;
                                } else if idx_iv.min >= len || idx_iv.max < 0 {
                                    self.emit(
                                        line,
                                        "ruby-oob",
                                        "proved-defect",
                                        format!("Index `{idx_expr}` out of bounds for `{arr}` (length {len})"),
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
                                            "ruby-oob",
                                            "possible-defect",
                                            format!("Index `{idx_expr}` may be out of bounds for `{arr}` (length {len})"),
                                        ),
                                    }
                                }
                            } else if env.loop_bounds.get(idx_expr).map(|s| s.as_str()) == Some(arr)
                                && idx_iv.min >= 0
                            {
                                self.obligations_proved_safe += 1;
                            } else if ruby_offset_guarded(env, arr, idx_expr) {
                                self.obligations_proved_safe += 1;
                            } else if self.array_vars.contains(ruby_receiver_root(arr))
                                || self.array_vars.contains(arr.trim_start_matches('@'))
                            {
                                // A known Array answers `[]` for any integer: an
                                // out-of-range read is `nil`, not an IndexError.
                                self.obligations_proved_safe += 1;
                            } else {
                                self.emit(
                                    line,
                                    "ruby-oob",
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

    fn check_type_errors(&mut self, t: &str, env: &RubyEnv, line: usize) {
        if let Some((lhs, rhs)) = t.split_once(" + ") {
            let l_tok = extract_trailing_ident(lhs);
            let r_tok = extract_leading_expr(rhs);
            if !l_tok.is_empty() && !r_tok.is_empty() {
                let lt = self.eval_type(l_tok, env);
                let rt = self.eval_type(r_tok, env);
                if matches!((lt, rt), (RubyTy::String, RubyTy::Int) | (RubyTy::Int, RubyTy::String)) {
                    self.obligations_total += 1;
                    self.emit(
                        line,
                        "ruby-type-error",
                        "proved-defect",
                        format!("TypeError: implicit conversion in `{l_tok} + {r_tok}` ({lt:?} + {rt:?})"),
                    );
                }
            }
        }
    }

    /// `true` when the left operand of `%` is a String, so the operator is formatting.
    fn ruby_string_receiver(&self, lhs: &str, env: &RubyEnv) -> bool {
        let l = lhs.trim();
        if l.starts_with('"') || l.starts_with('\'') {
            return true;
        }
        // The immediate receiver is the literal at the end of the left-hand side, e.g.
        // `cond ? hex(16) : '%032x' % n`.
        if l.ends_with('"') || l.ends_with('\'') {
            return true;
        }
        let tok = extract_trailing_ident(l);
        !tok.is_empty()
            && (env.types.get(tok) == Some(&RubyTy::String) || is_ruby_total_conversion(tok))
    }

    fn eval_type(&self, tok: &str, env: &RubyEnv) -> RubyTy {
        if tok.starts_with('"') || tok.starts_with('\'') {
            return RubyTy::String;
        }
        if tok.parse::<i64>().is_ok() {
            return RubyTy::Int;
        }
        env.types.get(tok).copied().unwrap_or(RubyTy::Unknown)
    }

    fn update_state(&self, stmt: &str, env: &mut RubyEnv) {
        if let Some((lhs_raw, rhs_raw)) = stmt.split_once('=') {
            if lhs_raw.ends_with('!') || lhs_raw.ends_with('=') || lhs_raw.ends_with('<') || lhs_raw.ends_with('>') || rhs_raw.starts_with('=') {
                return;
            }
            let var_name = lhs_raw.trim().to_string();
            if var_name.is_empty() || var_name.contains(' ') {
                return;
            }
            let rhs = rhs_raw.trim();
            // `Array#join` / `Hash#join` always answer a String, so `x = [...] .join(';')`
            // followed by `x % args` is formatting, not a modulo.
            if let Some((_, tail)) = rhs.rsplit_once(".join") {
                let tt = tail.trim();
                if tt.is_empty()
                    || tt.starts_with('(')
                    || ((tt.starts_with('"') || tt.starts_with('\'')) && tt.ends_with(tt.chars().next().unwrap()))
                {
                    env.types.insert(var_name.clone(), RubyTy::String);
                }
            }
            if rhs == "nil" {
                env.nils.insert(var_name.clone(), NilState::DefinitelyNil);
                env.types.insert(var_name, RubyTy::Nil);
                return;
            }
            if rhs.contains(".match(")
                || rhs.contains(".match ")
                || rhs.contains("=~")
                || (rhs.starts_with('/') && rhs.rfind('/').map_or(false, |p| p > 0))
                || rhs.contains(".match_data")
            {
                env.match_vars.insert(var_name);
                return;
            }
            if (rhs.starts_with('"') && rhs.ends_with('"')) || (rhs.starts_with('\'') && rhs.ends_with('\'')) {
                env.nils.insert(var_name.clone(), NilState::NonNil);
                env.types.insert(var_name.clone(), RubyTy::String);
                return;
            }
            if rhs.ends_with(".to_h") || rhs.starts_with("Hash.new") || (rhs.starts_with('{') && rhs.ends_with('}')) {
                env.nils.insert(var_name.clone(), NilState::NonNil);
                env.types.insert(var_name, RubyTy::Hash);
                return;
            }
            if rhs.starts_with('[') && rhs.ends_with(']') {
                let inner = rhs[1..rhs.len() - 1].trim();
                let len = if inner.is_empty() { 0 } else { inner.split(',').count() as i64 };
                env.array_lens.insert(var_name.clone(), len);
                env.nils.insert(var_name.clone(), NilState::NonNil);
                env.types.insert(var_name, RubyTy::Array);
                return;
            }
            if let Some(lp) = rhs.find('(') {
                let callee = rhs[..lp].trim();
                if let Some(sum) = self.summaries.get(callee) {
                    if sum.can_return_nil {
                        env.nils.insert(var_name.clone(), NilState::Nilable);
                    } else {
                        env.nils.insert(var_name.clone(), NilState::NonNil);
                    }
                    if sum.can_return_zero {
                        env.intervals.insert(var_name, Interval::exact(0));
                    } else {
                        env.intervals.insert(var_name, Interval::top());
                    }
                    return;
                }
            }
            // `n = s.length - i` records how much of `s` remains past offset `i`.
            if let Some((l, r)) = rhs.split_once(" - ") {
                let recv = l
                    .trim()
                    .strip_suffix(".length")
                    .or_else(|| l.trim().strip_suffix(".size"));
                if let (Some(recv), true) = (recv, !r.trim().is_empty()) {
                    let recv = recv.trim().to_string();
                    let base = r.trim().to_string();
                    if recv.chars().all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '@')
                        && base.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')
                    {
                        env.remaining.insert(var_name.clone(), (recv, base));
                    }
                }
            }
            let iv = self.eval_interval(rhs, env);
            env.intervals.insert(var_name.clone(), iv);
            env.nils.insert(var_name.clone(), NilState::NonNil);
            if rhs.parse::<i64>().is_ok() {
                env.types.insert(var_name, RubyTy::Int);
            }
        }
    }

    fn eval_interval(&self, expr: &str, env: &RubyEnv) -> Interval {
        let e = expr.trim();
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

fn apply_ruby_positive_guard(cond: &str, env: &mut RubyEnv) {
    for part in cond.split("&&") {
        let p = part.trim();
        if let Some(v) = p.strip_suffix(".nil?") {
            env.nils.insert(v.trim().to_string(), NilState::DefinitelyNil);
        } else if let Some((lhs, rhs)) = p.split_once("!=") {
            let l = lhs.trim();
            let r = rhs.trim();
            if r == "nil" {
                env.nils.insert(l.to_string(), NilState::NonNil);
            } else if r == "0" {
                env.non_zero_vars.insert(l.to_string());
            }
        } else if let Some((lhs, rhs)) = p.split_once("==") {
            let l = lhs.trim();
            let r = rhs.trim();
            if r == "0" {
                env.intervals.insert(l.to_string(), Interval::exact(0));
            }
        }
    }
}

fn apply_ruby_negated_guard(cond: &str, env: &mut RubyEnv) {
    for part in cond.split("||") {
        let p = part.trim();
        if let Some(v) = p.strip_suffix(".nil?") {
            env.nils.insert(v.trim().to_string(), NilState::NonNil);
        } else if let Some((lhs, rhs)) = p.split_once("==") {
            let l = lhs.trim();
            let r = rhs.trim();
            if r == "nil" {
                env.nils.insert(l.to_string(), NilState::NonNil);
            } else if r == "0" {
                env.non_zero_vars.insert(l.to_string());
            }
        } else if let Some((lhs, rhs)) = p.split_once("!=") {
            let l = lhs.trim();
            let r = rhs.trim();
            if r == "0" {
                env.intervals.insert(l.to_string(), Interval::exact(0));
            }
        }
    }
}

/// True when a block body always leaves the enclosing scope.
fn ruby_block_exits(body: &[(usize, String)]) -> bool {
    body.last().map_or(false, |(_, l)| {
        let t = l.trim();
        t.starts_with("raise ") || t == "raise" || t.starts_with("return ") || t.starts_with("next ")
    })
}

/// `if s.length != 4` -> (`s`, 4): after the guard fires and exits, the length is known.
fn ruby_length_inequality(cond: &str) -> Option<(String, i64)> {
    let (lhs, rhs) = cond.split_once("!=")?;
    let recv = lhs.trim().strip_suffix(".length").or_else(|| lhs.trim().strip_suffix(".size"))?;
    let n = rhs.trim().parse::<i64>().ok()?;
    let recv = recv.trim();
    if recv.is_empty() || !recv.chars().all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '@') {
        return None;
    }
    Some((recv.to_string(), n))
}

/// Records `s.length - i >= k` for a `return ... if n < k` guard on a remaining count.
fn record_ruby_offset_guard(cond: &str, env: &mut RubyEnv) {
    let Some((lhs, rhs)) = cond.split_once('<') else {
        return;
    };
    let Some(k) = rhs.trim().parse::<i64>().ok() else {
        return;
    };
    let var = lhs.trim();
    if let Some((recv, base)) = env.remaining.get(var).cloned() {
        env.offset_bounds.push((recv, base, k - 1));
    }
}

/// `s[i + 2]` is in bounds when `s.length - i >= 3` was established.
fn ruby_offset_guarded(env: &RubyEnv, arr: &str, idx_expr: &str) -> bool {
    let idx = idx_expr.trim();
    let (base, extra) = match idx.split_once('+') {
        Some((l, r)) => match r.trim().parse::<i64>() {
            Ok(v) => (l.trim(), v),
            Err(_) => return false,
        },
        None => (idx, 0),
    };
    if base.is_empty() || !base.chars().all(|c| c.is_ascii_alphanumeric() || c == '_') {
        return false;
    }
    env.offset_bounds
        .iter()
        .any(|(recv, b, k)| recv == arr && b == base && extra <= *k)
}

fn apply_ruby_for_loop(header: &str, env: &mut RubyEnv) {
    let rest = header.strip_prefix("for ").unwrap_or(header);
    let Some((var_p, range_p)) = rest.split_once(" in ") else {
        return;
    };
    let var = var_p.trim().to_string();
    let range = range_p.trim();
    if let Some((lo_s, hi_s)) = range.split_once("...") {
        let lo = lo_s.trim().parse::<i64>().unwrap_or(0);
        let hi_t = hi_s.trim();
        if let Some(arr) = hi_t.strip_suffix(".length").or_else(|| hi_t.strip_suffix(".size")) {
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

fn collect_end_block(lines: &[(usize, String)], start_idx: usize) -> (Vec<(usize, String)>, usize) {
    let mut body = Vec::new();
    let mut depth = 1isize;
    let mut k = start_idx + 1;
    while k < lines.len() && depth > 0 {
        let (ln, ref txt) = lines[k];
        let bt = txt.trim();
        if bt == "end" {
            depth -= 1;
            if depth == 0 {
                k += 1;
                break;
            }
        } else if opens_ruby_block(bt) {
            depth += 1;
        }
        if depth > 0 {
            body.push((ln, txt.clone()));
        }
        k += 1;
    }
    (body, k)
}

fn collect_if_else_end(
    lines: &[(usize, String)],
    start_idx: usize,
) -> (Vec<(usize, String)>, Vec<(usize, String)>, usize) {
    let mut then_body = Vec::new();
    let mut else_body = Vec::new();
    let mut in_else = false;
    let mut depth = 1isize;
    let mut k = start_idx + 1;
    while k < lines.len() && depth > 0 {
        let (ln, ref txt) = lines[k];
        let bt = txt.trim();
        if bt == "end" {
            depth -= 1;
            if depth == 0 {
                k += 1;
                break;
            }
        } else if bt == "else" && depth == 1 {
            in_else = true;
            k += 1;
            continue;
        } else if opens_ruby_block(bt) {
            depth += 1;
        }
        if depth > 0 {
            if in_else {
                else_body.push((ln, txt.clone()));
            } else {
                then_body.push((ln, txt.clone()));
            }
        }
        k += 1;
    }
    (then_body, else_body, k)
}

/// The receiver expression ending at `prefix`, including dotted paths such as
/// `req.GET`, so a guard can be matched against the same expression.
fn ruby_receiver_path(prefix: &str) -> String {
    let t = prefix.trim_end();
    let bytes = t.as_bytes();
    let mut start = bytes.len();
    while start > 0 {
        let b = bytes[start - 1];
        if b.is_ascii_alphanumeric() || b == b'_' || b == b'@' || b == b'$' || b == b'.' {
            start -= 1;
        } else {
            break;
        }
    }
    t[start..].trim_start_matches('.').to_string()
}

/// True when an earlier part of the same short-circuit chain guarantees that
/// `recv` is not nil: `recv and not recv.empty?`, `recv && recv.size > 0`,
/// `recv.nil? || recv.empty?`.  `recv.nil? &&` does not qualify -- it tests the
/// opposite direction.
fn ruby_short_circuit_guards(prefix: &str, recv: &str) -> bool {
    if recv.is_empty() {
        return false;
    }
    for form in ["and", "&&"] {
        let pat = format!("{recv} {form}");
        if prefix.contains(&pat) {
            return true;
        }
    }
    prefix.contains(&format!("{recv}.nil? ||"))
}

fn extract_trailing_ident(s: &str) -> &str {
    let t = s.trim_end();
    let bytes = t.as_bytes();
    let mut start = bytes.len();
    while start > 0 {
        let b = bytes[start - 1];
        if b.is_ascii_alphanumeric() || b == b'_' || b == b'@' {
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

/// `true` when the text after a `]` makes the subscript an assignment target.
fn subscript_is_write_target(rest: &str) -> bool {
    let r = rest.trim_start();
    if r.starts_with("=>") || r.starts_with("==") {
        return false;
    }
    r.starts_with('=') || r.starts_with("||=") || r.starts_with("&&=") || r.starts_with("+=")
        || r.starts_with("-=") || r.starts_with("*=") || r.starts_with("<<=")
}

/// Conversions that are defined on every object, `nil` included.
fn is_ruby_total_conversion(recv: &str) -> bool {
    matches!(
        recv,
        "to_s" | "to_i" | "to_f" | "to_a" | "to_h" | "inspect" | "to_sym" | "to_r" | "to_c"
    )
}

fn is_ruby_hash_or_slice(arr: &str, idx_expr: &str) -> bool {
    let idx = idx_expr.trim();
    if idx.starts_with('\'')
        || idx.starts_with('"')
        || idx.starts_with(':')
        || idx.starts_with('/')
        || idx.starts_with('?')
        || idx.contains("=>")
        || idx.contains(": ")
        || idx.contains("..")
        || idx.contains(',')
    {
        return true;
    }
    let a_lower = arr.to_lowercase();
    matches!(
        a_lower.as_str(),
        "env" | "params" | "headers" | "cookies" | "session" | "options" | "opts" | "config" | "hash"
    ) || arr == "IndifferentHash"
        || a_lower.ends_with("hash")
        || a_lower.ends_with("_map")
        || a_lower.ends_with("map")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn analyze_src(src: &str) -> LangAudit {
        let funcs = extract_functions(src);
        let mut summaries = RubySummaries::default();
        for f in &funcs {
            summaries.insert(f.name.clone(), summarize_function(f));
        }
        let mut a = RubyAnalyzer {
            file: "test.rb".to_string(),
            obligations_total: 0,
            obligations_proved_safe: 0,
            findings: Vec::new(),
            summaries: &summaries,
            hash_vars: collect_ruby_hash_vars(src),
            non_nil_vars: collect_ruby_non_nil_vars(src),
            array_vars: collect_ruby_array_vars(src),
            proc_ivars: collect_ruby_proc_ivars(src),
        };
        for f in &funcs {
            a.analyze_function(f);
        }
        LangAudit {
            language: "ruby".to_string(),
            root: "test.rb".to_string(),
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
    fn test_ruby_proc_to_h_and_case_subject() {
        // `to_h` is a total conversion, so the ivar is a Hash and never nil.
        let toh = analyze_src(
            "def m(params)\n  @p = params.to_h\n  return @p.size\nend\n",
        );
        assert!(toh.findings.is_empty(), "to_h: {:?}", toh.findings);

        // `[]` on a Proc is `Proc#call`; a `case` subject only compares its value.
        let proc_like = analyze_src(
            "def n(&blk, i, s)\n  x = proc { |v| v }\n  y = x[i]\n  z = blk[i]\n  case s[0]\n  when ?{ then 1\n  end\n  return y\nend\n",
        );
        assert!(proc_like.findings.is_empty(), "proc: {:?}", proc_like.findings);

        // Counter-probes: an unknown receiver and an unguarded index stay findings.
        let vuln = analyze_src(
            "def q(a, arr, i)\n  b = a.size\n  c = arr[i]\n  return b + c\nend\n",
        );
        assert!(
            vuln.findings.iter().any(|f| f.class == "ruby-nil-deref"),
            "findings: {:?}",
            vuln.findings
        );
        assert!(
            vuln.findings.iter().any(|f| f.class == "ruby-oob"),
            "findings: {:?}",
            vuln.findings
        );
        // A name that is only ever called, never assigned a Proc, is no Proc.
        let not_proc = analyze_src("def w(inner, v)\n  return inner[v]\nend\n");
        assert!(
            not_proc.findings.iter().any(|f| f.class == "ruby-oob"),
            "findings: {:?}",
            not_proc.findings
        );
    }

    #[test]
    fn test_ruby_function_bodies_do_not_swallow_neighbours() {
        // A one-line `if ... then ... end` (and a one-line `do ... end`) must not shift the
        // block balance: the method after it keeps its own parameters.
        let src = "class A\n  def first(*xs)\n    y = 1 if xs.any? then 2 end\n    q = [1].map do |v| v end\n    return y\n  end\n\n  def second(*ys)\n    return ys.length\n  end\nend\n";
        let funcs = extract_functions(src);
        let second = funcs.iter().find(|f| f.name == "second").expect("second extracted");
        assert_eq!(second.params, vec!["*ys".to_string()]);
        assert_eq!(second.body_lines.len(), 1, "body: {:?}", second.body_lines);
        let first = funcs.iter().find(|f| f.name == "first").expect("first extracted");
        assert_eq!(first.params, vec!["*xs".to_string()]);
        assert_eq!(first.body_lines.len(), 3, "body: {:?}", first.body_lines);

        // The mis-attribution behind the Sinatra false positives: `halt`'s own line must
        // belong to `halt`, not to the method written before it.
        let base = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("benchmarks/repos/ruby/sinatra/lib/sinatra/base.rb");
        if let Ok(text) = std::fs::read_to_string(base) {
            let funcs = extract_functions(&text);
            let halt = funcs.iter().find(|f| f.name == "halt").expect("halt extracted");
            assert_eq!(halt.params, vec!["*response".to_string()]);
            assert!(
                halt.body_lines.iter().any(|(ln, _)| *ln == 1029),
                "halt body: {:?}",
                halt.body_lines
            );
            assert!(
                halt.body_lines.len() <= 4,
                "halt body swallowed neighbours: {:?}",
                halt.body_lines
            );
            let conf = funcs
                .iter()
                .find(|f| f.name == "configure")
                .expect("configure extracted");
            assert_eq!(conf.params, vec!["*envs".to_string()]);
            assert!(conf.body_lines.len() <= 4, "configure body: {:?}", conf.body_lines);
        }
    }

    #[test]
    fn test_ruby_index_read_with_duplicated_fallback_is_safe() {
        // `arr[i] || fallback` consumes a nil read; readers without a fallback stay open.
        let guarded = analyze_src(
            "def a(arr, i)\n  x = arr[i] || 0\n  y = arr[i] or 0\n  return x + y\nend\n",
        );
        assert!(
            guarded.findings.iter().all(|f| f.class != "ruby-oob"),
            "findings: {:?}",
            guarded.findings
        );
        let open = analyze_src("def b(arr, i)\n  x = arr[i]\n  return x\nend\n");
        assert!(
            open.findings.iter().any(|f| f.class == "ruby-oob"),
            "findings: {:?}",
            open.findings
        );
    }

    #[test]
    fn test_ruby_splat_and_short_circuit_guards() {
        // `*rest` is an Array: length/empty? cannot be a nil dereference.
        let splat = analyze_src("def a(*rest)\n  n = rest.length\n  return n\nend\ndef b(*envs)\n  return envs.empty?\nend\n");
        assert!(
            splat.findings.is_empty(),
            "expected no findings, got {:?}",
            splat.findings
        );

        // Same-line short-circuit guards.
        let guarded = analyze_src(
            "def c(req, caps)\n  x = req and req.empty?\n  y = caps.nil? || caps.empty?\n  return x\nend\n",
        );
        assert!(
            guarded.findings.is_empty(),
            "expected no findings, got {:?}",
            guarded.findings
        );

        // `join` answers a String, so `%` formats instead of dividing.
        let joined = analyze_src("def d(opts)\n  pat = ['<%s>', *opts].join ';'\n  return pat % opts\nend\n");
        assert!(
            joined.findings.is_empty(),
            "expected no findings, got {:?}",
            joined.findings
        );

        // Counter-probes: an unguarded receiver stays a finding, the opposite guard
        // direction (`X.nil? && ...`) proves nothing, and a plain `%` stays open.
        let vuln = analyze_src(
            "def e(req, caps, xs)\n  a = req.empty?\n  b = caps.nil? && caps.empty?\n  c = xs.empty?\n  return a\nend\n",
        );
        assert!(
            vuln.findings.iter().filter(|f| f.class == "ruby-nil-deref").count() >= 2,
            "findings: {:?}",
            vuln.findings
        );
        let div = analyze_src("def f(a, b)\n  return a % b\nend\n");
        assert!(
            div.findings.iter().any(|f| f.class == "ruby-div-by-zero"),
            "findings: {:?}",
            div.findings
        );
    }

    #[test]
    fn test_ruby_literals_are_not_operators() {
        // String and regexp contents are data: no index, no modulo, and a numeric literal
        // receiver is not "potentially nil".
        let masked = mask_ruby_literals(
            "x = \"abc[1]\".size; y = 'a % b'.length; w = 2.upcase; r = /[0-9a-fA-F]/.match(s)",
        );
        assert!(!masked.contains("abc["), "masked: {masked}");
        assert!(!masked.contains("a % b"), "masked: {masked}");
        assert!(!masked.contains("[0-9a-fA-F]"), "masked: {masked}");
        // Interpolation stays code.
        let interp = mask_ruby_literals("m = \"#{v.upcase}\"");
        assert!(interp.contains("v.upcase"), "masked: {interp}");

        let src = "def alpha(s)\n  x = \"abc[1]\".size\n  y = 'a % b'.length\n  w = 2.upcase\n  r = /[0-9a-fA-F]/.match(s)\n  return x + y\nend\n";
        let audit = analyze_src(src);
        assert!(
            audit.findings.is_empty(),
            "expected no findings, got {:?}",
            audit.findings
        );

        // Counter-probes: a parameter receiver stays nilable, an unknown index stays open,
        // and a modulo by an unknown value stays possible.
        let vuln = analyze_src(
            "def beta(a, arr, i, j)\n  u = a.upcase\n  v = arr[i]\n  w = j % a\n  return u\nend\n",
        );
        assert!(
            vuln.findings.iter().any(|f| f.class == "ruby-nil-deref"),
            "findings: {:?}",
            vuln.findings
        );
        assert!(
            vuln.findings.iter().any(|f| f.class == "ruby-oob"),
            "findings: {:?}",
            vuln.findings
        );
        assert!(
            vuln.findings.iter().any(|f| f.class == "ruby-div-by-zero"),
            "findings: {:?}",
            vuln.findings
        );
    }

    #[test]
    fn test_ruby_nil_and_div() {
        let safe = analyze_src("def ok(s, b)\n  return 0 if s.nil?\n  return 0 if b == 0\n  s.length / b\nend\n");
        assert!(safe.findings.is_empty(), "expected safe ruby, got {:?}", safe.findings);

        let vuln = analyze_src("def bad(a)\n  s = nil\n  s.length\n  d = 0\n  a / d\nend\n");
        assert!(vuln.findings.iter().any(|f| f.class == "ruby-nil-deref" && f.verdict == "proved-defect"));
        assert!(vuln.findings.iter().any(|f| f.class == "ruby-div-by-zero" && f.verdict == "proved-defect"));
    }

    #[test]
    fn test_ruby_oob_and_type_error() {
        let safe = analyze_src("def sum(arr)\n  s = 0\n  for i in 0...arr.length\n    s += arr[i]\n  end\n  s\nend\n");
        assert!(safe.findings.is_empty(), "expected safe ruby loop, got {:?}", safe.findings);

        let vuln = analyze_src("def bad()\n  arr = [1, 2, 3]\n  arr[5]\n  x = \"hello\"\n  x + 5\nend\n");
        assert!(vuln.findings.iter().any(|f| f.class == "ruby-oob" && f.verdict == "proved-defect"));
        assert!(vuln.findings.iter().any(|f| f.class == "ruby-type-error" && f.verdict == "proved-defect"));
    }
}
